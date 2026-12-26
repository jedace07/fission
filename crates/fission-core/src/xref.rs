use std::collections::HashMap;

use serde::Serialize;

use crate::ast::{ExpressionData, ExpressionToken, Frame, Parameter, ParameterValue};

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
#[derive(Debug, Clone)]
pub enum XrefTarget {
    GlobalValue(usize),
    GlobalString(usize),
    Object(u16),
    Fastloop(String),
    Sample(u16),
    ExtensionAce { object_type: i16, num: i16 },
    StringContains(String),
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
                    if cnd.object_type >= 0 && (cnd.object_info & 0x8000) == 0 {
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
                    // On Loop (-1, -16)
                    if cnd.object_type == -1 && cnd.num == -16 {
                        for loop_name in extract_loop_names(&cnd.parameters) {
                            idx.push_fastloop(
                                loop_name,
                                hit(frame, ev.index, XrefRole::Trigger, "On Loop".into()),
                            );
                        }
                    }
                    // Compare Global Value (-1, -8 or -28..-39)
                    if cnd.object_type == -1
                        && (cnd.num == -8 || (-39..=-28).contains(&cnd.num))
                        && let Some(gv) = extract_var_index(cnd.parameters.first())
                    {
                        idx.push_global_value(
                            gv,
                            hit(
                                frame,
                                ev.index,
                                XrefRole::Read,
                                "Compare Global Value".into(),
                            ),
                        );
                    }
                    // Compare Global String (-1, -9)
                    if cnd.object_type == -1
                        && cnd.num == -9
                        && let Some(gs) = extract_var_index(cnd.parameters.first())
                    {
                        idx.push_global_string(
                            gs,
                            hit(
                                frame,
                                ev.index,
                                XrefRole::Read,
                                "Compare Global String".into(),
                            ),
                        );
                    }

                    for p in &cnd.parameters {
                        idx.index_parameter(frame, ev.index, p, XrefRole::Read);
                    }
                }

                for act in &ev.actions {
                    if act.object_type >= 0 && (act.object_info & 0x8000) == 0 {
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
                    // Start / Stop / Set Index Loop (-1, 14..=16)
                    if act.object_type == -1 && matches!(act.num, 14..=16) {
                        let detail = match act.num {
                            14 => "Start Loop",
                            15 => "Stop Loop",
                            _ => "Set Loop Index",
                        };
                        for loop_name in extract_loop_names(&act.parameters) {
                            idx.push_fastloop(
                                loop_name,
                                hit(frame, ev.index, XrefRole::Call, detail.into()),
                            );
                        }
                    }
                    // Set/Add/Sub Global Value (-1, 3..=5 | 26..=28)
                    if act.object_type == -1
                        && matches!(act.num, 3..=5 | 26..=28)
                        && let Some(gv) = extract_var_index(act.parameters.first())
                    {
                        idx.push_global_value(
                            gv,
                            hit(
                                frame,
                                ev.index,
                                XrefRole::Write,
                                format!("Global Value action {}", act.num),
                            ),
                        );
                    }
                    // Set Global String (-1, 19)
                    if act.object_type == -1
                        && act.num == 19
                        && let Some(gs) = extract_var_index(act.parameters.first())
                    {
                        idx.push_global_string(
                            gs,
                            hit(frame, ev.index, XrefRole::Write, "Set Global String".into()),
                        );
                    }

                    for p in &act.parameters {
                        idx.index_parameter(frame, ev.index, p, XrefRole::Reference);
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
            ParameterValue::Object { object_info, .. }
            | ParameterValue::Create { object_info, .. }
            | ParameterValue::Shoot { object_info, .. } => {
                if (*object_info & 0x8000) == 0 {
                    self.push_object(
                        *object_info,
                        hit(frame, event_index, role, format!("param code {}", p.code)),
                    );
                }
            }
            ParameterValue::Sample { handle, name, .. } => {
                self.samples.entry(*handle).or_default().push(hit(
                    frame,
                    event_index,
                    role,
                    format!("sample {name:?}"),
                ));
            }
            ParameterValue::String(s) if !s.is_empty() => {
                self.string_literals.push((
                    s.clone(),
                    hit(frame, event_index, role, format!("string {s:?}")),
                ));
            }
            ParameterValue::Variables { entries } => {
                for e in entries {
                    if e.is_global {
                        self.push_global_value(
                            e.index as usize,
                            hit(frame, event_index, XrefRole::Read, "packed compare".into()),
                        );
                    }
                }
            }
            ParameterValue::Expressions { tokens, .. } => {
                self.index_expressions(frame, event_index, tokens);
            }
            _ => {}
        }
    }

    fn index_expressions(&mut self, frame: &Frame, event_index: usize, tokens: &[ExpressionToken]) {
        for tok in tokens {
            if tok.object_type >= 0 && tok.object_info != 0 && (tok.object_info & 0x8000) == 0 {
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

fn extract_var_index(param: Option<&Parameter>) -> Option<usize> {
    match &param?.value {
        ParameterValue::Int(v) if *v >= 0 => Some(*v as usize),
        ParameterValue::Short(v) if *v >= 0 => Some(*v as usize),
        _ => None,
    }
}

fn extract_loop_names(params: &[Parameter]) -> Vec<String> {
    let mut out = Vec::new();
    let Some(first) = params.first() else {
        return out;
    };
    match &first.value {
        ParameterValue::Short(id) => out.push(format!("InlinedLoop#{id}")),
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
