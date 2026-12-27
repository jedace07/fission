// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Object definitions with a preview of how each one looks.

use eframe::egui::{self, Rect, RichText, Sense, Ui, WidgetInfo, pos2};
use fission_core::ast::{ObjectInfo, ObjectVisual, ScalarValue};
use fission_core::format::ink_effect_name;

use crate::command::{self, Command, Export, ViewCommand};
use crate::cx::{Cx, object_icon};
use crate::icons::Icon;
use crate::look::Look;
use crate::place::QueryKind;
use crate::sprites::SpriteViewer;
use crate::style::{space, text};
use crate::viewport::{self, Viewport};
use crate::widgets::{self, Row};

pub struct Objects {
    filter: String,
    sprites: SpriteViewer,
    preview: Viewport,
    previewed: Option<u16>,
}

impl Default for Objects {
    fn default() -> Self {
        Self {
            filter: String::new(),
            sprites: SpriteViewer::default(),
            preview: Viewport::new(4.0),
            previewed: None,
        }
    }
}

impl Objects {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let project = cx.project;
        if cx.place.object.is_none()
            && let Some(first) = project.objects().first()
        {
            cx.place.object = Some(first.handle);
        }
        super::list_panel(ui, cx, |ui, cx| self.list(ui, cx));
        let Some(object) = cx.place.object.and_then(|h| project.object_by_handle(h)) else {
            super::body(ui, cx, |ui, cx| {
                let detail = "Pick one from the list to see how it looks and what it stores.";
                widgets::empty_state(ui, Icon::Object, "No object selected", detail, cx.colors);
            });
            return;
        };

        super::header(
            ui,
            cx,
            &object.name,
            |ui, cx| widgets::badge(ui, &object.type_name, cx.colors),
            |ui, cx| match &object.visual {
                Some(ObjectVisual::Active { animations }) if !animations.is_empty() => {
                    self.sprites.export_menu(ui, cx, object.handle, animations);
                }
                Some(visual) => {
                    if let Some(index) = visual
                        .first_image()
                        .and_then(|h| cx.project.image_index(u32::from(h)))
                    {
                        let tip = command::EXPORT.tooltip(ui.ctx());
                        let clicked = ui.button("Export PNG").on_hover_text(tip).clicked();
                        if clicked || cx.input.take(ViewCommand::Export) {
                            cx.commands.push(Command::Export(Export::Image(index)));
                        }
                    }
                }
                None => {}
            },
        );
        super::inspector(ui, cx, |ui, cx| {
            egui::ScrollArea::vertical()
                .id_salt("object_details")
                .auto_shrink(false)
                .show(ui, |ui| details(ui, cx, object));
        });
        super::stage(ui, cx, |ui, cx| match &object.visual {
            Some(ObjectVisual::Active { animations }) => {
                self.sprites.show(ui, cx, object.handle, animations);
            }
            _ => self.still(ui, cx, object),
        });
    }

    fn list(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let (project, colors) = (cx.project, cx.colors);
        let hint = "Filter by name or type";
        widgets::filter_field(ui, &mut self.filter, hint, cx.input, colors);
        let needle = self.filter.trim().to_lowercase();
        let shown: Vec<&ObjectInfo> = project
            .objects()
            .iter()
            .filter(|o| {
                widgets::matches(&o.name, &needle) || widgets::matches(&o.type_name, &needle)
            })
            .collect();
        if shown.is_empty() && !project.objects().is_empty() {
            widgets::no_matches(ui, &mut self.filter, "objects", colors);
            return;
        }
        let selected = cx
            .place
            .object
            .and_then(|h| shown.iter().position(|o| o.handle == h));
        let outcome = widgets::list(
            ui,
            "objects",
            shown.len(),
            selected,
            cx.input,
            colors,
            |i| {
                let object = shown[i];
                let subtitle = match &object.visual {
                    Some(ObjectVisual::Active { animations }) if !animations.is_empty() => {
                        format!(
                            "{} · {}",
                            object.type_name,
                            widgets::counted(animations.len(), "anim")
                        )
                    }
                    _ => object.type_name.clone(),
                };
                Row::new(&object.name, subtitle)
                    .icon(object_icon(object))
                    .dimmed(cx.usage.instances_of(object.handle).is_empty())
            },
        );
        if let Some(row) = outcome.selected {
            cx.place.object = Some(shown[row].handle);
        }
    }

    /// A single picture, for objects that don't animate.
    fn still(&mut self, ui: &mut Ui, cx: &mut Cx<'_>, object: &ObjectInfo) {
        if self.previewed != Some(object.handle) {
            self.previewed = Some(object.handle);
            self.preview.fit();
        }
        let Some(look) = Look::known(cx.project, object) else {
            let detail = "Its extension draws it while the game runs, if it is visible at all.";
            widgets::empty_state(ui, object_icon(object), "No preview", detail, cx.colors);
            return;
        };
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(egui::Role::Image, true, "Object preview"));
        let bounds: Rect = look.bounds(pos2(0.0, 0.0), cx.project, cx.images);
        self.preview.update(&response, bounds, cx.input);
        let painter = ui.painter_at(rect);
        viewport::paint_checkerboard(&painter, self.preview.to_screen(bounds), cx.colors.dark);
        look.paint(&painter, &self.preview, bounds, cx.images, 1.0, cx.colors);
        viewport::controls(ui, rect, &mut self.preview, cx.colors, |_| {});
    }
}

