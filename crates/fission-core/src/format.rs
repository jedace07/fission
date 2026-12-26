use std::fmt::Write;

use crate::ast::{
    Action, Condition, Event, ExpressionData, ExpressionToken, Parameter, ParameterValue,
    ScalarValue, builtin_object_type_name,
};
use crate::project::Project;

/// Formats an entire frame's Event Sheet as readable, indented pseudocode.
#[must_use]
pub fn format_frame_events(project: &Project, frame_index: usize) -> Option<String> {
    let frame = project.frames().get(frame_index)?;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "// Frame {}: \"{}\" ({}x{}, {} events)",
        frame.index,
        frame.name,
        frame.width,
        frame.height,
        frame.events.events.len()
    );

    let mut indent: usize = 0;
    for ev in &frame.events.events {
        // Check for group start/end markers (`Special`, `-10` / `-11`).
        if let Some(first_cnd) = ev.conditions.first()
            && first_cnd.object_type == -1
        {
            if first_cnd.num == -10 {
                let gname = first_cnd
                    .parameters
                    .first()
                    .and_then(|p| match &p.value {
                        ParameterValue::Group { name, id, flags } => {
                            let active = if (flags & 0x01) != 0 {
                                " [inactive]"
                            } else {
                                ""
                            };
                            Some(format!(
                                "{} (id={id}){active}",
                                if name.is_empty() {
                                    "<unnamed>"
                                } else {
                                    name.as_str()
                                }
                            ))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| "<group>".to_string());
                let pad = "  ".repeat(indent);
                let _ = writeln!(out, "\n{pad}=== GROUP {gname} ===");
                indent = indent.saturating_add(1);
                continue;
            }
            if first_cnd.num == -11 {
                indent = indent.saturating_sub(1);
                let pad = "  ".repeat(indent);
                let _ = writeln!(out, "{pad}=== END GROUP ===");
                continue;
            }
        }

        let extra = usize::from(ev.is_child());
        let pad = "  ".repeat(indent + extra);
        let _ = writeln!(out, "{pad}#{}", ev.index);
        for cnd in &ev.conditions {
            let _ = writeln!(out, "{pad}  IF {}", format_condition(project, cnd));
        }
        for act in &ev.actions {
            let _ = writeln!(out, "{pad}  DO {}", format_action(project, act));
        }
    }

    Some(out)
}

/// Formats a single `Event` into a compact human-readable block.
#[must_use]
pub fn format_event(project: &Project, ev: &Event) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "#{}", ev.index);
    for cnd in &ev.conditions {
        let _ = writeln!(out, "  IF {}", format_condition(project, cnd));
    }
    for act in &ev.actions {
        let _ = writeln!(out, "  DO {}", format_action(project, act));
    }
    out
}

#[must_use]
pub fn format_condition(project: &Project, cnd: &Condition) -> String {
    let subject = resolve_subject(project, cnd.object_type, cnd.object_info);
    let neg = if cnd.negated { "NOT " } else { "" };
    let name = project
        .ace_db()
        .condition_name(cnd.object_type, cnd.num)
        .unwrap_or_else(|| format!("Cond({}, {})", cnd.object_type, cnd.num));
    let params = format_param_list(project, &cnd.parameters, cnd.object_type, cnd.num);
    if params.is_empty() {
        format!("{neg}{subject}.{name}")
    } else {
        format!("{neg}{subject}.{name}({params})")
    }
}

#[must_use]
pub fn format_action(project: &Project, act: &Action) -> String {
    let subject = resolve_subject(project, act.object_type, act.object_info);
    let name = project
        .ace_db()
        .action_name(act.object_type, act.num)
        .unwrap_or_else(|| format!("Act({}, {})", act.object_type, act.num));
    let params = format_param_list(project, &act.parameters, act.object_type, act.num);
    if params.is_empty() {
        format!("{subject}.{name}")
    } else {
        format!("{subject}.{name}({params})")
    }
}

#[must_use]
pub fn resolve_subject(project: &Project, object_type: i16, object_info: u16) -> String {
    if object_type < 0 {
        return builtin_object_type_name(object_type).to_string();
    }
    if (object_info & 0x8000) != 0 {
        return format!("Qualifier#{}", object_info & 0x7FFF);
    }
    if let Some(obj) = project.object_by_handle(object_info) {
        return format!("\"{}\"", obj.name);
    }
    format!("{}#{}", builtin_object_type_name(object_type), object_info)
}

fn format_param_list(
    project: &Project,
    params: &[Parameter],
    object_type: i16,
    _num: i16,
) -> String {
    params
        .iter()
        .map(|p| format_parameter(project, p, object_type))
        .collect::<Vec<_>>()
        .join(", ")
}

