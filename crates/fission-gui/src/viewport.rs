// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! A surface that pans and zooms, shared by the frame canvas and the image viewers.

use eframe::egui::{self, Align2, Color32, CursorIcon, Pos2, Rect, Response, Ui, Vec2};

use crate::command::{self, ViewCommand, ViewInput};
use crate::icons::{self, Icon};
use crate::style::{margin, radius, space, text};
use crate::theme::Colors;

const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.02..=32.0;
const ZOOM_STEP: f32 = 1.25;

/// Maps content coordinates to the screen.
#[derive(Debug, Clone, Copy)]
pub struct Viewport {
    /// Content point shown in the middle of the surface.
    center: Pos2,
    pub zoom: f32,
    /// Follows the surface size until the user pans or zooms.
    fitted: bool,
    /// Largest zoom that fitting may choose.
    max_fit: f32,
    surface: Rect,
}

impl Viewport {
    pub const fn new(max_fit: f32) -> Self {
        Self {
            center: Pos2::ZERO,
            zoom: 1.0,
            fitted: true,
            max_fit,
            surface: Rect::NOTHING,
        }
    }

    pub const fn fit(&mut self) {
        self.fitted = true;
    }

    pub fn actual_size(&mut self) {
        self.zoom_to(1.0, self.surface.center());
    }

    pub fn zoom_in(&mut self) {
        self.zoom_to(self.zoom * ZOOM_STEP, self.surface.center());
    }

    pub fn zoom_out(&mut self) {
        self.zoom_to(self.zoom / ZOOM_STEP, self.surface.center());
    }

    /// Pans to `rect` unless it is already in view.
    pub fn reveal(&mut self, rect: Rect) {
        if !self.visible().contains(rect.center()) {
            self.fitted = false;
            self.center = rect.center();
        }
    }

    /// Part of the content that is on screen.
    pub fn visible(&self) -> Rect {
        Rect::from_center_size(self.center, self.surface.size() / self.zoom)
    }

    pub fn point_to_screen(&self, point: Pos2) -> Pos2 {
        self.surface.center() + (point - self.center) * self.zoom
    }

    pub fn to_screen(self, rect: Rect) -> Rect {
        Rect::from_min_size(self.point_to_screen(rect.min), rect.size() * self.zoom)
    }

    pub fn to_content(self, point: Pos2) -> Pos2 {
        self.center + (point - self.surface.center()) / self.zoom
    }

