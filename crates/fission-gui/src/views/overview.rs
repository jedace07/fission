// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! What the project is and how much of everything it has.

use eframe::egui::{self, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};

use crate::command::{Command, Export};
use crate::cx::Cx;
use crate::icons;
use crate::place::Section;
use crate::style::{radius, size, space, text};
use crate::{theme, widgets};

const TILE: Vec2 = egui::vec2(168.0, 84.0);

pub fn show(ui: &mut Ui, cx: &mut Cx<'_>) {
    super::body(ui, cx, |ui, cx| {
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(980.0);
                tiles(ui, cx);
                ui.add_space(space::XL);
                ui.horizontal_wrapped(|ui| {
                    let has_animations = cx.project.objects().iter().any(|o| {
                        matches!(
                            &o.visual,
                            Some(fission_core::ast::ObjectVisual::Active { animations })
                                if crate::sprites::has_multiframe_animation(animations)
                        )
                    });
                    let has_assets = !cx.project.image_entries().is_empty()
                        || has_animations
                        || !cx.project.sound_entries().is_empty();
                    let export_btn = egui::Button::new("Export all assets…")
                        .fill(theme::mix(
                            cx.colors.panel,
                            cx.colors.accent,
                            if cx.colors.dark { 0.20 } else { 0.28 },
                        ))
                        .stroke(Stroke::new(1.0, cx.colors.accent.gamma_multiply(0.65)));
                    if ui
                        .add_enabled(has_assets && !cx.exporting, export_btn)
                        .on_hover_text(
                            "Export all images, animations (GIFs), and sounds to a folder",
                        )
                        .clicked()
                    {
                        cx.commands.push(Command::Export(Export::AllAssets));
                    }
                    ui.add_space(space::SM);
                    let button = egui::Button::new("Save as .mfa (experimental)");
                    let shortcut = crate::command::SAVE_PROJECT.shortcut_text(ui.ctx());
                    if ui
                        .add_enabled(!cx.building, button)
                        .on_hover_text(format!("Reconstruct a Fusion .mfa project · {shortcut}"))
                        .clicked()
                    {
                        cx.commands.push(Command::SaveProject);
                    }
                    let warning =
                        "Rebuilt .mfa files have not yet been verified in the Fusion editor.";
                    widgets::hint(ui, warning, cx.colors);
                });
                ui.add_space(space::XL);
                application(ui, cx);
                packed_files(ui, cx);
            });
    });
}

/// Counts that open their section.
fn tiles(ui: &mut Ui, cx: &mut Cx<'_>) {
    let project = cx.project;
    let events: usize = project.frames().iter().map(|f| f.events.events.len()).sum();
    let globals = project.global_values().len() + project.global_strings().len();
    let animations = project
        .objects()
        .iter()
        .filter(|o| {
            matches!(
                &o.visual,
                Some(fission_core::ast::ObjectVisual::Active { animations })
                    if crate::sprites::has_multiframe_animation(animations)
            )
        })
        .count();
    let tiles = [
        (Section::Frames, project.frames().len(), "Frames"),
        (Section::Frames, events, "Events"),
        (Section::Objects, project.objects().len(), "Objects"),
        (Section::Globals, globals, "Global values"),
        (
            Section::Extensions,
            project.extensions().len(),
            "Extensions",
        ),
        (Section::Images, project.image_entries().len(), "Images"),
        (Section::Animations, animations, "Animations"),
        (Section::Sounds, project.sound_entries().len(), "Sounds"),
        (Section::Shaders, project.shaders().len(), "Shaders"),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(space::MD);
        for (section, value, label) in tiles {
            if tile(ui, cx, section, value, label) {
                cx.commands.push(Command::Section(section));
            }
        }
    });
}

fn tile(ui: &mut Ui, cx: &Cx<'_>, section: Section, value: usize, label: &str) -> bool {
    let colors = cx.colors;
    let (rect, response) = ui.allocate_exact_size(TILE, Sense::click());
    let fill = if response.hovered() {
        theme::mix(colors.panel, colors.text, 0.06)
    } else {
        colors.panel
    };
    let stroke = Stroke::new(1.0, colors.border.gamma_multiply(0.6));
    ui.painter()
        .rect(rect, radius::CARD, fill, stroke, StrokeKind::Inside);
    let inner = rect.shrink(14.0);
    ui.painter().text(
        inner.left_top(),
        egui::Align2::LEFT_TOP,
        widgets::count(value),
        egui::FontId::proportional(text::HEADING),
        colors.text,
    );
    ui.painter().text(
        inner.left_bottom(),
        egui::Align2::LEFT_BOTTOM,
        label,
        egui::FontId::proportional(text::LABEL),
        colors.muted,
    );
    icons::paint(
        ui.painter(),
        section.icon(),
        inner.right_top() + egui::vec2(-size::ICON / 2.0, size::ICON / 2.0),
        size::ICON,
        colors.accent,
    );
    response
        .widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, format!("{value} {label}")));
    response.clicked()
}

fn application(ui: &mut Ui, cx: &Cx<'_>) {
    let (project, colors) = (cx.project, cx.colors);
    let summary = project.summary();
    let runtime = &summary.ccn_header;
    widgets::section(ui, "Application", colors, |ui| {
        widgets::property_grid(ui, "application", |ui| {
            let mut optional = |label: &str, value: Option<&str>| {
                if let Some(value) = value.filter(|v| !v.is_empty()) {
                    widgets::property(ui, label, value, colors);
                }
            };
            optional("Name", summary.app_name.as_deref());
            optional("Author", summary.author.as_deref());
            optional("Copyright", summary.copyright.as_deref());
            optional("Editor file", summary.editor_filename.as_deref());

            let edition = if summary.plus { "2.5+" } else { "2.5" };
            let encoding = if runtime.unicode { "Unicode" } else { "ANSI" };
            let engine = format!(
                "Fusion {edition}, build {}, {encoding}",
                runtime.product_build
            );
            widgets::property(ui, "Engine", engine, colors);
            if let Some(header) = project.app_header() {
                let window = format!(
                    "{} × {} at {} frames per second",
                    header.window_width, header.window_height, header.frame_rate
                );
                widgets::property(ui, "Window", window, colors);
            }
            widgets::property(ui, "File", summary.source_path.clone(), colors);
        });
    });
}

fn packed_files(ui: &mut Ui, cx: &Cx<'_>) {
    let files = cx.project.package().packed_files();
    if files.is_empty() {
        return;
    }
    let title = format!("Packed files ({})", files.len());
    widgets::section(ui, &title, cx.colors, |ui| {
        egui::Grid::new("packed_files")
            .num_columns(2)
            .spacing([space::XL, 4.0])
            .show(ui, |ui| {
                for file in files {
                    ui.label(RichText::new(&file.name).size(text::LABEL));
                    let size = widgets::file_size(file.raw_size);
                    widgets::hint(ui, &size, cx.colors);
                    ui.end_row();
                }
            });
    });
}