#[must_use]
pub fn format_parameter(project: &Project, param: &Parameter, _parent_type: i16) -> String {
    match &param.value {
        ParameterValue::Object {
            object_info,
            object_type,
            ..
        } => resolve_subject(project, *object_type, *object_info),
        ParameterValue::Time {
            timer, comparison, ..
        } => format!("{} {}ms", comparison_op(*comparison), timer),
        ParameterValue::Short(v) => {
            if param.code == 49 {
                project.global_value_label(*v as usize)
            } else if param.code == 50 {
                format!("AltVal#{v}")
            } else {
                v.to_string()
            }
        }
        ParameterValue::Int(v) => {
            if param.code == 49 {
                project.global_value_label(*v as usize)
            } else {
                v.to_string()
            }
        }
        ParameterValue::DoubleShort(a, b) => format!("({a}, {b})"),
        ParameterValue::String(s) => format!("{s:?}"),
        ParameterValue::Color(c) => format!("#{c:06x}"),
        ParameterValue::Sample { handle, name, .. } => {
            if name.is_empty() {
                format!("Sample#{handle}")
            } else {
                format!("Sample({name:?}, #{handle})")
            }
        }
        ParameterValue::Position { x, y, layer, .. } => format!("Pos({x}, {y}, layer={layer})"),
        ParameterValue::Create {
            object_info,
            x,
            y,
            layer,
            ..
        } => {
            let name = project
                .object_by_handle(*object_info)
                .map_or_else(|| format!("Obj#{object_info}"), |o| format!("{:?}", o.name));
            format!("Create({name} at ({x}, {y}), layer={layer})")
        }
        ParameterValue::Shoot {
            object_info, speed, ..
        } => format!("Shoot(Obj#{object_info}, speed={speed})"),
        ParameterValue::Zone { x1, y1, x2, y2 } => format!("Zone({x1},{y1}..{x2},{y2})"),
        ParameterValue::Every { delay, .. } => format!("{delay}ms"),
        ParameterValue::Click {
            button,
            double_click,
        } => format!(
            "Click(btn={button}{})",
            if *double_click { ", double" } else { "" }
        ),
        ParameterValue::Group { id, name, .. } => format!("Group({name:?}, id={id})"),
        ParameterValue::GroupPointer { id, .. } => format!("Group#{id}"),
        ParameterValue::Expressions { comparison, tokens } => {
            let expr = format_expressions(project, tokens);
            if *comparison != 0 || matches!(param.code, 27 | 28 | 46 | 52 | 53 | 54) {
                format!("{} {expr}", comparison_op(*comparison))
            } else {
                expr
            }
        }
        ParameterValue::Variables { entries } => entries
            .iter()
            .map(|e| {
                let lhs = if e.is_global {
                    project.global_value_label(e.index as usize)
                } else {
                    format!("AltVal#{}", e.index)
                };
                let rhs = match e.value {
                    ScalarValue::Int(i) => i.to_string(),
                    ScalarValue::Double(d) => d.to_string(),
                };
                format!("{lhs} {} {rhs}", comparison_op(i16::from(e.comparison)))
            })
            .collect::<Vec<_>>()
            .join(" && "),
        ParameterValue::ChildEvent { object_infos } => format!("ChildScope({object_infos:?})"),
        ParameterValue::Extension {
            ext_type,
            ext_code,
            raw_len,
            ..
        } => format!("ExtParam(type={ext_type}, code={ext_code}, {raw_len}B)"),
        ParameterValue::Raw { len, hex_preview } => {
            format!("Raw[code={}, {len}B: {hex_preview}]", param.code)
        }
    }
}

#[must_use]
pub fn format_expressions(project: &Project, tokens: &[ExpressionToken]) -> String {
    let mut out = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        if idx > 0 {
            let prev = &tokens[idx - 1];
            let prev_is_open = matches!(prev.object_type, -1 | 0) && prev.num == -1;
            let cur_is_close_or_comma =
                matches!(tok.object_type, -1 | 0) && matches!(tok.num, -2 | -3);
            if !prev_is_open && !cur_is_close_or_comma && !out.ends_with('(') {
                out.push(' ');
            }
        }

        match (tok.object_type, tok.num, &tok.data) {
            (-1, 0, ExpressionData::Int(v)) => {
                let _ = write!(out, "{v}");
            }
            (-1, 23, ExpressionData::Double(v)) => {
                let _ = write!(out, "{v}");
            }
            (-1, 3, ExpressionData::String(s)) => {
                let _ = write!(out, "{s:?}");
            }
            (-1, 24, ExpressionData::VariableIndex(i)) => {
                out.push_str(&project.global_value_label(usize::from(*i)));
            }
            (-1, 50, ExpressionData::VariableIndex(i)) => {
                out.push_str(&project.global_string_label(usize::from(*i)));
            }
            (0, num, _) => {
                let op = project
                    .ace_db()
                    .expression_name(0, num)
                    .unwrap_or_else(|| format!("op({num})"));
                out.push_str(&op);
            }
            (t, num, data) if t < 0 => {
                let name = project
                    .ace_db()
                    .expression_name(t, num)
                    .unwrap_or_else(|| format!("Sys({t},{num})"));
                out.push_str(&name);
                if let ExpressionData::Short(v) = data {
                    let _ = write!(out, "[{v}]");
                } else if let ExpressionData::Int(v) = data {
                    let _ = write!(out, "[{v}]");
                }
            }
            (t, num, data) => {
                let subj = resolve_subject(project, t, tok.object_info);
                let name = project
                    .ace_db()
                    .expression_name(t, num)
                    .unwrap_or_else(|| format!("Expr({t},{num})"));
                match data {
                    ExpressionData::VariableIndex(i) => {
                        let _ = write!(out, "{subj}.{name}[{i}]");
                    }
                    _ => {
                        let _ = write!(out, "{subj}.{name}");
                    }
                }
            }
        }
    }
    out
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