    /// Applies dragging, scrolling, and zoom shortcuts to the surface behind `response`.
    pub fn update(&mut self, response: &Response, content: Rect, input: &mut ViewInput) {
        let ui_ctx = &response.ctx;
        self.surface = response.rect;

        if input.take(ViewCommand::Fit) || response.double_clicked() {
            self.fit();
        }
        if input.take(ViewCommand::ActualSize) {
            self.actual_size();
        }
        if input.take(ViewCommand::ZoomIn) {
            self.zoom_in();
        }
        if input.take(ViewCommand::ZoomOut) {
            self.zoom_out();
        }

        if response.dragged() {
            self.fitted = false;
            self.center -= response.drag_delta() / self.zoom;
            ui_ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
        if let Some(pointer) = response.hover_pos() {
            let (scroll, pinch) = ui_ctx.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
            let factor = pinch * (scroll / 240.0).exp();
            if (factor - 1.0).abs() > f32::EPSILON {
                self.zoom_to(self.zoom * factor, pointer);
            }
        }

        if self.fitted {
            let room = (self.surface.size() - Vec2::splat(space::XL * 2.0)).max(Vec2::splat(1.0));
            let scale = room / content.size().max(Vec2::splat(1.0));
            self.zoom = scale.min_elem().min(self.max_fit);
            self.center = content.center();
        }
    }

    fn zoom_to(&mut self, zoom: f32, around: Pos2) {
        let zoom = zoom.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        let anchor = self.to_content(around);
        self.zoom = zoom;
        self.center = anchor - (around - self.surface.center()) / zoom;
        self.fitted = false;
    }
}

/// Zoom buttons floating in the bottom right corner of `surface`, after the caller's own buttons.
pub fn controls(
    ui: &mut Ui,
    surface: Rect,
    view: &mut Viewport,
    colors: Colors,
    extra: impl FnOnce(&mut Ui),
) {
    let corner = surface.shrink(space::MD);
    let mut overlay = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("viewport_controls")
            .max_rect(corner)
            .layout(egui::Layout::right_to_left(egui::Align::Max)),
    );
    egui::Frame::new()
        .fill(colors.panel.gamma_multiply(0.94))
        .stroke(egui::Stroke::new(1.0, colors.border))
        .corner_radius(radius::CARD)
        .inner_margin(margin::OVERLAY)
        .show(&mut overlay, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.style_mut().visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                ui.style_mut().visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
                extra(ui);
                if icons::button(ui, Icon::Minus, &command::ZOOM_OUT.tooltip(ui.ctx()), false)
                    .clicked()
                {
                    view.zoom_out();
                }

                // A fixed width keeps the buttons still while the percentage changes.
                let label = format!("{:.0}%", view.zoom * 100.0);
                let button = egui::Button::new(egui::RichText::new(label).size(text::SMALL))
                    .min_size(egui::vec2(54.0, crate::style::size::CONTROL));
                let tooltip = command::ACTUAL_SIZE.tooltip(ui.ctx());
                if ui.add(button).on_hover_text(tooltip).clicked() {
                    view.actual_size();
                }

                if icons::button(ui, Icon::Plus, &command::ZOOM_IN.tooltip(ui.ctx()), false)
                    .clicked()
                {
                    view.zoom_in();
                }
                if icons::button(ui, Icon::Fit, &command::FIT.tooltip(ui.ctx()), false).clicked() {
                    view.fit();
                }
            });
        });
}

/// Paints the checkerboard that stands for transparency.
pub fn paint_checkerboard(painter: &egui::Painter, rect: Rect, dark: bool) {
    const TILE: f32 = 12.0;
    let (base, alternate) = if dark {
        (Color32::from_gray(30), Color32::from_gray(38))
    } else {
        (Color32::from_gray(228), Color32::from_gray(241))
    };
    let clip = rect.intersect(painter.clip_rect());
    painter.rect_filled(clip, 0.0, base);
    if !clip.is_positive() {
        return;
    }

    // Tiles are anchored to the content, so they don't swim while it is panned.
    let mut mesh = egui::Mesh::default();
    let first = ((clip.min - rect.min) / TILE).floor();
    let last = ((clip.max - rect.min) / TILE).ceil();
    for row in first.y as i32..last.y as i32 {
        for column in first.x as i32..last.x as i32 {
            if (row + column) % 2 != 0 {
                let min = rect.min + egui::vec2(column as f32, row as f32) * TILE;
                let tile = Rect::from_min_size(min, Vec2::splat(TILE)).intersect(clip);
                mesh.add_colored_rect(tile, alternate);
            }
        }
    }
    painter.add(mesh);
}

/// Muted text in the middle of a surface, for content that is missing or still loading.
pub fn message(ui: &Ui, rect: Rect, label: &str, colors: Colors) {
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(text::LABEL),
        colors.muted,
    );
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};

    use super::Viewport;

    fn viewport() -> Viewport {
        Viewport {
            surface: Rect::from_min_size(pos2(100.0, 50.0), vec2(400.0, 200.0)),
            ..Viewport::new(1.0)
        }
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut view = viewport();
        let pointer = pos2(180.0, 90.0);
        let before = view.to_content(pointer);
        view.zoom_to(5.0, pointer);
        assert!((view.to_content(pointer) - before).length() < 0.001);
    }

    #[test]
    fn revealing_only_moves_when_needed() {
        let mut view = viewport();
        view.reveal(Rect::from_center_size(Pos2::ZERO, Vec2::splat(10.0)));
        assert_eq!(view.center, Pos2::ZERO);
        view.reveal(Rect::from_center_size(pos2(900.0, 0.0), Vec2::splat(10.0)));
        assert_eq!(view.center, pos2(900.0, 0.0));
    }
}
