// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::collections::HashMap;

use serde::Serialize;

use crate::ast::{
    ExpressionData, ExpressionToken, Frame, Parameter, ParameterValue, is_object, is_qualifier,
};

/// Whether a cross-reference reads, writes, invokes, or mentions a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum XrefRole {
    Read,
    Write,
    Trigger,
    Call,
    Reference,
}

/// A single cross-reference hit locating an event/condition/action inside a frame.
#[derive(Debug, Clone, Serialize)]
pub struct XrefHit {
    pub frame_index: usize,
    pub frame_name: String,
    pub event_index: usize,
    pub role: XrefRole,
    pub detail: String,
}

/// Query selector for `XrefIndex::find`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XrefTarget {
    GlobalValue(usize),
    GlobalString(usize),
    Object(u16),
    Fastloop(String),
    Sample(u16),
    ExtensionAce { object_type: i16, num: i16 },
    StringContains(String),
}

impl XrefTarget {
    /// Parses a `(kind, target)` pair shared by CLI and MCP tools.
    pub fn parse(kind: &str, target: &str) -> std::result::Result<Self, String> {
        match kind.to_ascii_lowercase().as_str() {
            "global_value" => {
                Ok(Self::GlobalValue(target.parse().map_err(
                    |_| "global_value target must be a non-negative integer",
                )?))
            }
            "global_string" => {
                Ok(Self::GlobalString(target.parse().map_err(
                    |_| "global_string target must be a non-negative integer",
                )?))
            }
            "object" => Ok(Self::Object(
                target
                    .parse()
                    .map_err(|_| "object target must be a u16 handle")?,
            )),
            "fastloop" => Ok(Self::Fastloop(target.to_owned())),
            "sample" => Ok(Self::Sample(
                target
                    .parse()
                    .map_err(|_| "sample target must be a u16 handle")?,
            )),
            "extension_ace" => {
                let (ot, num) = target
                    .split_once(':')
                    .ok_or("extension_ace target must be 'object_type:num'")?;
                Ok(Self::ExtensionAce {
                    object_type: ot.parse().map_err(|_| "invalid object_type integer")?,
                    num: num.parse().map_err(|_| "invalid num integer")?,
                })
            }
            "string" => Ok(Self::StringContains(target.to_owned())),
            other => Err(format!("unsupported xref kind '{other}'")),
        }
    }
}

/// Precomputed cross-reference index across all frames and events in a project.
#[derive(Debug, Default)]
pub struct XrefIndex {
    global_values: HashMap<usize, Vec<XrefHit>>,
    global_strings: HashMap<usize, Vec<XrefHit>>,
    objects: HashMap<u16, Vec<XrefHit>>,
    fastloops: HashMap<String, Vec<XrefHit>>,
    samples: HashMap<u16, Vec<XrefHit>>,
    extension_aces: HashMap<(i16, i16), Vec<XrefHit>>,
    string_literals: Vec<(String, XrefHit)>,
}

impl XrefIndex {
    #[must_use]
    pub fn build(frames: &[Frame]) -> Self {
        let mut idx = Self::default();
        for frame in frames {
            for ev in &frame.events.events {
                for cnd in &ev.conditions {
                    if cnd.object_type >= 0 && !is_qualifier(cnd.object_info) {
                        idx.push_object(
                            cnd.object_info,
                            hit(
                                frame,
                                ev.index,
                                XrefRole::Read,
                                format!("condition ({}, {})", cnd.object_type, cnd.num),
                            ),
                        );
                    }
                    if cnd.object_type >= 32 {
                        idx.push_ext_ace(
                            cnd.object_type,
                            cnd.num,
                            hit(frame, ev.index, XrefRole::Read, "condition".into()),
                        );
                    }
                    // "On loop" and the per-object loop condition
                    if matches!((cnd.object_type, cnd.num), (-1, -16) | (2.., -41)) {
                        for loop_name in extract_loop_names(&cnd.parameters) {
                            idx.push_fastloop(
                                loop_name,
                                hit(frame, ev.index, XrefRole::Trigger, "On loop".into()),
                            );
                        }
                    }
                    for p in &cnd.parameters {
                        idx.index_parameter(frame, ev.index, p, XrefRole::Read);
                    }
                }

                for act in &ev.actions {
                    if act.object_type >= 0 && !is_qualifier(act.object_info) {
                        idx.push_object(
                            act.object_info,
                            hit(
                                frame,
                                ev.index,
                                XrefRole::Write,
                                format!("action ({}, {})", act.object_type, act.num),
                            ),
                        );
                    }
                    if act.object_type >= 32 {
                        idx.push_ext_ace(
                            act.object_type,
                            act.num,
                            hit(frame, ev.index, XrefRole::Call, "action".into()),
                        );
                    }
                    let loop_role = match (act.object_type, act.num) {
                        (-1, 14) => Some("Start loop"),
                        (-1, 15) => Some("Stop loop"),
                        (-1, 16) => Some("Set loop index"),
                        (2.., 76 | 77) => Some("Start loop for each object"),
                        _ => None,
                    };
                    if let Some(detail) = loop_role {
                        for loop_name in extract_loop_names(&act.parameters) {
                            idx.push_fastloop(
                                loop_name,
                                hit(frame, ev.index, XrefRole::Call, detail.into()),
                            );
                        }
                    }
                    for p in &act.parameters {
                        idx.index_parameter(frame, ev.index, p, XrefRole::Write);
                    }
                }
            }
        }
        idx
    }

