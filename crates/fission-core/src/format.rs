//! Renders events as readable pseudocode.

use std::fmt::Write;

use crate::ace::{AceDatabase, AceTitle};
use crate::ast::{
    Action, Condition, END_CHILD_EVENTS, Event, ExpressionData, ExpressionToken, Frame,
    FrameEvents, INHERIT_SELECTION, NO_OPERATION, ObjectInfo, PackedVariableEntry, Parameter,
    ParameterValue, Placement, RUN_CHILD_EVENTS, ScalarValue, builtin_object_type_name, is_object,
};
use crate::project::Project;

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
        let frame = self.frames().iter().find(|f| f.handle == handle)?;
        Some(format!("{} {:?}", frame.index, frame.name))
    }

    fn shader_name(&self, index: usize) -> Option<&str> {
        let shader = self.shaders().iter().find(|s| s.index == index)?;
        shader.file_name()
    }

    fn sound_name(&self, handle: u32) -> Option<&str> {
        self.sound_by_handle(handle).map(|s| s.name.as_str())
    }
}

fn global_value_label(project: &dyn Names, index: u16) -> String {
    let index = usize::from(index);
    global_label("GlobalValue", index, project.global_value(index))
}

fn global_string_label(project: &dyn Names, index: u16) -> String {
    let index = usize::from(index);
    global_label("GlobalString", index, project.global_string(index))
}

/// Label of a Global Value or Global String.
fn global_label(kind: &str, index: usize, name: Option<&str>) -> String {
    name.map_or_else(
        || format!("{kind}#{index}"),
        |name| format!("{kind}({name:?} #{index})"),
    )
}

const GROUP_START: (i16, i16) = (-1, -10);
const GROUP_END: (i16, i16) = (-1, -11);
const OR_FILTERED: (i16, i16) = (-1, -24);
const OR_LOGICAL: (i16, i16) = (-1, -25);

/// Bit of an event group's flags that marks it as disabled when the frame starts.
const GROUP_INACTIVE: u16 = 0x01;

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
            EventRowKind::Event | EventRowKind::AfterChildren => {
                write_event(&mut out, project, &sheet.events[row.event_index], &pad);
            }
        }
    }
    out
}

fn group_title(param: &Parameter) -> Option<String> {
    let ParameterValue::Group { id, flags, name } = &param.value else {
        return None;
    };
    let mut title = format!("#{id}");
    if !name.is_empty() {
        let _ = write!(title, " {name:?}");
    }
    if (flags & GROUP_INACTIVE) != 0 {
        title.push_str(" [inactive at start]");
    }
    Some(title)
}

/// Formats a single `Event` into a compact human-readable block.
#[must_use]
pub fn format_event(project: &dyn Names, ev: &Event) -> String {
    let mut out = String::new();
    write_event(&mut out, project, ev, "");
    out
}

