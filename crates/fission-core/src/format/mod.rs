// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Renders events as readable pseudocode.

mod expr;
mod params;

use std::fmt::Write;

use crate::ace::{AceDatabase, AceTitle};
use crate::ast::{
    Action, Condition, END_CHILD_EVENTS, Event, Frame, FrameEvents, GROUP_END, GROUP_START,
    INHERIT_SELECTION, NO_OPERATION, ObjectInfo, Parameter, ParameterValue, RUN_CHILD_EVENTS,
    is_object,
};
use crate::project::Project;

pub use expr::format_expressions;
pub use params::{
    animation_name, comparison_op, format_color, format_parameter, ink_effect_name, key_name,
    project_ink_effect, resolve_subject,
};
use params::{group_title, packed_tests};

/// Looks up the names that events refer to by number.
pub trait Names {
    fn ace_db(&self) -> &AceDatabase;
    fn object(&self, handle: u16) -> Option<&ObjectInfo>;
    fn global_value(&self, index: usize) -> Option<&str>;
    fn global_string(&self, index: usize) -> Option<&str>;
    /// Position and name of the frame with this handle.
    fn frame_name(&self, handle: u16) -> Option<String>;
    fn shader_name(&self, index: usize) -> Option<&str>;
    fn sound_name(&self, handle: u32) -> Option<&str>;
    /// Text of a comment line. Compiled games have none.
    fn comment(&self, _id: u16) -> Option<&str> {
        None
    }
}

impl Names for Project {
    fn ace_db(&self) -> &AceDatabase {
        self.ace_db()
    }

    fn object(&self, handle: u16) -> Option<&ObjectInfo> {
        self.object_by_handle(handle)
    }

    fn global_value(&self, index: usize) -> Option<&str> {
        self.global_values().get(index)?.name.as_deref()
    }

    fn global_string(&self, index: usize) -> Option<&str> {
        self.global_strings().get(index)?.name.as_deref()
    }

    fn frame_name(&self, handle: u16) -> Option<String> {
        let frame = self.frame_by_handle(handle)?;
        Some(format!("{} {:?}", frame.index, frame.name))
    }

    fn shader_name(&self, index: usize) -> Option<&str> {
        let shader = self
            .shaders()
            .get(index)
            .filter(|s| s.index == index)
            .or_else(|| self.shaders().iter().find(|s| s.index == index))?;
        shader.file_name()
    }

    fn sound_name(&self, handle: u32) -> Option<&str> {
        self.sound_by_handle(handle).map(|s| s.name.as_str())
    }
}

const OR_FILTERED: (i16, i16) = (-1, -24);
const OR_LOGICAL: (i16, i16) = (-1, -25);

/// One line of a frame's event list, with its nesting depth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRow {
    pub event_index: usize,
    pub depth: usize,
    pub kind: EventRowKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventRowKind {
    /// Opens a group. Holds its number, name, and starting state.
    GroupStart(String),
    GroupEnd,
    /// A comment line from a `.mfa` project sheet, holding its comment ID.
    Comment(u16),
    Event,
    /// Actions the parent runs once its child events are done.
    AfterChildren,
}

/// Lays out an event sheet, nesting groups and child events.
#[must_use]
pub fn event_rows(sheet: &FrameEvents) -> Vec<EventRow> {
    #[derive(PartialEq, Eq)]
    enum Block {
        Group,
        Children,
    }

    let mut rows = Vec::with_capacity(sheet.events.len());
    let mut blocks: Vec<Block> = Vec::new();
    for ev in &sheet.events {
        // Projects have no action that runs child events, but tell how deep events are.
        if ev.is_child() && !ev.ends_children() && ev.restrict_cpt as usize == blocks.len() + 1 {
            blocks.push(Block::Children);
        }
        let first = ev.conditions.first();
        let row = |depth, kind| EventRow {
            event_index: ev.index,
            depth,
            kind,
        };
        if let Some(id) = comment_id(ev) {
            rows.push(row(blocks.len(), EventRowKind::Comment(id)));
            continue;
        }
        match first.map(|c| (c.object_type, c.num)) {
            Some(GROUP_START) => {
                let title = first
                    .and_then(|c| c.parameters.first())
                    .and_then(group_title)
                    .unwrap_or_default();
                rows.push(row(blocks.len(), EventRowKind::GroupStart(title)));
                blocks.push(Block::Group);
            }
            Some(GROUP_END) => {
                let open = blocks.iter().rposition(|b| *b == Block::Group);
                blocks.truncate(open.unwrap_or(0));
                rows.push(row(blocks.len(), EventRowKind::GroupEnd));
            }
            Some(END_CHILD_EVENTS) => {
                blocks.pop_if(|b| *b == Block::Children);
                // The marker matters only when it carries actions of the parent.
                if visible_actions(ev).next().is_some() {
                    rows.push(row(blocks.len(), EventRowKind::AfterChildren));
                }
                if ev.has_children() {
                    blocks.push(Block::Children);
                }
            }
            _ => {
                rows.push(row(blocks.len(), EventRowKind::Event));
                if ev.has_children() {
                    blocks.push(Block::Children);
                }
            }
        }
    }
    rows
}