    #[must_use]
    pub fn find(&self, target: &XrefTarget) -> Vec<XrefHit> {
        match target {
            XrefTarget::GlobalValue(i) => self.global_values.get(i).cloned().unwrap_or_default(),
            XrefTarget::GlobalString(i) => self.global_strings.get(i).cloned().unwrap_or_default(),
            XrefTarget::Object(oi) => self.objects.get(oi).cloned().unwrap_or_default(),
            XrefTarget::Fastloop(name) => {
                let needle = name.to_ascii_lowercase();
                self.fastloops
                    .iter()
                    .filter(|(k, _)| k.to_ascii_lowercase().contains(&needle))
                    .flat_map(|(_, v)| v.iter().cloned())
                    .collect()
            }
            XrefTarget::Sample(h) => self.samples.get(h).cloned().unwrap_or_default(),
            XrefTarget::ExtensionAce { object_type, num } => self
                .extension_aces
                .get(&(*object_type, *num))
                .cloned()
                .unwrap_or_default(),
            XrefTarget::StringContains(needle) => {
                let lower = needle.to_ascii_lowercase();
                self.string_literals
                    .iter()
                    .filter(|(s, _)| s.to_ascii_lowercase().contains(&lower))
                    .map(|(_, h)| h.clone())
                    .collect()
            }
        }
    }

    #[must_use]
    pub fn fastloop_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.fastloops.keys().cloned().collect();
        names.sort();
        names
    }

    fn index_parameter(
        &mut self,
        frame: &Frame,
        event_index: usize,
        p: &Parameter,
        role: XrefRole,
    ) {
        match &p.value {
            ParameterValue::Object {
                object_type,
                object_info,
                ..
            } if *object_type >= 0 => {
                self.push_param_object(frame, event_index, *object_info, p.code);
            }
            ParameterValue::Position(placement) => {
                if let Some(parent) = placement.relative_to {
                    self.push_param_object(frame, event_index, parent, p.code);
                }
            }
            ParameterValue::Create {
                object_info,
                placement,
            }
            | ParameterValue::Shoot {
                object_info,
                placement,
                ..
            } => {
                self.push_param_object(frame, event_index, *object_info, p.code);
                if let Some(parent) = placement.relative_to {
                    self.push_param_object(frame, event_index, parent, p.code);
                }
            }
            ParameterValue::ObjectScope { object_infos } => {
                for &object_info in object_infos {
                    self.push_param_object(frame, event_index, object_info, p.code);
                }
            }
            // The only operand that names a variable is the one being tested or assigned.
            ParameterValue::GlobalValue(i) => self.push_global_value(
                usize::from(*i),
                hit(frame, event_index, role, "Global Value operand".into()),
            ),
            ParameterValue::GlobalString(i) => self.push_global_string(
                usize::from(*i),
                hit(frame, event_index, role, "Global String operand".into()),
            ),
            ParameterValue::Sample { handle, name, .. } => {
                self.samples.entry(*handle).or_default().push(hit(
                    frame,
                    event_index,
                    XrefRole::Reference,
                    format!("sample {name:?}"),
                ));
            }
            ParameterValue::String(s) if !s.is_empty() => {
                self.string_literals.push((
                    s.clone(),
                    hit(
                        frame,
                        event_index,
                        XrefRole::Reference,
                        format!("string {s:?}"),
                    ),
                ));
            }
            ParameterValue::Expressions { tokens, .. } => {
                self.index_expressions(frame, event_index, tokens);
            }
            _ => {}
        }
    }

    fn push_param_object(
        &mut self,
        frame: &Frame,
        event_index: usize,
        object_info: u16,
        param_code: i16,
    ) {
        if !is_qualifier(object_info) {
            self.push_object(
                object_info,
                hit(
                    frame,
                    event_index,
                    XrefRole::Reference,
                    format!("param code {param_code}"),
                ),
            );
        }
    }

    fn index_expressions(&mut self, frame: &Frame, event_index: usize, tokens: &[ExpressionToken]) {
        for tok in tokens {
            if is_object(tok.object_type) && !is_qualifier(tok.object_info) {
                self.push_object(
                    tok.object_info,
                    hit(
                        frame,
                        event_index,
                        XrefRole::Read,
                        format!("expr ({}, {})", tok.object_type, tok.num),
                    ),
                );
            }
            if tok.object_type >= 32 {
                self.push_ext_ace(
                    tok.object_type,
                    tok.num,
                    hit(frame, event_index, XrefRole::Read, "expression".into()),
                );
            }
            match (tok.object_type, tok.num, &tok.data) {
                (-1, 24, ExpressionData::VariableIndex(i)) => {
                    self.push_global_value(
                        usize::from(*i),
                        hit(
                            frame,
                            event_index,
                            XrefRole::Read,
                            "expr GlobalValue".into(),
                        ),
                    );
                }
                (-1, 50, ExpressionData::VariableIndex(i)) => {
                    self.push_global_string(
                        usize::from(*i),
                        hit(
                            frame,
                            event_index,
                            XrefRole::Read,
                            "expr GlobalString".into(),
                        ),
                    );
                }
                (-1, 3, ExpressionData::String(s)) if !s.is_empty() => {
                    self.string_literals.push((
                        s.clone(),
                        hit(
                            frame,
                            event_index,
                            XrefRole::Read,
                            format!("expr string {s:?}"),
                        ),
                    ));
                }
                _ => {}
            }
        }
    }

    fn push_global_value(&mut self, id: usize, h: XrefHit) {
        self.global_values.entry(id).or_default().push(h);
    }

    fn push_global_string(&mut self, id: usize, h: XrefHit) {
        self.global_strings.entry(id).or_default().push(h);
    }

    fn push_object(&mut self, oi: u16, h: XrefHit) {
        self.objects.entry(oi).or_default().push(h);
    }

    fn push_fastloop(&mut self, name: String, h: XrefHit) {
        self.fastloops.entry(name).or_default().push(h);
    }

    fn push_ext_ace(&mut self, object_type: i16, num: i16, h: XrefHit) {
        self.extension_aces
            .entry((object_type, num))
            .or_default()
            .push(h);
    }
}