fn write_event(out: &mut String, project: &dyn Names, ev: &Event, pad: &str) {
    if let Some(text) = comment_text(project, ev) {
        if text.is_empty() {
            let _ = writeln!(out, "{pad}//");
        }
        for line in text.lines() {
            let _ = writeln!(out, "{pad}// {line}");
        }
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

fn comment_text<'a>(project: &'a dyn Names, ev: &Event) -> Option<&'a str> {
    match ev.conditions.first()?.parameters.first()?.value {
        ParameterValue::Comment { id } => project.comment(id),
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
        title.as_ref(),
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
    // The two-operand forms of "set X" and "set Y" carry both coordinates, their own first.
    if is_object(act.object_type)
        && let (2 | 3, [first, second]) = (act.num, act.parameters.as_slice())
    {
        let (x, y) = if act.num == 2 {
            (first, second)
        } else {
            (second, first)
        };
        return format!(
            "{}.Position = ({}, {})",
            resolve_subject(project, act.object_type, act.object_info),
            format_parameter(project, x, act.object_info),
            format_parameter(project, y, act.object_info),
        );
    }
    action_title(project, act, act.num, &act.parameters)
}

fn action_title(project: &dyn Names, act: &Action, num: i16, params: &[Parameter]) -> String {
    let title = project.ace_db().action_title(act.object_type, num);
    format_ace(
        project,
        title.as_ref(),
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

#[must_use]
pub fn resolve_subject(project: &dyn Names, object_type: i16, object_info: u16) -> String {
    if object_type == -7 {
        return format!("Player {}", object_info.wrapping_add(1));
    }
    if object_type < 0 {
        return builtin_object_type_name(object_type).to_string();
    }
    if (object_info & 0x8000) != 0 {
        return format!("Qualifier#{}", object_info & 0x7FFF);
    }
    object_label(project, object_info)
}

fn object_label(project: &dyn Names, object_info: u16) -> String {
    project.object(object_info).map_or_else(
        || format!("Object#{object_info}"),
        |obj| format!("{:?}", obj.name),
    )
}

/// Formats a parameter. `owner` is the `ObjectInfo` handle of the action or condition it belongs to.
#[must_use]
pub fn format_parameter(project: &dyn Names, param: &Parameter, owner: u16) -> String {
    match &param.value {
        ParameterValue::Object {
            object_info,
            object_type,
            ..
        } => resolve_subject(project, *object_type, *object_info),
        ParameterValue::Time { timer, .. } => format_duration(*timer),
        ParameterValue::Every { delay, .. } => format_duration(*delay),
        // The indexed-assignment action selects which array it writes to.
        ParameterValue::Int(1) if param.code == 70 => "Flag".to_string(),
        ParameterValue::Int(v) => v.to_string(),
        ParameterValue::Short(v) => v.to_string(),
        ParameterValue::GlobalValue(i) => global_value_label(project, *i),
        ParameterValue::GlobalString(i) => global_string_label(project, *i),
        ParameterValue::AlterableValue(i) => {
            indexed_name(usize::from(*i), alterable_value_name(project, owner, *i))
        }
        ParameterValue::AlterableString(i) => {
            indexed_name(usize::from(*i), alterable_string_name(project, owner, *i))
        }
        ParameterValue::Loop(i) => format!("Loop#{i}"),
        ParameterValue::Key(vk) => key_name(*vk),
        ParameterValue::Joystick(mask) => joystick_name(*mask),
        ParameterValue::Frame(handle) => frame_label(project, *handle),
        ParameterValue::Animation(i) => animation_name(*i),
        ParameterValue::Directions(mask) => format_directions(*mask),
        ParameterValue::Effect(effect) => effect_label(project, *effect),
        ParameterValue::String(s) if param.code == 64 => {
            // The editor stores built-in effects as strings, including an
            // empty name for "none". Shader filenames retain their extension.
            INK_EFFECTS
                .iter()
                .find(|(_, name)| s == name)
                .map_or_else(|| format!("{s:?}"), |(id, _)| ink_effect_name(*id))
        }
        ParameterValue::String(s) => format!("{s:?}"),
        ParameterValue::Color(c) => format_color(*c),
        ParameterValue::Sample { handle, name, .. } => {
            // Recent builds strip names from events but keep them in the sound bank.
            match (name.as_str(), project.sound_name(u32::from(*handle))) {
                ("", None) => format!("Sample#{handle}"),
                ("", Some(stored)) => format!("{stored:?}"),
                (name, _) => format!("{name:?}"),
            }
        }
        ParameterValue::Position(at) => format_placement(project, at),
        ParameterValue::Create {
            object_info,
            placement,
        } => format!(
            "{} at {} on layer {}",
            object_label(project, *object_info),
            format_placement(project, placement),
            // Stored from zero; the editor and layer expressions count from one.
            i32::from(placement.layer) + 1
        ),
        ParameterValue::Shoot {
            object_info,
            speed,
            placement,
        } => format!(
            "{} at speed {speed} from {}",
            object_label(project, *object_info),
            format_placement(project, placement)
        ),
        ParameterValue::Zone { x1, y1, x2, y2 } => format!("zone ({x1}, {y1})-({x2}, {y2})"),
        ParameterValue::Click {
            button,
            double_click,
        } => {
            let button = match button {
                0 => "left",
                1 => "middle",
                2 => "right",
                _ => "unknown",
            };
            let double = if *double_click { " (double-click)" } else { "" };
            format!("{button} button{double}")
        }
        ParameterValue::Group { .. } => group_title(param).unwrap_or_default(),
        ParameterValue::GroupPointer { id, .. } => format!("group #{id}"),
        ParameterValue::Comment { id } => format!("comment #{id}"),
        ParameterValue::Expressions { comparison, tokens } => {
            let expr = format_expressions(project, tokens);
            match param.code {
                23 | 46 => format!("{} {expr}", comparison_op(*comparison)),
                52 => format!("GlobalValue({expr})"),
                59 => format!("GlobalString$({expr})"),
                _ => expr,
            }
        }
        ParameterValue::PackedTests {
            flag_mask,
            flag_states,
            entries,
        } => packed_tests(project, owner, *flag_mask, *flag_states, entries)
            .collect::<Vec<_>>()
            .join(" && "),
        ParameterValue::ObjectScope { object_infos } => object_infos
            .iter()
            .map(|&oi| object_label(project, oi))
            .collect::<Vec<_>>()
            .join(", "),
        ParameterValue::Extension {
            ext_type,
            ext_code,
            raw_len,
            ..
        } => format!("ExtensionData(type={ext_type}, code={ext_code}, {raw_len} bytes)"),
        ParameterValue::Raw { len, hex_preview } => {
            format!("Raw(code={}, {len} bytes: {hex_preview})", param.code)
        }
    }
}

fn packed_tests<'a>(
    project: &'a dyn Names,
    owner: u16,
    flag_mask: u32,
    flag_states: u32,
    entries: &'a [PackedVariableEntry],
) -> impl Iterator<Item = String> + 'a {
    let flags = (0..32)
        .filter(move |n| (flag_mask >> n) & 1 != 0)
        .map(move |n| {
            let state = if (flag_states >> n) & 1 != 0 {
                "on"
            } else {
                "off"
            };
            format!("Flag[{n}] is {state}")
        });
    let values = entries.iter().map(move |e| {
        let index = indexed_name(
            e.index as usize,
            alterable_value_name(project, owner, e.index as u16),
        );
        let value = match e.value {
            ScalarValue::Int(v) => v.to_string(),
            ScalarValue::Double(v) => format!("{v:?}"),
        };
        format!("AltVal[{index}] {} {value}", comparison_op(e.comparison))
    });
    flags.chain(values)
}

fn indexed_name(index: usize, name: Option<&str>) -> String {
    name.map_or_else(|| index.to_string(), |name| format!("{index} {name:?}"))
}

fn alterable_value_name(project: &dyn Names, object_info: u16, index: u16) -> Option<&str> {
    let object = project.object(object_info)?;
    object
        .alterable_values
        .get(usize::from(index))?
        .name
        .as_deref()
        .filter(|n| !n.is_empty())
}

fn alterable_string_name(project: &dyn Names, object_info: u16, index: u16) -> Option<&str> {
    let object = project.object(object_info)?;
    object
        .alterable_strings
        .get(usize::from(index))?
        .name
        .as_deref()
        .filter(|n| !n.is_empty())
}

fn format_duration(ms: i32) -> String {
    if ms != 0 && ms % 10 == 0 {
        format!("{}s", f64::from(ms) / 1000.0)
    } else {
        format!("{ms}ms")
    }
}

/// Formats a `COLORREF` (red in the lowest byte) as `#rrggbb`.
#[must_use]
pub fn format_color(color: u32) -> String {
    let [r, g, b, _] = color.to_le_bytes();
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn format_placement(project: &dyn Names, at: &Placement) -> String {
    match at.relative_to {
        Some(parent) => {
            let parent = if (parent & 0x8000) != 0 {
                format!("Qualifier#{}", parent & 0x7FFF)
            } else {
                object_label(project, parent)
            };
            format!("({}, {}) from {parent}", at.x, at.y)
        }
        None => format!("({}, {})", at.x, at.y),
    }
}

fn frame_label(project: &dyn Names, handle: u16) -> String {
    project
        .frame_name(handle)
        .unwrap_or_else(|| format!("handle {handle}"))
}

fn effect_label(project: &dyn Names, effect: u16) -> String {
    if effect & 0x1000 != 0 {
        let index = usize::from(effect & 0x0FFF);
        return project
            .shader_name(index)
            .map_or_else(|| format!("Shader#{index}"), |name| format!("{name:?}"));
    }
    ink_effect_name(effect)
}

const INK_EFFECTS: &[(u16, &str)] = &[
    (0, ""),
    (2, "Invert"),
    (9, "Add"),
    (10, "Mono"),
    (11, "Sub"),
];

/// The string stored in a project's effect selection parameter.
#[must_use]
pub fn project_ink_effect(effect: u16) -> Option<&'static str> {
    INK_EFFECTS
        .iter()
        .find(|(id, _)| *id == effect)
        .map(|(_, name)| *name)
}

/// Name of a built-in ink effect.
#[must_use]
pub fn ink_effect_name(effect: u16) -> String {
    match effect {
        0 => "none".to_string(),
        1 => "semi-transparent".to_string(),
        n => {
            project_ink_effect(n).map_or_else(|| format!("ink effect {n}"), str::to_ascii_lowercase)
        }
    }
}

fn format_directions(mask: u32) -> String {
    if mask == u32::MAX {
        return "any direction".to_string();
    }
    let set: Vec<String> = (0..32)
        .filter(|n| (mask >> n) & 1 != 0)
        .map(|n: u32| n.to_string())
        .collect();
    match set.as_slice() {
        [one] => one.clone(),
        many => format!("one of [{}]", many.join(", ")),
    }
}

/// Name of an animation sequence. Sequences from 12 on are user-defined.
#[must_use]
pub fn animation_name(index: u16) -> String {
    const NAMES: [&str; 12] = [
        "Stopped",
        "Walking",
        "Running",
        "Appearing",
        "Disappearing",
        "Bouncing",
        "Shooting",
        "Jumping",
        "Falling",
        "Climbing",
        "Crouch down",
        "Stand up",
    ];
    NAMES
        .get(usize::from(index))
        .map_or_else(|| format!("Animation#{index}"), ToString::to_string)
}

/// Name of a Windows virtual-key code.
#[must_use]
pub fn key_name(vk: u16) -> String {
    let name = match vk {
        0x01 => "Left mouse button",
        0x02 => "Right mouse button",
        0x04 => "Middle mouse button",
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x10 => "Shift",
        0x11 => "Ctrl",
        0x12 => "Alt",
        0x13 => "Pause",
        0x14 => "Caps Lock",
        0x1B => "Escape",
        0x20 => "Space",
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "Left Arrow",
        0x26 => "Up Arrow",
        0x27 => "Right Arrow",
        0x28 => "Down Arrow",
        0x2C => "Print Screen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x5B => "Left Windows",
        0x5C => "Right Windows",
        0x6A => "Numpad *",
        0x6B => "Numpad +",
        0x6D => "Numpad -",
        0x6E => "Numpad .",
        0x6F => "Numpad /",
        0x90 => "Num Lock",
        0x91 => "Scroll Lock",
        0xA0 => "Left Shift",
        0xA1 => "Right Shift",
        0xA2 => "Left Ctrl",
        0xA3 => "Right Ctrl",
        0xA4 => "Left Alt",
        0xA5 => "Right Alt",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        0x30..=0x39 | 0x41..=0x5A => {
            return char::from(vk as u8).to_string();
        }
        0x60..=0x69 => return format!("Numpad {}", vk - 0x60),
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        _ => return format!("key {vk:#04x}"),
    };
    name.to_string()
}

fn joystick_name(mask: u16) -> String {
    let parts: Vec<String> = (0..16)
        .filter(|bit| (mask >> bit) & 1 != 0)
        .map(|bit| match bit {
            0 => "Up".to_string(),
            1 => "Down".to_string(),
            2 => "Left".to_string(),
            3 => "Right".to_string(),
            n => format!("Button {}", n - 3),
        })
        .collect();
    if parts.is_empty() {
        "nothing".to_string()
    } else {
        parts.join("+")
    }
}

const MINUS: i16 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    Open,
    Close,
    Comma,
    Operator,
    Operand,
}

