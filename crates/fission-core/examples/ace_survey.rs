// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Surveys ACE usage across a corpus: for every `(kind, object type, num)` prints how often it is
//! used, which parameter-code signatures occur, the current name, and one formatted sample.
//!
//! `cargo run --release --example ace_survey -- [--unresolved] <game>...`
use std::collections::BTreeMap;

use fission_core::Project;
use fission_core::ast::{ParameterValue, builtin_object_type_name};
use fission_core::format::{format_action, format_condition};

#[derive(Default)]
struct Usage {
    count: usize,
    games: usize,
    last_game: usize,
    name: Option<String>,
    signatures: BTreeMap<String, usize>,
    sample: String,
}

type Key = (&'static str, String, i16);

fn type_key(project: &Project, object_type: i16, num: i16) -> String {
    if object_type >= 2 && num.abs() < 80 {
        return "object".into();
    }
    if object_type >= 32 {
        return project
            .extensions()
            .iter()
            .find(|e| e.object_type == object_type)
            .map_or_else(|| format!("ext{object_type}"), |e| e.name.clone());
    }
    format!("{object_type}:{}", builtin_object_type_name(object_type))
}

/// Checks parentheses outside string literals. A stream that closes more calls than it opens means
/// a function was not recognized.
fn is_balanced(text: &str) -> bool {
    let (mut depth, mut in_string, mut chars) = (0i32, false, text.chars());
    while let Some(c) = chars.next() {
        match c {
            '\\' if in_string => {
                chars.next();
            }
            '"' => in_string = !in_string,
            '(' if !in_string => depth += 1,
            ')' if !in_string => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let unresolved_only = args.first().is_some_and(|a| a == "--unresolved");
    if unresolved_only {
        args.remove(0);
    }
    let mut usage: BTreeMap<Key, Usage> = BTreeMap::new();
    let (mut expressions, mut unbalanced) = (0usize, 0usize);
    let mut raw_params: BTreeMap<i16, (usize, String)> = BTreeMap::new();

    for (game, path) in args.iter().enumerate() {
        let project = match Project::open(path) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("skip {path}: {e}");
                continue;
            }
        };
        eprintln!(
            "{path}: build {}, plus={}, {} shaders",
            project.package().context().product_build,
            project.package().context().plus,
            project.shaders().len()
        );
        let mut record =
            |key: Key, name: Option<String>, sig: String, sample: &dyn Fn() -> String| {
                let u = usage.entry(key).or_default();
                u.count += 1;
                if u.games == 0 || u.last_game != game {
                    u.games += 1;
                    u.last_game = game;
                }
                if name.is_some() {
                    u.name = name;
                }
                if u.sample.is_empty() {
                    u.sample = sample();
                }
                *u.signatures.entry(sig).or_default() += 1;
            };
        for ev in project.frames().iter().flat_map(|f| &f.events.events) {
            for p in ev
                .conditions
                .iter()
                .flat_map(|c| &c.parameters)
                .chain(ev.actions.iter().flat_map(|a| &a.parameters))
            {
                match &p.value {
                    ParameterValue::Raw { hex_preview, .. } => {
                        let e = raw_params.entry(p.code).or_default();
                        e.0 += 1;
                        e.1.clone_from(hex_preview);
                    }
                    ParameterValue::Expressions { tokens, .. } => {
                        let text = fission_core::format::format_expressions(&project, tokens);
                        expressions += 1;
                        if !is_balanced(&text) {
                            unbalanced += 1;
                            if unbalanced <= 20 {
                                eprintln!("unbalanced: {text}");
                            }
                        }
                        // Literals carry no name.
                        for t in tokens
                            .iter()
                            .filter(|t| !matches!((t.object_type, t.num), (-1, 0 | 3 | 23)))
                        {
                            record(
                                ("expr", type_key(&project, t.object_type, t.num), t.num),
                                project
                                    .ace_db()
                                    .expression_name(t.object_type, t.num)
                                    .map(str::to_owned),
                                format!("{:?}", std::mem::discriminant(&t.data)),
                                &|| fission_core::format::format_expressions(&project, tokens),
                            );
                        }
                    }
                    _ => {}
                }
            }
            let sig = |ps: &[fission_core::ast::Parameter]| {
                ps.iter()
                    .map(|p| p.code.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            };
            for c in &ev.conditions {
                record(
                    ("cond", type_key(&project, c.object_type, c.num), c.num),
                    project.ace_db().condition_name(c.object_type, c.num),
                    sig(&c.parameters),
                    &|| format_condition(&project, c),
                );
            }
            for a in &ev.actions {
                record(
                    ("act", type_key(&project, a.object_type, a.num), a.num),
                    project.ace_db().action_name(a.object_type, a.num),
                    sig(&a.parameters),
                    &|| format_action(&project, a),
                );
            }
        }
    }

    let total: usize = usage.values().map(|u| u.count).sum();
    let named: usize = usage
        .values()
        .filter(|u| u.name.is_some())
        .map(|u| u.count)
        .sum();
    for ((kind, ty, num), u) in &usage {
        if unresolved_only && u.name.is_some() {
            continue;
        }
        let mut sample = u.sample.clone();
        if sample.len() > 160 {
            let cut = (0..=160)
                .rev()
                .find(|&i| sample.is_char_boundary(i))
                .unwrap_or(0);
            sample.truncate(cut);
        }
        let sigs = if *kind == "expr" {
            String::new()
        } else {
            format!("{:?}", u.signatures)
        };
        println!(
            "{kind}\t{ty}\t{num}\tn={}\tgames={}\t{}\t{sigs}\t{sample}",
            u.count,
            u.games,
            u.name.as_deref().unwrap_or("???"),
        );
    }
    println!("\nresolved {named}/{total} ACE references");
    println!("unbalanced expressions: {unbalanced}/{expressions}");
    for (code, (n, sample)) in raw_params {
        println!("raw parameter code {code}: n={n} e.g. {sample}");
    }
}
