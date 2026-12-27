// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Finds the events that mention something.

use std::collections::BTreeMap;

use eframe::egui::{self, Ui};
use fission_core::Project;
use fission_core::xref::{XrefRole, XrefTarget};

use crate::command::ViewCommand;
use crate::cx::Cx;
use crate::icons::Icon;
use crate::place::QueryKind;
use crate::sheet::Sheet;
use crate::style::{size, space};
use crate::widgets::{self, Row};

#[derive(Default)]
pub struct References {
    /// Results of the query they were found for.
    results: Option<((QueryKind, String), Sheet)>,
    selected: Option<(usize, usize)>,
}

impl References {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        super::body(ui, cx, |ui, cx| {
            query_bar(ui, cx);
            ui.add_space(space::XS);
            if cx.place.query.trim().is_empty() {
                self.results = None;
                suggestions(ui, cx);
                return;
            }
            self.results(ui, cx);
        });
    }

    fn results(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let query = (cx.place.query_kind, cx.place.query.clone());
        let sheet = match &mut self.results {
            Some((found_for, sheet)) if *found_for == query => sheet,
            slot => {
                self.selected = None;
                let sheet = search(cx.project, query.0, &query.1);
                &mut slot.insert((query, sheet)).1
            }
        };
        if sheet.is_empty() {
            let detail = "No event mentions this.";
            widgets::empty_state(ui, Icon::References, "No references", detail, cx.colors);
            return;
        }

        ui.horizontal(|ui| {
            let count = sheet.event_count();
            let noun = if count == 1 { "event" } else { "events" };
            let label = subject(cx.project, cx.place.query_kind, &cx.place.query).map_or_else(
                || format!("{count} {noun}"),
                |name| format!("{count} {noun} mention {name}"),
            );
            widgets::hint(ui, &label, cx.colors);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let open = ui.add_enabled(
                    self.selected.is_some(),
                    egui::Button::new("Show in event sheet"),
                );
                if open.clicked()
                    && let Some((frame, event)) = self.selected
                {
                    cx.go(cx.place.with_event(frame, event));
                }
            });
        });
        if cx.input.take(ViewCommand::Deselect) {
            self.selected = None;
        }
        if let Some(chosen) = sheet.show(ui, cx, self.selected) {
            self.selected = Some(chosen);
        }
    }
}

fn query_bar(ui: &mut Ui, cx: &mut Cx<'_>) {
    let kind = cx.place.query_kind;
    ui.horizontal(|ui| {
        widgets::segmented(ui, &mut cx.place.query_kind, QueryKind::ALL, cx.colors);
    });
    if cx.place.query_kind != kind {
        cx.place.query.clear();
    }
    let hint = match cx.place.query_kind {
        QueryKind::Text => "Text inside a string",
        QueryKind::Loop => "Part of a loop's name",
        QueryKind::Object => "Object name or handle",
        QueryKind::Sound => "Sound name or handle",
        QueryKind::GlobalValue | QueryKind::GlobalString => "Name or number",
    };
    ui.scope(|ui| {
        ui.set_max_width(size::LIST * 2.0);
        widgets::filter_field(ui, &mut cx.place.query, hint, cx.input, cx.colors);
    });
}

/// Everything the query could be about, to pick from while it is empty.
fn suggestions(ui: &mut Ui, cx: &mut Cx<'_>) {
    let project = cx.project;
    // The query to run and how it is listed.
    let options: Vec<(String, String)> = match cx.place.query_kind {
        QueryKind::Text => {
            let detail = "Type a word to find every event that contains it.";
            widgets::empty_state(ui, Icon::References, "Find references", detail, cx.colors);
            return;
        }
        QueryKind::Loop => project
            .xrefs()
            .fastloop_names()
            .into_iter()
            .map(|name| (name.clone(), name))
            .collect(),
        QueryKind::Object => project
            .objects()
            .iter()
            .map(|o| (o.handle.to_string(), o.name.clone()))
            .collect(),
        QueryKind::Sound => project
            .sound_entries()
            .iter()
            .map(|s| (s.handle.to_string(), s.name.clone()))
            .collect(),
        QueryKind::GlobalValue => (0..project.global_values().len())
            .map(|i| (i.to_string(), global_name(project, i, true)))
            .collect(),
        QueryKind::GlobalString => (0..project.global_strings().len())
            .map(|i| (i.to_string(), global_name(project, i, false)))
            .collect(),
    };
    if options.is_empty() {
        let detail = "This project has none.";
        widgets::empty_state(ui, Icon::References, "Nothing to find", detail, cx.colors);
        return;
    }
    let outcome = widgets::list(
        ui,
        "suggestions",
        options.len(),
        None,
        cx.input,
        cx.colors,
        |i| Row::new(options[i].1.as_str(), ""),
    );
    if let Some(row) = outcome.selected {
        cx.place.query.clone_from(&options[row].0);
    }
}

