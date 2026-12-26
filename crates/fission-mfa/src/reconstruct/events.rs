//! Rewrites the events of a compiled game the way projects store them.
//!
//! Games before build 284 use the encoding of project files. Later compilers change the framing,
//! number the fast loops, and replace common tests and assignments with faster variants.

use std::collections::{BTreeMap, BTreeSet};

use fission_core::ast::{INHERIT_SELECTION, RUN_CHILD_EVENTS, is_object};
use fission_core::chunks::ParseContext;
use fission_core::error::Result;
use fission_core::parse::events::global_comparison;
use fission_core::reader::ByteReader;

use super::notes::Notes;
use crate::codec::{Binary, Blob, Text};
use crate::events::{Columns, EventObject, EventSheet, EventTarget, Section};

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

/// Set in object numbers that stand for a qualifier.
const QUALIFIER: u16 = 0x8000;
const NO_OBJECT: u16 = 0xFFFF;

const GROUP_START: (i16, i16) = (-1, -10);
const GROUP_END: (i16, i16) = (-1, -11);
const CHILDREN_END: (i16, i16) = fission_core::ast::END_CHILD_EVENTS;

#[derive(Debug, Default)]
struct RawEvent {
    flags: u16,
    conditions: Vec<Ace>,
    actions: Vec<Ace>,
}

/// An action or condition.
#[derive(Debug, Clone, Default)]
struct Ace {
    object_type: i16,
    num: i16,
    object: u16,
    /// Set on conditions that are evaluated even when nothing triggers the event.
    always: bool,
    negated: bool,
    parameters: Vec<Parameter>,
    /// Operands that recent compilers store without parameter headers.
    inline: Vec<u8>,
    /// Whether the number among those operands is a floating-point one.
    inline_double: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Parameter {
    code: i16,
    data: Vec<u8>,
}

impl Ace {
    const fn id(&self) -> (i16, i16) {
        (self.object_type, self.num)
    }

    /// Reads the index of a variable and a number from the inline operands.
    fn inline_operands(&self, offset: usize) -> Option<(u32, Scalar)> {
        let mut r = ByteReader::new(self.inline.get(offset..)?);
        let index = r.read_u32().ok()?;
        let value = if self.inline_double {
            Scalar::Double(r.read_f64().ok()?)
        } else {
            Scalar::Int(r.read_i32().ok()?)
        };
        Some((index, value))
    }

    /// Another test or change of the same object.
    fn sibling(&self, num: i16, parameters: Vec<Parameter>) -> Self {
        Self {
            object_type: self.object_type,
            num,
            object: self.object,
            always: true,
            parameters,
            ..Self::default()
        }
    }
}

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
            depth -= i16::from(matches!(first, Some(GROUP_END | CHILDREN_END)));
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

/// The limit of objects in a frame, and the stored blocks of events.
fn event_blocks(payload: &[u8]) -> Result<(u16, Vec<&[u8]>)> {
    /// Used by frames that have no events.
    const DEFAULT_MAX_OBJECTS: u16 = 1000;
    let mut r = ByteReader::new(payload);
    if !payload.starts_with(b"ER>>") {
        return Ok((DEFAULT_MAX_OBJECTS, Vec::new()));
    }
    r.skip(4)?;
    let max_objects = r.read_u16()?;
    r.skip(38)?;
    let qualifiers = usize::from(r.read_u16()?);
    r.skip(qualifiers * 4)?;
    let mut blocks = Vec::new();
    while r.remaining() >= 8 {
        match &r.read_array::<4>()? {
            b"ERev" => {
                let size = r.read_u32()? as usize;
                blocks.push(r.read_bytes(size)?);
            }
            b"ERes" | b"ERop" => r.skip(4)?,
            _ => break,
        }
    }
    Ok((max_objects, blocks))
}

/// Reads the size that starts events, actions, conditions, and parameters, and returns the rest.
fn read_sized<'a>(r: &mut ByteReader<'a>) -> Result<ByteReader<'a>> {
    let size = usize::from(r.read_i16()?.unsigned_abs());
    Ok(ByteReader::new(r.read_bytes(size.saturating_sub(2))?))
}

fn read_event(r: &mut ByteReader<'_>, ctx: &ParseContext) -> Result<RawEvent> {
    let mut r = read_sized(r)?;
    let conditions = r.read_u8()?;
    let actions = r.read_u8()?;
    let flags = r.read_u16()?;
    // Line heights and nesting depths, which are computed instead.
    r.skip(match ctx.product_build {
        296.. => 2,
        284..296 => 10,
        _ => 8,
    })?;
    Ok(RawEvent {
        flags,
        conditions: (0..conditions)
            .map(|_| read_ace(&mut r, ctx, true))
            .collect::<Result<_>>()?,
        actions: (0..actions)
            .map(|_| read_ace(&mut r, ctx, false))
            .collect::<Result<_>>()?,
    })
}

