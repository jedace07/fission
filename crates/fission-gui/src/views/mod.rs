// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The pages of the application, one per section.

pub mod animations;
pub mod chunks;
pub mod extensions;
pub mod frames;
pub mod globals;
pub mod images;
pub mod objects;
pub mod overview;
pub mod player;
pub mod references;
pub mod shaders;
pub mod sounds;

use eframe::egui::{self, RichText, Ui, WidgetInfo};

use crate::command::{Action, Command, ViewCommand};
use crate::cx::Cx;
use crate::icons::{self, Icon};
use crate::place::Section;
use crate::style::{margin, size, space, text};

/// State that views keep while the user visits others.
#[derive(Default)]
pub struct Views {
    frames: frames::Frames,
    objects: objects::Objects,
    globals: globals::Globals,
    images: images::Images,
    animations: animations::Animations,
    sounds: sounds::Sounds,
    references: references::References,
    chunks: chunks::Chunks,
}

impl Views {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        match cx.place.section {
            Section::Overview => overview::show(ui, cx),
            Section::Frames => self.frames.show(ui, cx),
            Section::Objects => self.objects.show(ui, cx),
            Section::Globals => self.globals.show(ui, cx),
            Section::Extensions => extensions::show(ui, cx),
            Section::Images => self.images.show(ui, cx),
            Section::Animations => self.animations.show(ui, cx),
            Section::Sounds => self.sounds.show(ui, cx),
            Section::Shaders => shaders::show(ui, cx),
            Section::References => self.references.show(ui, cx),
            Section::Chunks => self.chunks.show(ui, cx),
        }
    }
}

/// The list beside the main content of most views.
fn list_panel(ui: &mut Ui, cx: &mut Cx<'_>, add_contents: impl FnOnce(&mut Ui, &mut Cx<'_>)) {
    let narrow = ui.ctx().content_rect().width() < 1160.0;
    let default = if narrow { 216.0 } else { size::LIST };
    egui::Panel::left(("list", cx.place.section.label()))
        .default_size(default)
        .size_range(160.0..=520.0)
        .resizable(true)
        .frame(
            egui::Frame::new()
                .fill(cx.colors.panel)
                .inner_margin(margin::LIST),
        )
        .show(ui, |ui| add_contents(ui, cx));
}

/// The column of details to the right of a canvas.
fn inspector(ui: &mut Ui, cx: &mut Cx<'_>, add_contents: impl FnOnce(&mut Ui, &mut Cx<'_>)) {
    let narrow = ui.ctx().content_rect().width() < 1160.0;
    let default = if narrow { 240.0 } else { size::INSPECTOR };
    egui::Panel::right(("inspector", cx.place.section.label()))
        .default_size(default)
        .size_range(200.0..=520.0)
        .resizable(true)
        .frame(
            egui::Frame::new()
                .fill(cx.colors.panel)
                .inner_margin(margin::CONTENT),
        )
        .show(ui, |ui| add_contents(ui, cx));
}

/// The bar above the main content: a title on the left and controls on the right.
fn header(
    ui: &mut Ui,
    cx: &mut Cx<'_>,
    title: &str,
    left: impl FnOnce(&mut Ui, &mut Cx<'_>),
    right: impl FnOnce(&mut Ui, &mut Cx<'_>),
) {
    egui::Panel::top(("header", cx.place.section.label()))
        .exact_size(size::TOOLBAR)
        .frame(
            egui::Frame::new()
                .fill(cx.colors.panel)
                .inner_margin(margin::TOOLBAR),
        )
        .show(ui, |ui| {
            // The controls take their room first, so a long title is cut instead of them.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                right(ui, cx);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let title = RichText::new(title).size(text::TITLE);
                    ui.add(egui::Label::new(title).truncate());
                    left(ui, cx);
                });
            });
        });
}

/// Fills the rest of the view with padded content.
fn body<R>(
    ui: &mut Ui,
    cx: &mut Cx<'_>,
    add_contents: impl FnOnce(&mut Ui, &mut Cx<'_>) -> R,
) -> R {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(cx.colors.canvas)
                .inner_margin(margin::CONTENT),
        )
        .show(ui, |ui| add_contents(ui, cx))
        .inner
}

/// Fills the rest of the view edge to edge.
fn stage(ui: &mut Ui, cx: &mut Cx<'_>, add_contents: impl FnOnce(&mut Ui, &mut Cx<'_>)) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(cx.colors.canvas))
        .show(ui, |ui| add_contents(ui, cx));
}

/// A labeled header action button wired to its keyboard shortcut.
fn header_action(
    ui: &mut Ui,
    cx: &mut Cx<'_>,
    label: &str,
    action: &Action,
    command: ViewCommand,
) -> bool {
    let tip = action.tooltip(ui.ctx());
    let clicked = ui.button(label).on_hover_text(tip).clicked();
    cx.input.take(command) || clicked
}

/// A full-width button with an icon, for the actions of an inspector.
fn wide_button(ui: &mut Ui, icon: Icon, label: &str) -> egui::Response {
    let width = ui.available_width();
    let response = ui.add(egui::Button::new("").min_size(egui::vec2(width, size::CONTROL)));
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let color = ui.visuals().text_color();
    let left = response.rect.left_center() + egui::vec2(space::MD, 0.0);
    let center = left + egui::vec2(size::SMALL_ICON / 2.0, 0.0);
    icons::paint(ui.painter(), icon, center, size::SMALL_ICON, color);
    ui.painter().text(
        left + egui::vec2(size::SMALL_ICON + space::SM, 0.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(text::LABEL),
        color,
    );
    response
}

fn copy(cx: &mut Cx<'_>, text: impl Into<String>, what: &'static str) {
    cx.commands.push(Command::Copy {
        text: text.into(),
        what,
    });
}
