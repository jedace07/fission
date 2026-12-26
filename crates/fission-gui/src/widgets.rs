//! Reusable UI building blocks shared across inspector panels.

use eframe::egui::{self, Color32, Rect, RichText, Stroke, Ui, Vec2};

use crate::style::{margin, radius, space, text};
use crate::theme::{self, Colors};

/// Small uppercase caption above cards and inspector sections.
pub fn caption(ui: &mut Ui, label: &str, colors: Colors) {
    ui.label(
        RichText::new(label.to_uppercase())
            .size(text::CAPTION)
            .color(colors.muted),
    );
}

/// Recessed card container for grouping related metadata or controls.
pub fn section<R>(
    ui: &mut Ui,
    title: &str,
    colors: Colors,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    caption(ui, title, colors);
    ui.add_space(space::XS);
    let inner = egui::Frame::new()
        .fill(theme::mix(colors.panel, colors.canvas, 0.55))
        .stroke(Stroke::new(1.0, colors.border.gamma_multiply(0.5)))
        .corner_radius(radius::CARD)
        .inner_margin(margin::SECTION)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui)
        })
        .inner;
    ui.add_space(space::MD);
    inner
}

/// Compact pill badge (e.g., build version, count, `2.5+`).
pub fn badge(ui: &mut Ui, label: &str, fill: Color32, text_color: Color32) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(text::CAPTION).color(text_color));
        });
}

/// Sidebar navigation row with optional count badge.
pub fn nav_item(
    ui: &mut Ui,
    label: &str,
    count: Option<usize>,
    active: bool,
    colors: Colors,
) -> bool {
    let desired = Vec2::new(ui.available_width(), 32.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());

    let fill = if active {
        theme::mix(colors.panel, colors.accent, 0.22)
    } else if resp.hovered() {
        theme::mix(colors.panel, colors.text, 0.08)
    } else {
        Color32::TRANSPARENT
    };

    ui.painter().rect_filled(rect, radius::CONTROL, fill);
    if active {
        let bar = Rect::from_min_size(
            egui::pos2(rect.left() + 2.0, rect.top() + 7.0),
            egui::vec2(3.0, rect.height() - 14.0),
        );
        ui.painter().rect_filled(bar, 2.0, colors.accent);
    }

    let text_color = if active { colors.text } else { colors.muted };
    ui.painter().text(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(text::LABEL),
        text_color,
    );

    if let Some(n) = count {
        ui.painter().text(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            n.to_string(),
            egui::FontId::monospace(text::CAPTION),
            colors.muted,
        );
    }

    resp.clicked()
}

/// Paints a subtle transparency checkerboard inside `rect` (for sprite previews).
pub fn paint_checkerboard(ui: &Ui, rect: Rect, dark: bool) {
    let (a, b) = if dark {
        (Color32::from_gray(30), Color32::from_gray(40))
    } else {
        (Color32::from_gray(224), Color32::from_gray(240))
    };
    let tile = 12.0;
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, radius::CONTROL, a);
    let cols = ((rect.width() / tile).ceil() as usize).min(200);
    let rows = ((rect.height() / tile).ceil() as usize).min(200);
    for r in 0..rows {
        for c in 0..cols {
            if (r + c) % 2 == 1 {
                let cell = Rect::from_min_size(
                    egui::pos2(rect.left() + c as f32 * tile, rect.top() + r as f32 * tile),
                    Vec2::splat(tile),
                );
                painter.rect_filled(cell, 0.0, b);
            }
        }
    }
}