const fn token_kind(tok: &ExpressionToken) -> TokenKind {
    match (tok.object_type, tok.num) {
        (-1, -1) => TokenKind::Open,
        (-1, -2) => TokenKind::Close,
        (-1, -3) => TokenKind::Comma,
        (0, _) => TokenKind::Operator,
        _ => TokenKind::Operand,
    }
}

/// Formats an expression stream.
///
/// Function tokens imply their opening parenthesis: the stream holds only the closing one. An
/// operand directly followed by another operand or by `(` is therefore a call.
#[must_use]
pub fn format_expressions(project: &dyn Names, tokens: &[ExpressionToken]) -> String {
    let calls = find_calls(project, tokens);
    let mut out = String::new();
    // True while the next operand or minus sign attaches without a space.
    let mut at_start = true;
    for (tok, is_call) in tokens.iter().zip(calls) {
        match token_kind(tok) {
            TokenKind::Open => {
                out.push('(');
                at_start = true;
            }
            TokenKind::Close => {
                out.push(')');
                at_start = false;
            }
            TokenKind::Comma => {
                out.push_str(", ");
                at_start = true;
            }
            TokenKind::Operator if tok.num == MINUS && at_start => out.push('-'),
            TokenKind::Operator => {
                let op = project
                    .ace_db()
                    .expression_name(0, tok.num)
                    .unwrap_or_else(|| format!("op{}", tok.num));
                let _ = write!(out, " {op} ");
                at_start = true;
            }
            TokenKind::Operand => {
                out.push_str(&format_operand(project, tok));
                at_start = is_call;
                if at_start {
                    out.push('(');
                }
            }
        }
    }
    out
}