fn global_name(project: &Project, index: usize, value: bool) -> String {
    let name = if value {
        project.global_values().get(index).map(|v| &v.name)
    } else {
        project.global_strings().get(index).map(|s| &s.name)
    };
    match name {
        Some(Some(name)) => format!("{index}  {name}"),
        _ if value => format!("Global value {index}"),
        _ => format!("Global string {index}"),
    }
}

/// Targets matching a query. Numbers are handles, and anything else is part of a name.
fn targets(project: &Project, kind: QueryKind, query: &str) -> Vec<XrefTarget> {
    let needle = query.trim().to_lowercase();
    let number = needle.parse::<usize>().ok();
    let picks = |index: usize, name: &str| match number {
        Some(n) => n == index,
        None => widgets::matches(name, &needle),
    };
    match kind {
        QueryKind::Text => vec![XrefTarget::StringContains(needle)],
        QueryKind::Loop => vec![XrefTarget::Fastloop(needle)],
        QueryKind::Object => project
            .objects()
            .iter()
            .filter(|o| picks(usize::from(o.handle), &o.name))
            .map(|o| XrefTarget::Object(o.handle))
            .collect(),
        QueryKind::Sound => project
            .sound_entries()
            .iter()
            .filter(|s| picks(s.handle as usize, &s.name))
            .filter_map(|s| u16::try_from(s.handle).ok())
            .map(XrefTarget::Sample)
            .collect(),
        QueryKind::GlobalValue => project
            .global_values()
            .iter()
            .filter(|v| picks(v.index, v.name.as_deref().unwrap_or_default()))
            .map(|v| XrefTarget::GlobalValue(v.index))
            .collect(),
        QueryKind::GlobalString => project
            .global_strings()
            .iter()
            .filter(|s| picks(s.index, s.name.as_deref().unwrap_or_default()))
            .map(|s| XrefTarget::GlobalString(s.index))
            .collect(),
    }
}

fn search(project: &Project, kind: QueryKind, query: &str) -> Sheet {
    // An event can mention the same thing several times, but is listed once.
    let mut events: BTreeMap<(usize, usize), Vec<XrefRole>> = BTreeMap::new();
    for target in targets(project, kind, query) {
        for hit in project.xrefs().find(&target) {
            let roles = events
                .entry((hit.frame_index, hit.event_index))
                .or_default();
            if !roles.contains(&hit.role) {
                roles.push(hit.role);
            }
        }
    }
    let captions = events.into_iter().map(|((frame, event), roles)| {
        let roles: Vec<&str> = roles.into_iter().map(role_label).collect();
        let name = &project.frames()[frame].name;
        (frame, event, format!("{name}  ·  {}", roles.join(", ")))
    });
    Sheet::of_events(project, captions)
}

const fn role_label(role: XrefRole) -> &'static str {
    match role {
        XrefRole::Read => "reads it",
        XrefRole::Write => "changes it",
        XrefRole::Trigger => "runs on it",
        XrefRole::Call => "calls it",
        XrefRole::Reference => "mentions it",
    }
}

/// Name of what a numeric query stands for.
fn subject(project: &Project, kind: QueryKind, query: &str) -> Option<String> {
    let number: usize = query.trim().parse().ok()?;
    match kind {
        QueryKind::Object => project
            .object_by_handle(u16::try_from(number).ok()?)
            .map(|o| o.name.clone()),
        QueryKind::Sound => project
            .sound_by_handle(u32::try_from(number).ok()?)
            .map(|s| s.name.clone()),
        QueryKind::GlobalValue => Some(global_name(project, number, true)),
        QueryKind::GlobalString => Some(global_name(project, number, false)),
        QueryKind::Text | QueryKind::Loop => None,
    }
}
