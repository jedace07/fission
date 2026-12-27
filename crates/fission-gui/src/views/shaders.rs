// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Shader sources, or what compiled shaders say about themselves.

use eframe::egui::{self, RichText, Ui};
use fission_core::ast::{ShaderAlias, ShaderEntry};

use crate::command::{self, Command, Export, ViewCommand};
use crate::cx::Cx;
use crate::icons::Icon;
use crate::style::text;
use crate::widgets::{self, Row};

pub fn show(ui: &mut Ui, cx: &mut Cx<'_>) {
    let shaders = cx.project.shaders();
    if cx.place.shader.is_none()
        && let Some(first) = shaders.first()
    {
        cx.place.shader = Some(first.index);
    }
    super::list_panel(ui, cx, |ui, cx| {
        ui.horizontal(|ui| {
            widgets::caption(ui, &format!("Shaders ({})", shaders.len()), cx.colors);
            if !shaders.is_empty() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!cx.exporting, egui::Button::new("Export all…").small())
                        .on_hover_text("Export every shader to a folder")
                        .clicked()
                    {
                        cx.commands.push(Command::Export(Export::AllShaders));
                    }
                });
            }
        });
        let selected = cx
            .place
            .shader
            .and_then(|i| shaders.iter().position(|s| s.index == i));
        let outcome = widgets::list(
            ui,
            "shaders",
            shaders.len(),
            selected,
            cx.input,
            cx.colors,
            |i| {
                let shader = &shaders[i];
                let kind = if shader.source.is_some() {
                    "source"
                } else {
                    "compiled"
                };
                Row::new(shader.label(), kind)
            },
        );
        if let Some(row) = outcome.selected {
            cx.place.shader = Some(shaders[row].index);
        }
    });

    let selected = cx.place.shader;
    let Some(shader) = shaders.iter().find(|s| Some(s.index) == selected) else {
        super::body(ui, cx, |ui, cx| {
            let (title, detail) = if shaders.is_empty() {
                ("No shaders", "This project has no shader bank.")
            } else {
                ("No shader selected", "Pick one to read its code.")
            };
            widgets::empty_state(ui, Icon::Shader, title, detail, cx.colors);
        });
        return;
    };
    header(ui, cx, shader);
    super::body(ui, cx, |ui, cx| {
        egui::ScrollArea::both()
            .id_salt(("shader", shader.index))
            .auto_shrink(false)
            .show(ui, |ui| contents(ui, cx, shader));
    });
}

fn header(ui: &mut Ui, cx: &mut Cx<'_>, shader: &ShaderEntry) {
    super::header(
        ui,
        cx,
        &shader.label(),
        |ui, cx| {
            if shader.uses_background {
                widgets::badge(ui, "reads the background", cx.colors);
            }
        },
        |ui, cx| {
            if super::header_action(ui, cx, "Export", &command::EXPORT, ViewCommand::Export) {
                cx.commands
                    .push(Command::Export(Export::Shader(shader.index)));
            }
            if let Some(source) = &shader.source
                && super::header_action(ui, cx, "Copy", &command::COPY, ViewCommand::Copy)
            {
                super::copy(cx, source.clone(), "shader source");
            }
        },
    );
}

fn contents(ui: &mut Ui, cx: &Cx<'_>, shader: &ShaderEntry) {
    let colors = cx.colors;
    match &shader.alias {
        Some(ShaderAlias::Matched(_)) => {
            widgets::hint(ui, "Filename inferred from matching shader code.", colors);
        }
        Some(ShaderAlias::Generated(_)) => widgets::hint(
            ui,
            "The build removed this filename. Fission assigned a replacement.",
            colors,
        ),
        None => {}
    }
    if !shader.parameters.is_empty() {
        widgets::section(ui, "Parameters", colors, |ui| {
            ui.horizontal_wrapped(|ui| {
                for parameter in &shader.parameters {
                    widgets::badge(ui, &parameter.name, colors);
                }
            });
        });
    }
    if let Some(source) = &shader.source {
        let code = RichText::new(source).monospace().size(text::MONO);
        ui.add(egui::Label::new(code).extend());
        return;
    }
    let Some(info) = &shader.reflection else {
        widgets::hint(ui, "The compiled code couldn't be read.", colors);
        return;
    };
    widgets::section(ui, "Compiled code", colors, |ui| {
        widgets::property_grid(ui, "reflection", |ui| {
            if let Some(model) = &info.shader_model {
                widgets::property(ui, "Shader model", model.clone(), colors);
            }
            if let Some(count) = info.instruction_count {
                widgets::property(ui, "Instructions", count.to_string(), colors);
            }
            let variants = shader.bytecode.len().to_string();
            widgets::property(ui, "Variants", variants, colors);
            for (label, names) in [
                ("Resources", &info.resources),
                ("Constants", &info.constants),
            ] {
                if !names.is_empty() {
                    widgets::property(ui, label, names.join(", "), colors);
                }
            }
        });
    });
}