/// Decides which operands are calls.
///
/// `f(-1)` and `f - 1` produce the same tokens around `f`, so those are settled by counting: every
/// closing parenthesis without an explicit partner must belong to a call. Functions known to take
/// arguments are considered first.
fn find_calls(project: &dyn Names, tokens: &[ExpressionToken]) -> Vec<bool> {
    let mut calls = vec![false; tokens.len()];
    let mut ambiguous = Vec::new();
    let mut unmatched = 0i32;
    for (idx, tok) in tokens.iter().enumerate() {
        match token_kind(tok) {
            TokenKind::Open => unmatched -= 1,
            TokenKind::Close => unmatched += 1,
            TokenKind::Operand => match tokens.get(idx + 1).map(|next| (token_kind(next), next)) {
                Some((TokenKind::Open | TokenKind::Operand, _)) => {
                    calls[idx] = true;
                    unmatched -= 1;
                }
                Some((TokenKind::Operator, next)) if next.num == MINUS => ambiguous.push(idx),
                _ => {}
            },
            TokenKind::Comma | TokenKind::Operator => {}
        }
    }
    if unmatched > 0 {
        let db = project.ace_db();
        ambiguous.sort_by_key(|&idx| {
            match db.is_function(tokens[idx].object_type, tokens[idx].num) {
                Some(true) => 0,
                None => 1,
                Some(false) => 2,
            }
        });
        for &idx in ambiguous.iter().take(unmatched as usize) {
            calls[idx] = true;
        }
    }
    calls
}

