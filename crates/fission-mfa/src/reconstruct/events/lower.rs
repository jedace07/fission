// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Undoes build 284+ / 296+ compiler optimizations back into editor-format ACEs.

use fission_core::ast::{
    INHERIT_SELECTION, ParameterValue, RUN_CHILD_EVENTS, ScalarValue, is_object,
};
use fission_core::error::Result;
use fission_core::parse::events::{global_comparison, parse_packed_tests};

use crate::codec::Binary;

use super::Converter;
use super::wire::{Ace, Parameter, le16};

pub(super) const LOOPS_ARE_NUMBERED: &str =
    "fast loops have lost their names in some frames. They are called \"Loop\" and their number";
pub(super) const END_OF_EXPRESSION: [u8; 4] = [0; 4];

const COMPARE_VALUE: i16 = -27;

impl Converter<'_> {
    /// Undoes the compiler's changes to a condition.
    pub(super) fn lower_condition(&mut self, mut condition: Ace, out: &mut Vec<Ace>) {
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
    pub(super) fn lower_action(&mut self, mut action: Ace, out: &mut Vec<Ace>) {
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
}

/// Splits the merged tests of flags and Alterable Values into conditions using `fission-core`'s
/// canonical `parse_packed_tests` decoder.
fn expand_tests(host: &Ace, data: &[u8]) -> Result<Vec<Ace>> {
    const FLAG_OFF: i16 = -24;
    const FLAG_ON: i16 = -25;
    let ParameterValue::PackedTests {
        flag_mask,
        flag_states,
        entries,
    } = parse_packed_tests(data)?
    else {
        return Ok(Vec::new());
    };
    let mut tests: Vec<Ace> = (0..32)
        .filter(|n| flag_mask >> n & 1 != 0)
        .map(|n| {
            let num = if flag_states >> n & 1 != 0 {
                FLAG_ON
            } else {
                FLAG_OFF
            };
            host.sibling(num, vec![literal(22, 0, ScalarValue::Int(n))])
        })
        .collect();
    for entry in entries {
        tests.push(host.sibling(
            COMPARE_VALUE,
            vec![
                variable(50, entry.index),
                literal(23, entry.comparison, entry.value),
            ],
        ));
    }
    Ok(tests)
}

pub(super) fn loop_name(number: i32) -> String {
    format!("Loop {number}")
}

/// Names of qualifiers that were found in projects.
pub(super) fn qualifier_name(number: u16) -> String {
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

fn variable(code: i16, index: u32) -> Parameter {
    let mut data = Vec::with_capacity(6);
    (index as u16).write(&mut data);
    0u32.write(&mut data);
    Parameter { code, data }
}

/// An expression that is a number.
pub(super) fn literal(code: i16, comparison: i16, value: ScalarValue) -> Parameter {
    let mut data = Vec::new();
    comparison.write(&mut data);
    push_literal(value, &mut data);
    data.extend_from_slice(&END_OF_EXPRESSION);
    Parameter { code, data }
}

pub(super) fn push_literal(value: ScalarValue, out: &mut Vec<u8>) {
    match value {
        ScalarValue::Int(value) => {
            [-1i16, 0, 10].write(out);
            value.write(out);
        }
        ScalarValue::Double(value) => {
            [-1i16, 23, 18].write(out);
            out.extend_from_slice(&value.to_le_bytes());
            (value as f32).write(out);
        }
    }
}

pub(super) fn push_string_literal(text: &str, out: &mut Vec<u8>) {
    let mut wide = Vec::new();
    push_wide(text, &mut wide);
    [-1i16, 3, 6 + wide.len() as i16].write(out);
    out.extend_from_slice(&wide);
}

/// Appends a string with its terminator.
pub(super) fn push_wide(text: &str, out: &mut Vec<u8>) {
    for unit in text.encode_utf16().chain([0]) {
        unit.write(out);
    }
}