/// Formats an entire frame's Event Sheet, nesting groups and child events.
#[must_use]
pub fn format_frame_events(project: &Project, frame_index: usize) -> Option<String> {
    let frame = project.frames().get(frame_index)?;
    Some(format!(
        "{}{}",
        frame_heading(frame, frame.events.events.len()),
        format_sheet(project, &frame.events)
    ))
}

/// The line above a frame's Event Sheet.
#[must_use]
pub fn frame_heading(frame: &Frame, event_count: usize) -> String {
    format!(
        "// Frame {}: \"{}\" ({}x{}, {event_count} events)\n",
        frame.index, frame.name, frame.width, frame.height
    )
}

/// Formats an event sheet, whose names are looked up in `project`.
#[must_use]
pub fn format_sheet(project: &dyn Names, sheet: &FrameEvents) -> String {
    let mut out = String::new();
    for row in event_rows(sheet) {
        let pad = "  ".repeat(row.depth);
        match &row.kind {
            EventRowKind::GroupStart(title) => {
                let _ = writeln!(out, "\n{pad}=== GROUP {title} ===");
            }
            EventRowKind::GroupEnd => {
                let _ = writeln!(out, "{pad}=== END GROUP ===");
            }
            EventRowKind::Comment(id) => {
                if let Some(text) = project.comment(*id) {
                    write_comment(&mut out, text, &pad);
                } else {
                    write_event(&mut out, project, &sheet.events[row.event_index], &pad);
                }
            }
            EventRowKind::Event | EventRowKind::AfterChildren => {
                write_event(&mut out, project, &sheet.events[row.event_index], &pad);
            }
        }
    }
    out
}

/// Formats a single `Event` into a compact human-readable block.
#[must_use]
pub fn format_event(project: &dyn Names, ev: &Event) -> String {
    let mut out = String::new();
    write_event(&mut out, project, ev, "");
    out
}

fn write_comment(out: &mut String, text: &str, pad: &str) {
    if text.is_empty() {
        let _ = writeln!(out, "{pad}//");
    }
    for line in text.lines() {
        let _ = writeln!(out, "{pad}// {line}");
    }
}

fn write_event(out: &mut String, project: &dyn Names, ev: &Event, pad: &str) {
    if let Some(id) = comment_id(ev)
        && let Some(text) = project.comment(id)
    {
        write_comment(out, text, pad);
        return;
    }
    let note = if ev.ends_children() {
        " (after child events)"
    } else {
        ""
    };
    let _ = writeln!(out, "{pad}#{}{note}", ev.index);
    let lines = event_lines(project, ev);
    for cnd in lines.conditions {
        let keyword = if cnd.is_separator { "" } else { "IF " };
        let _ = writeln!(out, "{pad}  {keyword}{}", cnd.text);
    }
    for act in lines.actions {
        let _ = writeln!(out, "{pad}  DO {act}");
    }
}

fn comment_id(ev: &Event) -> Option<u16> {
    match ev.conditions.first()?.parameters.first()?.value {
        ParameterValue::Comment { id } => Some(id),
        _ => None,
    }
}

/// An event's formatted conditions and actions, without the ones that only encode structure.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventLines {
    pub conditions: Vec<ConditionLine>,
    pub actions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionLine {
    pub text: String,
    /// True for an `OR` between two sets of conditions.
    pub is_separator: bool,
}