fn read_ace(r: &mut ByteReader<'_>, ctx: &ParseContext, condition: bool) -> Result<Ace> {
    let mut r = read_sized(r)?;
    let mut ace = Ace {
        object_type: r.read_i16()?,
        num: r.read_i16()?,
        ..Ace::default()
    };
    let parameters;
    if ctx.is_build_296_plus() {
        if ace.object_type == -7 || ace.object_type >= 0 {
            ace.object = r.read_u16()?;
        }
        let flags = r.read_u8()?;
        parameters = r.read_u8()?;
        ace.always = flags & 0x01 != 0;
        ace.negated = flags & 0x80 != 0;
        ace.inline_double = flags & 0x08 != 0;
    } else {
        ace.object = r.read_u16()?;
        r.skip(2)?;
        ace.always = r.read_u8()? & 0x20 != 0;
        ace.negated = r.read_u8()? & 0x01 != 0;
        parameters = r.read_u8()?;
        r.skip(if condition { 3 } else { 1 })?;
    }
    for _ in 0..parameters {
        let mut parameter = read_sized(&mut r)?;
        ace.parameters.push(Parameter {
            code: parameter.read_i16()?,
            data: parameter.remaining_slice().to_vec(),
        });
    }
    if parameters == 0 {
        ace.inline = r.remaining_slice().to_vec();
    }
    Ok(ace)
}

/// Bytes of parameters whose stored size does not depend on their content. Compilers cut off what
/// is unused, but projects contain the whole record.
const fn full_size(code: i16) -> usize {
    match code {
        1 | 39 => 8,
        2 | 13 | 19 | 24 | 48 | 72 => 10,
        3 | 12 | 14 | 17 | 26 | 44 | 60 | 67 | 70 => 4,
        6 | 7 | 35 | 36 => 134,
        9 => 32,
        10 | 18 => 34,
        16 => 24,
        25 | 29 | 31 | 32 | 43 | 49 | 50 | 58 | 61 => 6,
        38 => 202,
        57 => 68,
        _ => 0,
    }
}

