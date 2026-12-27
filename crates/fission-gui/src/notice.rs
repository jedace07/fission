// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Short messages that appear over the window and go away by themselves.

use std::time::{Duration, Instant};

use eframe::egui::{self, Id, RichText, Sense, Stroke, Vec2, vec2};

use crate::icons::{self, Icon};
use crate::style::{margin, motion, radius, size, space, text};
use crate::theme::Colors;
use crate::widgets;

/// Long messages wrap instead of stretching across the window.
const MAX_WIDTH: f32 = 440.0;
/// Keeps a hovered notice up so it can be read or selected.
const HOVER_GRACE: Duration = Duration::from_millis(800);

struct Notice {
    message: String,
    is_error: bool,
    until: Instant,
}

#[derive(Default)]
pub struct Notices {
    current: Option<Notice>,
}

impl Notices {
    pub fn info(&mut self, message: impl Into<String>) {
        self.set(message.into(), false, motion::NOTICE);
    }

    pub fn error(&mut self, message: impl Into<String>) {
        self.set(message.into(), true, motion::ERROR_NOTICE);
    }

    fn set(&mut self, message: String, is_error: bool, duration: Duration) {
        self.current = Some(Notice {
            message,
            is_error,
            until: Instant::now() + duration,
        });
    }

    pub fn show(&mut self, ctx: &egui::Context, colors: Colors, bottom: f32) {
        let Some(notice) = &mut self.current else {
            return;
        };
        let now = Instant::now();
        let visible = now < notice.until;
        let opacity = widgets::fade_out(ctx, Id::unique("notice_fade"), visible);
        if opacity <= 0.0 {
            self.current = None;
            return;
        }

        let area = egui::Area::new(Id::unique("notice"))
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -bottom - space::LG))
            .order(egui::Order::Foreground)
            .interactable(visible)
            .show(ctx, |ui| {
                ui.multiply_opacity(opacity);
                show_frame(ui, notice, colors)
            });
        if area.inner {
            notice.until = now;
        } else if visible && area.response.contains_pointer() {
            notice.until = notice.until.max(now + HOVER_GRACE);
        }
        ctx.request_repaint_after(notice.until.saturating_duration_since(now));
    }
}

/// Returns whether the notice was dismissed.
fn show_frame(ui: &mut egui::Ui, notice: &Notice, colors: Colors) -> bool {
    let border = if notice.is_error {
        colors.error
    } else {
        colors.border
    };
    egui::Frame::new()
        .fill(colors.panel)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(radius::CARD)
        .inner_margin(margin::NOTICE)
        .shadow(ui.visuals().popup_shadow)
        .show(ui, |ui| {
            ui.set_max_width(MAX_WIDTH);
            ui.horizontal(|ui| {
                if notice.is_error {
                    let side = Vec2::splat(size::SMALL_ICON);
                    let (rect, _) = ui.allocate_exact_size(side, Sense::hover());
                    let center = rect.center();
                    icons::paint(ui.painter(), Icon::Alert, center, side.x, colors.error);
                }
                let message = RichText::new(&notice.message).size(text::LABEL);
                ui.add(egui::Label::new(message).wrap().selectable(true));
                icons::small_button(ui, Icon::Close, "Dismiss").clicked()
            })
            .inner
        })
        .inner
}