#[must_use]
pub fn event_lines(project: &dyn Names, ev: &Event) -> EventLines {
    let mut lines = EventLines::default();
    for c in &ev.conditions {
        let id = (c.object_type, c.num);
        if matches!(id, INHERIT_SELECTION | END_CHILD_EVENTS) {
            continue;
        }
        // The build loses the order of these conditions. As in the project
        // writer, show the filters before the random selection.
        if is_object(c.object_type)
            && c.num == -34
            && let Some(ParameterValue::PackedTests {
                flag_mask,
                flag_states,
                entries,
            }) = c.parameters.iter().find(|p| p.code == 68).map(|p| &p.value)
        {
            let subject = resolve_subject(project, c.object_type, c.object_info);
            for test in packed_tests(project, c.object_info, *flag_mask, *flag_states, entries) {
                lines.conditions.push(ConditionLine {
                    text: format!("{subject}.{test}"),
                    is_separator: false,
                });
            }
            lines.conditions.push(ConditionLine {
                text: condition_title(project, c),
                is_separator: false,
            });
        } else {
            lines.conditions.push(ConditionLine {
                text: format_condition(project, c),
                is_separator: matches!(id, OR_FILTERED | OR_LOGICAL),
            });
        }
    }
    for action in visible_actions(ev) {
        // A combined assignment stores its own axis first. Keeping that order
        // matters if the next expression reads a coordinate that just changed.
        if is_object(action.object_type)
            && let (num @ (2 | 3), [first, second]) = (action.num, action.parameters.as_slice())
        {
            for (axis, param) in [(num, first), (5 - num, second)] {
                lines.actions.push(action_title(
                    project,
                    action,
                    axis,
                    std::slice::from_ref(param),
                ));
            }
        } else {
            lines.actions.push(format_action(project, action));
        }
    }
    lines
}

fn visible_actions(ev: &Event) -> impl Iterator<Item = &Action> {
    ev.actions
        .iter()
        .filter(|a| !matches!((a.object_type, a.num), NO_OPERATION | RUN_CHILD_EVENTS))
}

#[must_use]
pub fn format_condition(project: &dyn Names, cnd: &Condition) -> String {
    let tests = cnd.parameters.iter().find_map(|p| match &p.value {
        ParameterValue::PackedTests { .. } => Some(format_parameter(project, p, cnd.object_info)),
        _ => None,
    });
    if let Some(tests) = tests {
        if cnd.num == -25 {
            let subject = resolve_subject(project, cnd.object_type, cnd.object_info);
            return format!(
                "{}{subject}: {tests}",
                if cnd.negated { "NOT " } else { "" }
            );
        }
        return format!("{} where {tests}", condition_title(project, cnd));
    }
    condition_title(project, cnd)
}

fn condition_title(project: &dyn Names, cnd: &Condition) -> String {
    let title = project.ace_db().condition_title(cnd.object_type, cnd.num);
    let line = format_ace(
        project,
        title.as_deref(),
        "Condition",
        (cnd.object_type, cnd.num, cnd.object_info),
        &cnd.parameters,
    );
    if cnd.negated {
        format!("NOT {line}")
    } else {
        line
    }
}

#[must_use]
pub fn format_action(project: &dyn Names, act: &Action) -> String {
    if is_object(act.object_type)
        && let (num @ (2 | 3), [first, second]) = (act.num, act.parameters.as_slice())
    {
        return format!(
            "{}; {}",
            action_title(project, act, num, std::slice::from_ref(first)),
            action_title(project, act, 5 - num, std::slice::from_ref(second)),
        );
    }
    action_title(project, act, act.num, &act.parameters)
}

fn action_title(project: &dyn Names, act: &Action, num: i16, params: &[Parameter]) -> String {
    let title = project.ace_db().action_title(act.object_type, num);
    format_ace(
        project,
        title.as_deref(),
        "Action",
        (act.object_type, num, act.object_info),
        params,
    )
}

fn format_ace(
    project: &dyn Names,
    title: Option<&AceTitle>,
    fallback: &str,
    (object_type, num, object_info): (i16, i16, u16),
    params: &[Parameter],
) -> String {
    let args: Vec<String> = params
        .iter()
        .enumerate()
        .filter(|(_, p)| !is_bookkeeping(p))
        .map(|(i, p)| {
            let text = format_parameter(project, p, object_info);
            // Timer operands given as expressions are plain millisecond counts.
            if object_type == -4 && p.code == 22 && matches!(i, 0 | 2) {
                format!("{text} ms")
            } else {
                text
            }
        })
        .collect();

    let subject = resolve_subject(project, object_type, object_info);
    let Some(title) = title else {
        return format!(
            "{subject}: {fallback}({object_type}, {num})({})",
            args.join(", ")
        );
    };
    let text = title.render(&subject, &args);
    if title.is_property() {
        format!("{subject}{text}")
    } else if object_type < 0 && object_type != -7 {
        text
    } else {
        format!("{subject}: {text}")
    }
}

/// Parameters that hold runtime state or are rendered elsewhere.
const fn is_bookkeeping(param: &Parameter) -> bool {
    param.code == 25
        || matches!(
            param.value,
            ParameterValue::PackedTests { .. } | ParameterValue::ObjectScope { .. }
        )
}
