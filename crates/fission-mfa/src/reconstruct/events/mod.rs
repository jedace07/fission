// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Rewrites the events of a compiled game the way projects store them.
//!
//! Games before build 284 use the encoding of project files. Later compilers change the framing,
//! number the fast loops, and replace common tests and assignments with faster variants.

mod lower;
mod wire;

use std::collections::{BTreeMap, BTreeSet};

use fission_core::ast::{
    END_CHILD_EVENTS, GROUP_END, GROUP_START, QUALIFIER_BIT, RUN_CHILD_EVENTS, is_object,
    is_qualifier,
};
use fission_core::chunks::ParseContext;
use fission_core::error::Result;
use fission_core::parse::events::EXPRESSION_PARAM_CODES;
use fission_core::reader::ByteReader;

use super::Notes;
use crate::codec::{Blob, Text};
use crate::events::{Columns, EventObject, EventSheet, EventTarget, Section};
use lower::{
    END_OF_EXPRESSION, LOOPS_ARE_NUMBERED, loop_name, push_literal, push_string_literal, push_wide,
    qualifier_name,
};
use wire::{
    Ace, Parameter, RawEvent, event_blocks, le16, le32, put16, read_event, wide_at, write_event,
};

/// What events refer to by number.
pub(super) trait Lookup {
    /// Name and type of an object.
    fn object(&self, handle: u16) -> Option<(String, i16)>;
    /// What the event editor calls an object type.
    fn type_name(&self, object_type: i16) -> Text;
    fn sound_name(&self, handle: u16) -> Option<&str>;
    /// Effect selected by the number that events use for shaders and ink effects.
    fn effect_name(&self, effect: u16) -> Option<String>;
}

/// An event sheet with the handles of the objects it mentions.
#[derive(Debug)]
pub(super) struct Converted {
    pub(super) sheet: EventSheet,
    pub(super) max_objects: u16,
    pub(super) objects: BTreeSet<u16>,
    /// The object that events create an instance at, by the number of the instance.
    /// It can also be a qualifier or [`NO_OBJECT`].
    pub(super) created_at: BTreeMap<u16, u16>,
}

const NO_OBJECT: u16 = 0xFFFF;

/// Converts a `FrameEvents` payload.
pub(super) fn convert(
    payload: &[u8],
    ctx: &ParseContext,
    lookup: &dyn Lookup,
    first_free: u16,
    notes: &mut Notes,
) -> Result<Converted> {
    let mut converter = Converter {
        lookup,
        notes,
        first_free,
        qualifiers: BTreeMap::new(),
        objects: BTreeSet::new(),
        created_at: BTreeMap::new(),
    };
    let (max_objects, blocks) = event_blocks(payload)?;
    let mut out = Vec::new();
    let mut index = 0u16;
    let mut depth = 0i16;
    for block in blocks {
        let mut r = ByteReader::new(block);
        while r.remaining() >= 6 {
            let mut event = read_event(&mut r, ctx)?;
            let first = event.conditions.first().map(Ace::id);
            let runs_children = event.actions.iter().any(|a| a.id() == RUN_CHILD_EVENTS);
            converter.convert_event(&mut event);
            if write_event(&event, first == Some(GROUP_START), depth, index, &mut out) {
                index = index.wrapping_add(1);
            } else {
                converter
                    .notes
                    .add("events with more actions than a project can store were left out");
            }
            depth += i16::from(first == Some(GROUP_START)) + i16::from(runs_children);
            depth -= i16::from(matches!(first, Some(GROUP_END | END_CHILD_EVENTS)));
        }
    }
    let table = converter.object_table();
    let mut sections = Vec::new();
    if !out.is_empty() {
        sections.push(Section::Events(Blob(out)));
    }
    if !table.is_empty() {
        sections.push(Section::Objects(table));
    }
    sections.push(Section::Columns(Columns {
        first: 0xFFFF,
        ..Columns::default()
    }));
    sections.extend(editor_state());
    Ok(Converted {
        sheet: EventSheet {
            version: 0x0406,
            frame_type: 0,
            sections,
        },
        max_objects,
        objects: converter.objects,
        created_at: converter.created_at,
    })
}

