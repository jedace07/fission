// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Global values and strings with their starting contents.

use eframe::egui::Ui;

use crate::command::ViewCommand;
use crate::cx::Cx;
use crate::icons::Icon;
use crate::place::QueryKind;
use crate::views::objects::scalar;
use crate::widgets::{self, Row};

#[derive(Default)]
pub struct Globals {
    filter: String,
    selected: Option<(QueryKind, usize)>,
}

struct Entry {
    kind: QueryKind,
    index: usize,
    name: String,
    value: String,
}

impl Globals {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let project = cx.project;
        let named = |name: &Option<String>, kind: &str, index: usize| {
            name.as_ref().map_or_else(
                || format!("{kind} {index}"),
                |name| format!("{index}  {name}"),
            )
        };
        let values = project.global_values().iter().map(|v| Entry {
            kind: QueryKind::GlobalValue,
            index: v.index,
            name: named(&v.name, "Global value", v.index),
            value: scalar(v.value),
        });
        let strings = project.global_strings().iter().map(|s| Entry {
            kind: QueryKind::GlobalString,
            index: s.index,
            name: named(&s.name, "Global string", s.index),
            value: format!("{:?}", s.value),
        });
        let needle = self.filter.trim().to_lowercase();
        let shown: Vec<Entry> = values
            .chain(strings)
            .filter(|e| widgets::matches(&e.name, &needle) || widgets::matches(&e.value, &needle))
            .collect();

        let has_any = !project.global_values().is_empty() || !project.global_strings().is_empty();
        super::body(ui, cx, |ui, cx| {
            if !has_any {
                let detail = "This project has no global values or strings.";
                widgets::empty_state(ui, Icon::Variable, "No globals", detail, cx.colors);
                return;
            }
            ui.set_max_width(980.0);
            let selected = self
                .selected
                .and_then(|s| shown.iter().position(|e| (e.kind, e.index) == s));
            ui.horizontal(|ui| {
                ui.with_layout(
                    eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
                    |ui| {
                        let clicked = ui
                            .add_enabled(
                                selected.is_some(),
                                eframe::egui::Button::new("Find references"),
                            )
                            .on_hover_text("Find events referencing the selected global")
                            .clicked();
                        if clicked && let Some(row) = selected {
                            open(cx, &shown[row]);
                        }
                        let hint = "Filter by name or contents";
                        widgets::filter_field(ui, &mut self.filter, hint, cx.input, cx.colors);
                    },
                );
            });
            if shown.is_empty() {
                widgets::no_matches(ui, &mut self.filter, "globals", cx.colors);
                return;
            }
            if cx.input.take(ViewCommand::Deselect) {
                self.selected = None;
            }
            let outcome = widgets::list(
                ui,
                "globals",
                shown.len(),
                selected,
                cx.input,
                cx.colors,
                |i| {
                    let entry = &shown[i];
                    let icon = if entry.kind == QueryKind::GlobalValue {
                        Icon::Counter
                    } else {
                        Icon::Text
                    };
                    Row::new(entry.name.as_str(), elide(&entry.value)).icon(icon)
                },
            );
            if let Some(row) = outcome.selected {
                self.selected = Some((shown[row].kind, shown[row].index));
            }
            if let Some(row) = outcome.double_clicked {
                open(cx, &shown[row]);
            }
        });
    }
}

fn open(cx: &mut Cx<'_>, entry: &Entry) {
    cx.go(cx.place.with_query(entry.kind, entry.index.to_string()));
}

fn elide(value: &str) -> String {
    const MAX: usize = 70;
    if value.chars().count() <= MAX {
        return value.to_owned();
    }
    value.chars().take(MAX).chain(['…']).collect()
}