fn format_operand(project: &dyn Names, tok: &ExpressionToken) -> String {
    match (tok.object_type, tok.num, &tok.data) {
        (-1, 0, ExpressionData::Int(v)) => return v.to_string(),
        (-1, 23, ExpressionData::Double(v)) => return format!("{v:?}"),
        (-1, 3, ExpressionData::String(s)) => return format!("{s:?}"),
        (-1, 24, ExpressionData::VariableIndex(i)) => {
            return global_value_label(project, *i);
        }
        (-1, 50, ExpressionData::VariableIndex(i)) => {
            return global_string_label(project, *i);
        }
        _ => {}
    }
    let name = project
        .ace_db()
        .expression_name(tok.object_type, tok.num)
        .unwrap_or_else(|| format!("Expression({}, {})", tok.object_type, tok.num));
    if tok.object_type < 0 && tok.object_type != -7 {
        return name;
    }
    let subject = resolve_subject(project, tok.object_type, tok.object_info);
    match (tok.num, &tok.data) {
        (16, ExpressionData::VariableIndex(i)) => format!(
            "{subject}.{name}[{}]",
            indexed_name(
                usize::from(*i),
                alterable_value_name(project, tok.object_info, *i)
            )
        ),
        (19, ExpressionData::VariableIndex(i)) => format!(
            "{subject}.{name}[{}]",
            indexed_name(
                usize::from(*i),
                alterable_string_name(project, tok.object_info, *i)
            )
        ),
        _ => format!("{subject}.{name}"),
    }
}

#[must_use]
pub const fn comparison_op(code: i16) -> &'static str {
    match code {
        0 => "==",
        1 => "!=",
        2 => "<=",
        3 => "<",
        4 => ">=",
        5 => ">",
        _ => "?=",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_shown_in_reading_order() {
        assert_eq!(format_color(0x0033_66FF), "#ff6633");
    }

    #[test]
    fn durations_keep_their_precision() {
        assert_eq!(format_duration(1500), "1.5s");
        assert_eq!(format_duration(10), "0.01s");
        assert_eq!(format_duration(33), "33ms");
        assert_eq!(format_duration(0), "0ms");
    }

    #[test]
    fn names_keys_and_joystick_masks() {
        assert_eq!(key_name(0x41), "A");
        assert_eq!(key_name(0x70), "F1");
        assert_eq!(key_name(0x62), "Numpad 2");
        assert_eq!(joystick_name(0x11), "Up+Button 1");
    }

    #[test]
    fn summarizes_direction_masks() {
        assert_eq!(format_directions(1 << 8), "8");
        assert_eq!(format_directions(0x101), "one of [0, 8]");
        assert_eq!(format_directions(u32::MAX), "any direction");
    }
}