/// The state that the editors have in a new frame.
fn editor_state() -> [Section; 4] {
    let state = |tag: &[u8; 4], words: &[u16], len: usize| {
        let mut data: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        data.resize(len, 0);
        Section::EditorState { tag: *tag, data }
    };
    [
        state(b"EvTs", &[10], 22),
        state(b"EvLs", &[10, 0, 0, 0, 0, 0, 1], 18),
        state(b"E2Ts", &[8], 12),
        state(b"EvCs", &[16], 20),
    ]
}

struct Converter<'a> {
    lookup: &'a dyn Lookup,
    notes: &'a mut Notes,
    /// First number that no object has.
    first_free: u16,
    /// Numbers in the sheet by qualifier and object type.
    qualifiers: BTreeMap<(u16, i16), u16>,
    objects: BTreeSet<u16>,
    created_at: BTreeMap<u16, u16>,
}

impl Converter<'_> {
    fn convert_event(&mut self, event: &mut RawEvent) {
        let conditions = std::mem::take(&mut event.conditions);
        for condition in conditions {
            self.lower_condition(condition, &mut event.conditions);
        }
        let actions = std::mem::take(&mut event.actions);
        for action in actions {
            self.lower_action(action, &mut event.actions);
        }
        for ace in event.conditions.iter_mut().chain(&mut event.actions) {
            if ace.object_type >= 0 {
                ace.object = self.object_number(ace.object, ace.object_type);
            }
            for parameter in &mut ace.parameters {
                self.convert_parameter(parameter);
            }
        }
    }

    fn convert_parameter(&mut self, parameter: &mut Parameter) {
        let Parameter { code, data } = parameter;
        match *code {
            // Object: list, handle, type
            1 if data.len() >= 6 => {
                let number = self.object_number(le16(data, 2), le16(data, 4) as i16);
                put16(data, 0, 0);
                put16(data, 2, number);
            }
            // Create, position, shoot: a placement, then the instance and the object
            9 | 16 | 18 if data.len() >= 22 => {
                let parent = le16(data, 0);
                if parent != NO_OBJECT {
                    let number = self.object_number(parent, le16(data, 16) as i16);
                    put16(data, 0, number);
                }
                put16(data, 16, 0);
                put16(data, 18, 0);
                if *code != 16 && data.len() >= 26 {
                    self.created_at.entry(le16(data, 22)).or_insert(parent);
                    let object = le16(data, 24);
                    let object_type = self.lookup.object(object).map_or(2, |(_, t)| t);
                    let number = self.object_number(object, object_type);
                    put16(data, 24, number);
                }
            }
            // Sound: handle, flags, name
            6 | 7 | 35 | 36 if data.len() >= 4 => {
                let name = wide_at(data, 4);
                // Names in the sound bank can have a suffix that makes them unique.
                match self.lookup.sound_name(le16(data, 0)) {
                    Some(sound) if sound.starts_with(&name) => {
                        data.truncate(4);
                        push_wide(sound, data);
                    }
                    None if name.is_empty() => {
                        self.notes
                            .add("events play sounds that the game does not have");
                    }
                    _ => {}
                }
                put16(data, 0, 0);
            }
            // Numbered loop
            11 if data.len() >= 2 => {
                let name = loop_name(i32::from(le16(data, 0)));
                *data = vec![0; 2];
                push_string_literal(&name, data);
                data.extend_from_slice(&END_OF_EXPRESSION);
                *code = 45;
                self.notes.add(LOOPS_ARE_NUMBERED);
            }
            // Group: flags, number, name
            38 if data.len() >= 4 => {
                let name = wide_at(data, 4);
                if name.chars().count() <= 1 {
                    let number = le16(data, 2);
                    let hint = if name.is_empty() { "" } else { " " };
                    data.truncate(4);
                    push_wide(&format!("Group {number}{hint}{name}"), data);
                    self.notes.add(
                        "event groups have lost their names. They are called \"Group\", their \
                         number, and the first letter of the old name if the game has it",
                    );
                }
            }
            // Group to change: position, number
            39 if data.len() >= 4 => data[..4].fill(0),
            // Selection of several objects: count, handles, 0xFFFFFFFF
            69 if data.len() >= 4 => {
                let count = (le32(data, 0) as usize).min((data.len() / 4).saturating_sub(1));
                for i in 1..=count {
                    if let Ok(object) = u16::try_from(le32(data, i * 4)) {
                        let object_type = if is_qualifier(object) {
                            // Prefer an existing qualifier entry's type if one was seen.
                            let qual = object & !QUALIFIER_BIT;
                            self.qualifiers
                                .keys()
                                .find(|&&(q, _)| q == qual)
                                .map_or(2, |&(_, t)| t)
                        } else {
                            self.lookup.object(object).map_or(2, |(_, t)| t)
                        };
                        let number = self.object_number(object, object_type);
                        put16(data, i * 4, number);
                    }
                }
            }
            code if EXPRESSION_PARAM_CODES.contains(&code) && data.len() >= 2 => {
                *data = self.convert_expression(data);
            }
            _ => {}
        }
    }

    fn convert_expression(&mut self, data: &[u8]) -> Vec<u8> {
        use fission_core::ast::ScalarValue;

        const LOOP_INDEX: (i16, i16) = (-1, 46);
        let (comparison, mut rest) = data.split_at(2);
        let mut out = comparison.to_vec();
        let mut names_loop = false;
        while rest.len() >= 6 {
            let id = (le16(rest, 0) as i16, le16(rest, 2) as i16);
            let size = usize::from(le16(rest, 4));
            if id == (0, 0) || size < 6 || size > rest.len() {
                break;
            }
            let (token, next) = rest.split_at(size);
            rest = next;
            match id {
                (-1, 0) if names_loop && size >= 10 => {
                    push_string_literal(&loop_name(le32(token, 6) as i32), &mut out);
                    self.notes.add(LOOPS_ARE_NUMBERED);
                }
                // Short forms of the literals 0 and ""
                (-1, 60) => push_literal(ScalarValue::Int(0), &mut out),
                (-1, 61) => push_string_literal("", &mut out),
                (object_type, _) if is_object(object_type) && size >= 10 => {
                    let start = out.len();
                    out.extend_from_slice(token);
                    let number = self.object_number(le16(token, 6), object_type);
                    put16(&mut out, start + 6, number);
                    put16(&mut out, start + 8, 0);
                }
                _ => out.extend_from_slice(token),
            }
            names_loop = id == LOOP_INDEX;
        }
        out.extend_from_slice(&END_OF_EXPRESSION);
        out
    }

    /// The number that the converted sheet uses for an object or qualifier.
    fn object_number(&mut self, object: u16, object_type: i16) -> u16 {
        if !is_qualifier(object) {
            self.objects.insert(object);
            return object;
        }
        if object == NO_OBJECT {
            return object;
        }
        let next = self
            .first_free
            .checked_add(self.qualifiers.len() as u16)
            .filter(|&n| !is_qualifier(n))
            .unwrap_or(QUALIFIER_BIT - 1);
        let key = (object & !QUALIFIER_BIT, object_type);
        *self.qualifiers.entry(key).or_insert(next)
    }

    /// Explains the numbers used in the events.
    fn object_table(&mut self) -> Vec<EventObject> {
        let mut table = Vec::new();
        for &object in &self.objects {
            let handle = u32::from(object);
            table.push(
                if let Some((name, object_type)) = self.lookup.object(object) {
                    EventObject {
                        handle,
                        object_type: object_type as u16,
                        name: name.as_str().into(),
                        type_name: self.lookup.type_name(object_type),
                        flags: 0,
                        target: EventTarget::Object {
                            object: handle,
                            instance: -1,
                        },
                    }
                } else {
                    self.notes
                        .add("events mention objects that the game does not have");
                    EventObject {
                        handle,
                        object_type: 2,
                        name: format!("Missing object {object}").as_str().into(),
                        type_name: self.lookup.type_name(2),
                        flags: 0,
                        target: EventTarget::Owner,
                    }
                },
            );
        }
        let mut qualifiers: Vec<_> = self.qualifiers.iter().collect();
        qualifiers.sort_by_key(|&(_, number)| number);
        for (&(qualifier, object_type), &number) in qualifiers {
            table.push(EventObject {
                handle: u32::from(number),
                object_type: object_type as u16,
                name: qualifier_name(qualifier).as_str().into(),
                type_name: self.lookup.type_name(object_type),
                flags: 0,
                target: EventTarget::Qualifier(qualifier),
            });
        }
        table
    }
}

#[cfg(test)]
mod tests;
