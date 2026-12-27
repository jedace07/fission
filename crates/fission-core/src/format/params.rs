// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Parameter formatting and static lookup tables (keys, joysticks, animations, ink effects).

use std::fmt::Write;

use crate::ast::{
    PackedVariableEntry, Parameter, ParameterValue, Placement, QUALIFIER_BIT, ScalarValue,
    builtin_object_type_name, is_qualifier,
};

use super::Names;
use super::expr::format_expressions;

/// Bit of an event group's flags that marks it as disabled when the frame starts.
const GROUP_INACTIVE: u16 = 0x01;

pub(super) fn global_value_label(project: &dyn Names, index: u16) -> String {
    let index = usize::from(index);
    global_label("GlobalValue", index, project.global_value(index))
}

pub(super) fn global_string_label(project: &dyn Names, index: u16) -> String {
    let index = usize::from(index);
    global_label("GlobalString", index, project.global_string(index))
}

fn global_label(kind: &str, index: usize, name: Option<&str>) -> String {
    name.map_or_else(
        || format!("{kind}#{index}"),
        |name| format!("{kind}({name:?} #{index})"),
    )
}

pub(super) fn group_title(param: &Parameter) -> Option<String> {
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

#[must_use]
pub fn resolve_subject(project: &dyn Names, object_type: i16, object_info: u16) -> String {
    if object_type == -7 {
        return format!("Player {}", object_info.wrapping_add(1));
    }
    if object_type < 0 {
        return builtin_object_type_name(object_type).to_string();
    }
    if is_qualifier(object_info) {
        return format!("Qualifier#{}", object_info & !QUALIFIER_BIT);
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

pub(super) fn packed_tests<'a>(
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

pub(super) fn indexed_name(index: usize, name: Option<&str>) -> String {
    name.map_or_else(|| index.to_string(), |name| format!("{index} {name:?}"))
}

pub(super) fn alterable_value_name(
    project: &dyn Names,
    object_info: u16,
    index: u16,
) -> Option<&str> {
    let object = project.object(object_info)?;
    object
        .alterable_values
        .get(usize::from(index))?
        .name
        .as_deref()
        .filter(|n| !n.is_empty())
}

pub(super) fn alterable_string_name(
    project: &dyn Names,
    object_info: u16,
    index: u16,
) -> Option<&str> {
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
            let parent = if is_qualifier(parent) {
                format!("Qualifier#{}", parent & !QUALIFIER_BIT)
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
