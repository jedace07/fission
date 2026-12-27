// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Extensions the project uses and where their names come from.

use eframe::egui::{self, RichText, Stroke, Ui};

use crate::cx::Cx;
use crate::icons::Icon;
use crate::style::{margin, radius, text};
use crate::widgets;

pub fn show(ui: &mut Ui, cx: &mut Cx<'_>) {
    super::body(ui, cx, |ui, cx| {
        let (project, colors) = (cx.project, cx.colors);
        if project.extensions().is_empty() {
            let detail = "This project only uses the objects built into Fusion.";
            widgets::empty_state(ui, Icon::Extension, "No extensions", detail, colors);
            return;
        }
        let schemas = project.ace_db().extension_schemas();
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(980.0);
                for extension in project.extensions() {
                    let schema = schemas.get(&extension.object_type);
                    let name = schema
                        .map(|s| s.extension_name.as_str())
                        .filter(|n| !n.is_empty())
                        .unwrap_or(&extension.name);
                    let objects = project
                        .objects()
                        .iter()
                        .filter(|o| o.object_type == extension.object_type)
                        .count();
                    let facts = schema.map(|schema| {
                        [
                            widgets::counted(schema.conditions.len(), "condition"),
                            widgets::counted(schema.actions.len(), "action"),
                            widgets::counted(schema.expressions.len(), "expression"),
                            format!("names from {}", origin(&schema.source)),
                        ]
                        .join("  ·  ")
                    });
                    let facts = facts
                        .as_deref()
                        .unwrap_or("Its condition, action, and expression names couldn't be read.");
                    egui::Frame::new()
                        .stroke(Stroke::new(1.0, colors.border.gamma_multiply(0.5)))
                        .corner_radius(radius::CARD)
                        .inner_margin(margin::SECTION)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(name).size(text::TITLE));
                                let module = extension.module_name();
                                if module != name {
                                    widgets::badge(ui, &module, colors);
                                }
                                let objects = widgets::counted(objects, "object");
                                widgets::badge(ui, &objects, colors);
                            });
                            widgets::hint(ui, facts, colors);
                        });
                }
            });
    });
}

/// Says where a schema's names were read from.
fn origin(source: &str) -> String {
    let parts: Vec<&str> = source
        .split(" + ")
        .map(|part| match part {
            "edif-json" | "sdk-tables" => "the extension file",
            "bundled" => "Fission's own list",
            "bundled (inferred)" => "Fission's own list, partly inferred from usage",
            other => other,
        })
        .collect();
    parts.join(" and ")
}
