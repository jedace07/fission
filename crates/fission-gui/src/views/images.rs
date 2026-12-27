// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The image bank as a grid of thumbnails with a zoomable view of the selected image.

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Ui, Vec2, WidgetInfo, vec2};
use fission_core::ast::ObjectVisual;

use crate::command::{self, Command, Export, ViewCommand};
use crate::cx::Cx;
use crate::icons::Icon;
use crate::sprites::thumbnail;
use crate::style::{space, text};
use crate::viewport::{self, Viewport};
use crate::widgets;

const CELL: f32 = 78.0;

pub struct Images {
    view: Viewport,
    shown: Option<usize>,
}

impl Default for Images {
    fn default() -> Self {
        Self {
            view: Viewport::new(4.0),
            shown: None,
        }
    }
}

impl Images {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let count = cx.project.image_entries().len();
        if cx.place.image.is_none() && count > 0 {
            cx.place.image = Some(0);
        }
        super::list_panel(ui, cx, |ui, cx| {
            ui.horizontal(|ui| {
                let title = format!("Images ({})", widgets::count(count));
                widgets::caption(ui, &title, cx.colors);
                if count > 0 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(!cx.exporting, egui::Button::new("Export all…").small())
                            .on_hover_text("Export every image as PNG to a folder")
                            .clicked()
                        {
                            cx.commands.push(Command::Export(Export::AllImages));
                        }
                    });
                }
            });
            grid(ui, cx, count);
        });
        let Some(index) = cx.place.image.filter(|i| *i < count) else {
            super::body(ui, cx, |ui, cx| {
                let (title, detail) = if count == 0 {
                    ("No images", "This project has no image bank.")
                } else {
                    ("No image selected", "Pick one to see it at full size.")
                };
                widgets::empty_state(ui, Icon::Image, title, detail, cx.colors);
            });
            return;
        };
        if self.shown != Some(index) {
            self.shown = Some(index);
            self.view.fit();
        }
        let handle = cx.project.image_entries()[index].handle;
        super::header(
            ui,
            cx,
            &format!("Image {handle}"),
            |_, _| {},
            |ui, cx| {
                let shortcut = command::EXPORT.tooltip(ui.ctx());
                let clicked = ui.button("Export PNG").on_hover_text(shortcut).clicked();
                if clicked || cx.input.take(ViewCommand::Export) {
                    cx.commands.push(Command::Export(Export::Image(index)));
                }
            },
        );
        super::inspector(ui, cx, |ui, cx| {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| details(ui, cx, index));
        });
        super::stage(ui, cx, |ui, cx| self.stage(ui, cx, index));
    }

    fn stage(&mut self, ui: &mut Ui, cx: &mut Cx<'_>, index: usize) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(egui::Role::Image, true, "Image preview"));
        let Some(sprite) = cx.images.get(index).cloned() else {
            if cx.images.has_failed(index) {
                viewport::message(ui, rect, "This image can't be decoded", cx.colors);
            }
            return;
        };
        let bounds = Rect::from_min_size(Pos2::ZERO, sprite.size);
        self.view.update(&response, bounds, cx.input);
        let painter = ui.painter_at(rect);
        let target = self.view.to_screen(bounds);
        viewport::paint_checkerboard(&painter, target, cx.colors.dark);
        sprite.paint(&painter, target, Color32::WHITE);
        viewport::controls(ui, rect, &mut self.view, cx.colors, |_| {});
    }
}

fn grid(ui: &mut Ui, cx: &mut Cx<'_>, count: usize) {
    let columns = ((ui.available_width() + space::XS) / (CELL + space::XS)).floor() as usize;
    let columns = columns.max(1);
    let stride = CELL + space::XS;

    // Arrow keys move by row or by image.
    let mut target = cx.place.image;
    for (command, offset) in [
        (ViewCommand::Next, columns as isize),
        (ViewCommand::Previous, -(columns as isize)),
        (ViewCommand::StepForward, 1),
        (ViewCommand::StepBack, -1),
    ] {
        if cx.input.take(command) && count > 0 {
            target = Some(target.map_or(0, |i| i.saturating_add_signed(offset).min(count - 1)));
        }
    }
    let memory = ui.make_persistent_id("image_grid_revealed");
    let revealed = ui.data(|d| d.get_temp::<Option<usize>>(memory));
    let reveal = target.filter(|_| revealed != Some(target));

    egui::ScrollArea::vertical()
        .id_salt("image_grid")
        .auto_shrink(false)
        .show_viewport(ui, |ui, visible| {
            let rows = count.div_ceil(columns);
            let size = vec2(ui.available_width(), stride * rows as f32);
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            let cell = |index: usize| {
                let position = vec2((index % columns) as f32, (index / columns) as f32);
                Rect::from_min_size(area.min + position * stride, Vec2::splat(CELL))
            };
            if let Some(index) = reveal {
                ui.scroll_to_rect(cell(index), None);
            }
            let first = (visible.top() / stride).floor().max(0.0) as usize * columns;
            let last = (visible.bottom() / stride).ceil() as usize * columns;
            for index in first..last.min(count) {
                let id = ui.scope_id().with(index);
                let response = ui.interact(cell(index), id, Sense::click());
                thumbnail(ui, cx, &response, Some(index), target == Some(index));
                if response.clicked() {
                    target = Some(index);
                }
                let handle = cx.project.image_entries()[index].handle;
                response.on_hover_text(format!("Image {handle}"));
            }
        });
    ui.data_mut(|d| d.insert_temp(memory, target));
    cx.place.image = target;
}

fn details(ui: &mut Ui, cx: &mut Cx<'_>, index: usize) {
    /// Images such as blank placeholders can be shared by hundreds of objects.
    const MAX_USERS: usize = 60;
    let colors = cx.colors;
    let entry = &cx.project.image_entries()[index];
    widgets::section(ui, "Properties", colors, |ui| {
        widgets::property_grid(ui, "image", |ui| {
            widgets::property(ui, "Handle", entry.handle.to_string(), colors);
            if let Some(sprite) = cx.images.peek(index) {
                let pair = |v: Vec2| format!("{}, {}", v.x, v.y);
                let size = format!("{} × {}", sprite.size.x, sprite.size.y);
                widgets::property(ui, "Size", size, colors);
                widgets::property(ui, "Hotspot", pair(sprite.hotspot), colors);
                widgets::property(ui, "Action point", pair(sprite.action_point), colors);
            }
            widgets::property(ui, "Stored", widgets::file_size(entry.raw_size), colors);
        });
    });

    let users = cx.usage.objects_showing(index);
    widgets::section(ui, "Shown by", colors, |ui| {
        if users.is_empty() {
            widgets::hint(ui, "No object uses this image.", colors);
        }
        for handle in users.iter().take(MAX_USERS) {
            let Some(object) = cx.project.object_by_handle(*handle) else {
                continue;
            };
            let animated = matches!(
                &object.visual,
                Some(ObjectVisual::Active { animations })
                    if crate::sprites::has_multiframe_animation(animations)
            );
            ui.horizontal(|ui| {
                let link = egui::Link::new(RichText::new(&object.name).size(text::LABEL));
                if ui.add(link).clicked() {
                    cx.commands.push(Command::Go(cx.place.with_object(*handle)));
                }
                if animated && ui.small_button("Animation").clicked() {
                    cx.commands
                        .push(Command::Go(cx.place.with_animation(*handle)));
                }
            });
        }
        if users.len() > MAX_USERS {
            let rest = format!("and {} more", users.len() - MAX_USERS);
            widgets::hint(ui, &rest, colors);
        }
    });
}