fn details(ui: &mut Ui, cx: &mut Cx<'_>, object: &ObjectInfo) {
    let colors = cx.colors;
    actions(ui, cx, object);

    widgets::section(ui, "Properties", colors, |ui| {
        widgets::property_grid(ui, "properties", |ui| {
            widgets::property(ui, "Handle", object.handle.to_string(), colors);
            let visible = if object.visible_at_start { "Yes" } else { "No" };
            widgets::property(ui, "Visible at start", visible, colors);
            if object.opacity() < 1.0 {
                let opacity = format!("{:.0}%", object.opacity() * 100.0);
                widgets::property(ui, "Opacity", opacity, colors);
            }
            let effect = object
                .shader_index
                .and_then(|i| usize::try_from(i).ok())
                .and_then(|i| cx.project.shaders().iter().find(|s| s.index == i))
                .map(fission_core::ast::ShaderEntry::label);
            match (effect, object.ink_effect_number()) {
                (Some(shader), _) => widgets::property(ui, "Shader", shader, colors),
                (None, 0) => {}
                (None, n) => widgets::property(ui, "Ink effect", ink_effect_name(n), colors),
            }
            if let Some(value) = object.counter_initial {
                widgets::property(ui, "Initial value", value.to_string(), colors);
            }
            if let Some(ObjectVisual::Text { font, .. }) = object.visual
                && let Some(font) = cx.project.font_by_handle(font)
            {
                let label = format!("{}, {} px", font.face, font.height);
                widgets::property(ui, "Font", label, colors);
            }
            if !object.qualifiers.is_empty() {
                let list: Vec<String> = object.qualifiers.iter().map(u16::to_string).collect();
                widgets::property(ui, "Qualifiers", list.join(", "), colors);
            }
        });
    });

    if !object.initial_paragraphs.is_empty() {
        widgets::section(ui, "Text", colors, |ui| {
            for paragraph in &object.initial_paragraphs {
                ui.add(egui::Label::new(RichText::new(paragraph).size(text::LABEL)).wrap());
            }
        });
    }
    if !object.alterable_values.is_empty() {
        widgets::section(ui, "Alterable values", colors, |ui| {
            widgets::property_grid(ui, "values", |ui| {
                for value in &object.alterable_values {
                    let name = slot_name(value.name.as_deref(), value.index);
                    widgets::property(ui, &name, scalar(value.initial), colors);
                }
            });
        });
    }
    if !object.alterable_strings.is_empty() {
        widgets::section(ui, "Alterable strings", colors, |ui| {
            widgets::property_grid(ui, "strings", |ui| {
                for value in &object.alterable_strings {
                    let name = slot_name(value.name.as_deref(), value.index);
                    widgets::property(ui, &name, format!("{:?}", value.initial), colors);
                }
            });
        });
    }
}

fn actions(ui: &mut Ui, cx: &mut Cx<'_>, object: &ObjectInfo) {
    if super::wide_button(ui, Icon::References, "Find references").clicked() {
        let query = object.handle.to_string();
        cx.go(cx.place.with_query(QueryKind::Object, query));
    }

    let usage = cx.usage;
    let placements = usage.instances_of(object.handle);
    ui.add_space(space::SM);
    if placements.is_empty() {
        let detail = "Not placed in any frame. Events may still create it.";
        ui.scope(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            widgets::hint(ui, detail, cx.colors);
        });
        ui.add_space(space::LG);
        return;
    }
    widgets::section(ui, "Placed in", cx.colors, |ui| {
        // One link per frame, to the object's first placement there.
        for group in placements.chunk_by(|a, b| a.0 == b.0) {
            let (frame, instance) = group[0];
            let count = group.len();
            let name = &cx.project.frames()[frame].name;
            let label = if count == 1 {
                name.clone()
            } else {
                format!("{name} ({count} times)")
            };
            let link = egui::Link::new(RichText::new(label).size(text::LABEL));
            if ui.add(link).clicked() {
                cx.go(cx.place.with_instance(frame, instance));
            }
        }
    });
}

fn slot_name(name: Option<&str>, index: usize) -> String {
    match name {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => format!("#{index}"),
    }
}

pub fn scalar(value: ScalarValue) -> String {
    match value {
        ScalarValue::Int(v) => v.to_string(),
        ScalarValue::Double(v) => v.to_string(),
    }
}