fn hit(frame: &Frame, event_index: usize, role: XrefRole, detail: String) -> XrefHit {
    XrefHit {
        frame_index: frame.index,
        frame_name: frame.name.clone(),
        event_index,
        role,
        detail,
    }
}

fn extract_loop_names(params: &[Parameter]) -> Vec<String> {
    let mut out = Vec::new();
    let Some(first) = params.first() else {
        return out;
    };
    match &first.value {
        ParameterValue::Loop(id) => out.push(format!("Loop#{id}")),
        ParameterValue::String(s) if !s.is_empty() => out.push(s.clone()),
        ParameterValue::Expressions { tokens, .. } => {
            for tok in tokens {
                if let ExpressionData::String(s) = &tok.data
                    && !s.is_empty()
                {
                    out.push(s.clone());
                }
            }
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{XrefIndex, XrefTarget};
    use crate::ast::{
        Action, Event, ExpressionData, ExpressionToken, Frame, FrameEvents, Parameter,
        ParameterValue, Placement,
    };

    #[test]
    fn indexes_handle_zero_expressions_and_placements() {
        let frame = Frame {
            index: 0,
            name: "Main".into(),
            events: FrameEvents {
                events: vec![Event {
                    index: 0,
                    flags: 0,
                    restricted: 0,
                    restrict_cpt: 0,
                    conditions: Vec::new(),
                    actions: vec![Action {
                        object_type: -1,
                        num: 0,
                        object_info: 0,
                        object_info_list: 0,
                        event_flags: 0,
                        other_flags: 0,
                        def_type: 0,
                        parameters: vec![
                            Parameter {
                                code: 22,
                                value: ParameterValue::Expressions {
                                    comparison: 0,
                                    tokens: vec![
                                        // Operator (object_type 0) must not match handle 0.
                                        ExpressionToken {
                                            object_type: 0,
                                            num: 2,
                                            object_info: 0,
                                            object_info_list: 0,
                                            data: ExpressionData::None,
                                        },
                                        // Real object handle 0 must be indexed.
                                        ExpressionToken {
                                            object_type: 2,
                                            num: 11,
                                            object_info: 0,
                                            object_info_list: 0,
                                            data: ExpressionData::None,
                                        },
                                    ],
                                },
                            },
                            Parameter {
                                code: 16,
                                value: ParameterValue::Position(Placement {
                                    relative_to: Some(5),
                                    ..Placement::default()
                                }),
                            },
                            Parameter {
                                code: 69,
                                value: ParameterValue::ObjectScope {
                                    object_infos: vec![7, 0x8001],
                                },
                            },
                        ],
                    }],
                }],
                ..FrameEvents::default()
            },
            ..Frame::default()
        };

        let index = XrefIndex::build(&[frame]);
        assert_eq!(index.find(&XrefTarget::Object(0)).len(), 1);
        assert_eq!(index.find(&XrefTarget::Object(5)).len(), 1);
        assert_eq!(index.find(&XrefTarget::Object(7)).len(), 1);
        assert!(index.find(&XrefTarget::Object(0x8001)).is_empty());
    }
}
