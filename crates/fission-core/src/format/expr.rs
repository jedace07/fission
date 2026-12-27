// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Expression token stream pretty-printing and call-parenthesis disambiguation.

use std::fmt::Write;

use crate::ast::{ExpressionData, ExpressionToken};

use super::Names;
use super::params::{
    alterable_string_name, alterable_value_name, global_string_label, global_value_label,
    indexed_name, resolve_subject,
};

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
                if let Some(op) = project.ace_db().expression_name(0, tok.num) {
                    let _ = write!(out, " {op} ");
                } else {
                    let _ = write!(out, " op{} ", tok.num);
                }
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
    let fallback;
    let name = if let Some(name) = project.ace_db().expression_name(tok.object_type, tok.num) {
        name
    } else {
        fallback = format!("Expression({}, {})", tok.object_type, tok.num);
        &fallback
    };
    if tok.object_type < 0 && tok.object_type != -7 {
        return name.to_owned();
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