const EXPRESSIONS: [i16; 12] = [15, 22, 23, 27, 28, 45, 46, 52, 53, 54, 59, 62];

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

    /// Undoes the compiler's changes to a condition.
    fn lower_condition(&mut self, mut condition: Ace, out: &mut Vec<Ace>) {
        const COMPARE_GLOBAL: i16 = -8;
        const FLAG_ON: i16 = -25;
        const PICK_RANDOM: i16 = -34;
        if condition.id() == INHERIT_SELECTION {
            // Added for child events, which have their own flag.
            return;
        }
        match condition.id() {
            (-1, num @ -39..=-28) => {
                condition.num = COMPARE_GLOBAL;
                if let Some((index, value)) = condition.inline_operands(0) {
                    condition.parameters = vec![
                        variable(49, index),
                        literal(23, global_comparison(num), value),
                    ];
                }
            }
            (t, -43 | -42) if is_object(t) => {
                condition.num = COMPARE_VALUE;
                if let Some((index, value)) = condition.inline_operands(2) {
                    let comparison = le16(&condition.inline, 0) as i16;
                    condition.parameters =
                        vec![variable(50, index), literal(23, comparison, value)];
                }
            }
            _ => self.check_inline(&condition),
        }

        let position = condition.parameters.iter().position(|p| p.code == 68);
        let Some(position) = position else {
            out.push(condition);
            return;
        };
        let packed = condition.parameters.remove(position);
        let Ok(tests) = expand_tests(&condition, &packed.data) else {
            self.notes.add("merged tests that could not be read");
            return;
        };
        match condition.num {
            // The merged form of this condition is nothing but its tests.
            FLAG_ON => out.extend(tests),
            PICK_RANDOM => {
                self.notes.add(
                    "\"pick one at random\" conditions were merged with tests of the same object, \
                     which now come first. The original order is unknown",
                );
                out.extend(tests);
                out.push(condition);
            }
            _ => {
                out.push(condition);
                out.extend(tests);
            }
        }
    }

    /// Undoes the compiler's changes to an action.
    fn lower_action(&mut self, mut action: Ace, out: &mut Vec<Ace>) {
        if action.id() == RUN_CHILD_EVENTS {
            return;
        }
        match action.id() {
            (-1, num @ 27..=38) => {
                action.num = match num {
                    27..=30 => 3,
                    31..=34 => 5,
                    _ => 4,
                };
                // The number tells the type here.
                action.inline_double = matches!(num, 29 | 30 | 33 | 34 | 37 | 38);
                if let Some((index, value)) = action.inline_operands(0) {
                    action.parameters = vec![variable(49, index), literal(22, 0, value)];
                }
            }
            (t, 31..=33) if is_object(t) && !action.inline.is_empty() => {
                if let Some((index, value)) = action.inline_operands(0) {
                    action.parameters = vec![variable(50, index), literal(22, 0, value)];
                }
            }
            (-1, 6 | 7) if !action.inline.is_empty() => {
                let mut data = vec![0; 4];
                data.extend_from_slice(&action.inline);
                action.parameters = vec![Parameter { code: 39, data }];
            }
            (t, 63) if is_object(t) && !action.inline.is_empty() => self.inline_effect(&mut action),
            (-3, 32) if !action.inline.is_empty() => self.inline_effect(&mut action),
            // Setting both coordinates at once, the action's own one first.
            (t, num @ (2 | 3)) if is_object(t) && action.parameters.len() == 2 => {
                let other = action.parameters.pop().into_iter().collect();
                let sibling = action.sibling(5 - num, other);
                out.push(action);
                out.push(sibling);
                return;
            }
            _ => self.check_inline(&action),
        }
        out.push(action);
    }

    fn check_inline(&mut self, ace: &Ace) {
        if ace.parameters.is_empty() && !ace.inline.is_empty() {
            self.notes.add(&format!(
                "operands of action or condition {:?} are stored in an unknown way and were lost",
                ace.id()
            ));
        }
    }

    fn inline_effect(&mut self, action: &mut Ace) {
        let effect = action.inline.get(..2).map_or(0, |b| le16(b, 0));
        let name = self.lookup.effect_name(effect).unwrap_or_else(|| {
            self.notes
                .add("effects chosen by events have no known name and were reset");
            String::new()
        });
        let mut data = Vec::new();
        push_wide(&name, &mut data);
        action.parameters = vec![Parameter { code: 64, data }];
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
            // Selection of several objects
            69 => {
                for i in 1..data.len() / 4 {
                    if let Ok(object) = u16::try_from(le32(data, i * 4)) {
                        let number = self.object_number(object, 2);
                        put16(data, i * 4, number);
                    }
                }
            }
            code if EXPRESSIONS.contains(&code) && data.len() >= 2 => {
                *data = self.convert_expression(data);
            }
            _ => {}
        }
    }

    fn convert_expression(&mut self, data: &[u8]) -> Vec<u8> {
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
                (-1, 60) => push_literal(Scalar::Int(0), &mut out),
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
        if object & QUALIFIER == 0 {
            self.objects.insert(object);
            return object;
        }
        if object == NO_OBJECT {
            return object;
        }
        let next = self.first_free + self.qualifiers.len() as u16;
        let key = (object & !QUALIFIER, object_type);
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

const LOOPS_ARE_NUMBERED: &str =
    "fast loops have lost their names in some frames. They are called \"Loop\" and their number";

fn loop_name(number: i32) -> String {
    format!("Loop {number}")
}

/// Names of qualifiers that were found in projects.
fn qualifier_name(number: u16) -> String {
    let name = match number {
        0 => "Player",
        1 => "Good",
        2 => "Neutral",
        3 => "Bad",
        4 => "Enemies",
        14..=23 => return format!("Group.{}", number - 14),
        26 => "Data",
        30 => "Reference Points",
        38 => "Foreground Scenery",
        43 => "Fog",
        55 => "Glow",
        57 => "Buttons",
        61 => "Shapes",
        74 => "Interface",
        79 => "Masks",
        80 => "Obstacles",
        88 => "Physical objects",
        89 => "3D Objects",
        90..=99 => return format!("Group.Generic {}", number - 89),
        _ => return format!("Group.Qualifier {number}"),
    };
    format!("Group.{name}")
}

const COMPARE_VALUE: i16 = -27;

/// Splits the merged tests of flags and Alterable Values into conditions.
fn expand_tests(host: &Ace, data: &[u8]) -> Result<Vec<Ace>> {
    const FLAG_OFF: i16 = -24;
    const FLAG_ON: i16 = -25;
    let mut r = ByteReader::new(data);
    let layout = r.read_u32()?;
    let mask = r.read_u32()?;
    let states = r.read_u32()?;
    let flag = |n: &i32| {
        let num = if states >> n & 1 != 0 {
            FLAG_ON
        } else {
            FLAG_OFF
        };
        host.sibling(num, vec![literal(22, 0, Scalar::Int(*n))])
    };
    let mut tests: Vec<Ace> = (0..32)
        .filter(|n| mask >> n & 1 != 0)
        .map(|n| flag(&n))
        .collect();
    for kind in (0..8).map(|slot| layout >> (slot * 4) & 0xF) {
        if kind & 1 == 0 {
            break;
        }
        let index = r.read_u32()?;
        let comparison = r.read_u32()? as i16;
        let value = r.read_array::<8>()?;
        let value = if kind & 4 == 0 {
            Scalar::Int(le32(&value, 0) as i32)
        } else {
            Scalar::Double(f64::from_le_bytes(value))
        };
        tests.push(host.sibling(
            COMPARE_VALUE,
            vec![variable(50, index), literal(23, comparison, value)],
        ));
    }
    Ok(tests)
}

#[derive(Debug, Clone, Copy)]
enum Scalar {
    Int(i32),
    Double(f64),
}

fn variable(code: i16, index: u32) -> Parameter {
    let mut data = Vec::with_capacity(6);
    (index as u16).write(&mut data);
    0u32.write(&mut data);
    Parameter { code, data }
}

/// An expression that is a number.
fn literal(code: i16, comparison: i16, value: Scalar) -> Parameter {
    let mut data = Vec::new();
    comparison.write(&mut data);
    push_literal(value, &mut data);
    data.extend_from_slice(&END_OF_EXPRESSION);
    Parameter { code, data }
}

const END_OF_EXPRESSION: [u8; 4] = [0; 4];

fn push_literal(value: Scalar, out: &mut Vec<u8>) {
    match value {
        Scalar::Int(value) => {
            [-1i16, 0, 10].write(out);
            value.write(out);
        }
        Scalar::Double(value) => {
            [-1i16, 23, 18].write(out);
            out.extend_from_slice(&value.to_le_bytes());
            (value as f32).write(out);
        }
    }
}

fn push_string_literal(text: &str, out: &mut Vec<u8>) {
    let mut wide = Vec::new();
    push_wide(text, &mut wide);
    [-1i16, 3, 6 + wide.len() as i16].write(out);
    out.extend_from_slice(&wide);
}

/// Appends a string with its terminator.
fn push_wide(text: &str, out: &mut Vec<u8>) {
    for unit in text.encode_utf16().chain([0]) {
        unit.write(out);
    }
}

fn wide_at(data: &[u8], offset: usize) -> String {
    let (units, _) = data.get(offset..).unwrap_or_default().as_chunks::<2>();
    let units: Vec<u16> = units
        .iter()
        .map(|&u| u16::from_le_bytes(u))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

fn le16(data: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([data[offset], data[offset + 1]])
}

fn le32(data: &[u8], offset: usize) -> u32 {
    u32::from(le16(data, offset)) | u32::from(le16(data, offset + 2)) << 16
}

fn put16(data: &mut [u8], offset: usize, value: u16) {
    data[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

/// Sizes are signed 16-bit numbers, negative for events.
const MAX_SIZE: usize = 0x7FFF;

/// Appends an event, or returns false if it is too big for the format.
fn write_event(
    event: &RawEvent,
    is_group: bool,
    depth: i16,
    index: u16,
    out: &mut Vec<u8>,
) -> bool {
    /// Line height of a group in the event editor.
    const GROUP_HEIGHT: i16 = 32;
    let (Ok(conditions), Ok(actions)) = (
        u8::try_from(event.conditions.len()),
        u8::try_from(event.actions.len()),
    ) else {
        return false;
    };
    // Only events that would be too big keep the compiler's shorter records.
    for pad in [true, false] {
        let mut body = vec![conditions, actions];
        event.flags.write(&mut body);
        [if is_group { GROUP_HEIGHT } else { 0 }, depth].write(&mut body);
        [index.wrapping_add(1), index].write(&mut body);
        for condition in &event.conditions {
            write_ace(condition, true, pad, &mut body);
        }
        for action in &event.actions {
            write_ace(action, false, pad, &mut body);
        }
        let size = body.len() + 2;
        if size <= MAX_SIZE {
            (-(size as i16)).write(out);
            out.extend_from_slice(&body);
            return true;
        }
    }
    false
}

fn write_ace(ace: &Ace, condition: bool, pad: bool, out: &mut Vec<u8>) {
    let mut body = Vec::new();
    [ace.object_type, ace.num].write(&mut body);
    ace.object.write(&mut body);
    0i16.write(&mut body);
    let (always, negated) = if condition {
        (ace.always, ace.negated)
    } else {
        (false, false)
    };
    let flags = [u8::from(always) * 0x20, u8::from(negated)];
    body.extend_from_slice(&flags);
    body.extend_from_slice(&[ace.parameters.len() as u8, 0]);
    if condition {
        0i16.write(&mut body);
    }
    for parameter in &ace.parameters {
        let size = parameter
            .data
            .len()
            .max(if pad { full_size(parameter.code) } else { 0 });
        (size as i16 + 4).write(&mut body);
        parameter.code.write(&mut body);
        let start = body.len();
        body.extend_from_slice(&parameter.data);
        body.resize(start + size, 0);
    }
    (body.len() as i16 + 2).write(out);
    out.extend_from_slice(&body);
}

#[cfg(test)]
mod tests;
