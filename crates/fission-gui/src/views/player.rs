// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The playback bar, shown in every section while a sound is loaded.

use std::time::Duration;

use eframe::egui::{self, Rect, RichText, Sense, Ui, WidgetInfo, pos2, vec2};

use crate::audio::Player;
use crate::command::{self, Command};
use crate::icons::{self, Icon};
use crate::style::{margin, size, space, text};
use crate::theme::Colors;
use crate::widgets;

const WAVEFORM: f32 = 34.0;
const NAME: f32 = 180.0;

pub fn show(ui: &mut Ui, player: &mut Player, colors: Colors, commands: &mut Vec<Command>) {
    let Some(name) = player.name().map(str::to_owned) else {
        return;
    };
    egui::Panel::bottom("player")
        .frame(
            egui::Frame::new()
                .fill(colors.panel)
                .inner_margin(margin::TOOLBAR),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let icon = if player.is_playing() {
                    Icon::Pause
                } else {
                    Icon::Play
                };
                let ready = player.clip().is_some();
                ui.add_enabled_ui(ready, |ui| {
                    command::PLAYBACK.button(ui, icon, commands);
                });
                ui.allocate_ui(vec2(NAME, size::CONTROL), |ui| {
                    ui.set_min_width(NAME);
                    let label = RichText::new(&name).size(text::LABEL);
                    ui.add(egui::Label::new(label).truncate())
                        .on_hover_text(&name);
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::small_button(ui, Icon::Close, "Close").clicked() {
                        player.close();
                        return;
                    }
                    let looping = player.is_looping();
                    if icons::button(ui, Icon::Loop, "Repeat", looping).clicked() {
                        player.set_looping(!looping);
                    }
                    volume(ui, player);
                    ui.add_space(space::SM);
                    time(ui, player, colors);
                    waveform(ui, player, colors);
                });
            });
        });
}

fn volume(ui: &mut Ui, player: &mut Player) {
    const HANDLE: f32 = 18.0;
    let prev_id = egui::Id::unique("player_prev_volume");
    let mut volume = player.volume();
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = 84.0;
        ui.spacing_mut().interact_size.y = HANDLE;
        let response = ui.add(egui::Slider::new(&mut volume, 0.0..=1.0).show_value(false));
        let label = format!("Volume {:.0}%", volume * 100.0);
        if response.changed() {
            if volume > 0.0 {
                ui.data_mut(|d| d.insert_temp(prev_id, volume));
            }
            player.set_volume(volume);
        }
        response.on_hover_text(label);
    });
    let muted = volume <= 0.0;
    let (icon, tip) = if muted {
        (Icon::Muted, "Unmute")
    } else {
        (Icon::Volume, "Mute")
    };
    if icons::small_button(ui, icon, tip).clicked() {
        if muted {
            let restored = ui.data(|d| d.get_temp::<f32>(prev_id)).unwrap_or(0.7);
            player.set_volume(restored.max(0.05));
        } else {
            ui.data_mut(|d| d.insert_temp(prev_id, volume));
            player.set_volume(0.0);
        }
    }
}

fn time(ui: &mut Ui, player: &Player, colors: Colors) {
    let Some(clip) = player.clip() else {
        widgets::hint(ui, "Loading…", colors);
        return;
    };
    let elapsed = clock(player.elapsed().min(clip.duration()));
    let label = format!("{elapsed} / {}", clock(clip.duration()));
    // Monospaced digits keep the waveform from resizing every second.
    ui.label(
        RichText::new(label)
            .monospace()
            .size(text::SMALL)
            .color(colors.muted),
    );
}

/// The sound's loudness over time. Clicking or dragging seeks.
fn waveform(ui: &mut Ui, player: &mut Player, colors: Colors) {
    let size = vec2(ui.available_width(), WAVEFORM);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Slider, true, "Playback position"));
    let Some(clip) = player.clip() else {
        return;
    };
    let duration = clip.duration().as_secs_f32().max(0.001);
    let progress = player.elapsed().as_secs_f32() / duration;
    paint_peaks(ui, rect, &clip.peaks, progress, colors);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            4.0,
            egui::Stroke::new(1.0, colors.accent),
            egui::StrokeKind::Inside,
        );
        let step = (5.0 / duration).min(0.25);
        if ui.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
            player.seek((progress + step).clamp(0.0, 1.0));
            ui.ctx().request_repaint();
        } else if ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
            player.seek((progress - step).clamp(0.0, 1.0));
            ui.ctx().request_repaint();
        }
    }

    if let Some(pointer) = response.hover_pos() {
        let x = pointer.x.clamp(rect.left(), rect.right());
        let frac = ((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let stroke = egui::Stroke::new(1.0, colors.muted);
        ui.painter().vline(x, rect.y_range(), stroke);
        let at = clock(Duration::from_secs_f32(duration * frac));
        response.clone().on_hover_text(format!("Seek to {at}"));
    }
    if (response.clicked() || response.dragged())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        player.seek((pointer.x - rect.left()) / rect.width().max(1.0));
        ui.ctx().request_repaint();
    }
}

fn paint_peaks(ui: &Ui, rect: Rect, peaks: &[f32], progress: f32, colors: Colors) {
    const BAR: f32 = 2.0;
    const STRIDE: f32 = 3.0;
    let bars = (rect.width() / STRIDE) as usize;
    if peaks.is_empty() || bars == 0 {
        return;
    }
    let played = rect.left() + rect.width() * progress;
    let mut mesh = egui::Mesh::default();
    for bar in 0..bars {
        // Each bar shows the loudest of the peaks it covers.
        let first = bar * peaks.len() / bars;
        let last = ((bar + 1) * peaks.len() / bars).clamp(first + 1, peaks.len());
        let peak = peaks[first..last].iter().copied().fold(0.0, f32::max);
        let height = (peak * rect.height()).max(BAR);
        let x = rect.left() + bar as f32 * STRIDE;
        let color = if x < played {
            colors.accent
        } else {
            colors.muted.gamma_multiply(0.45)
        };
        let center = pos2(x + BAR / 2.0, rect.center().y);
        mesh.add_colored_rect(Rect::from_center_size(center, vec2(BAR, height)), color);
    }
    ui.painter().add(mesh);
}

fn clock(time: Duration) -> String {
    let tenths = time.as_millis() / 100;
    let (minutes, seconds) = (tenths / 600, tenths / 10 % 60);
    format!("{minutes}:{seconds:02}.{}", tenths % 10)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    #[test]
    fn formats_times() {
        assert_eq!(super::clock(Duration::from_millis(61_250)), "1:01.2");
        assert_eq!(super::clock(Duration::ZERO), "0:00.0");
    }
}
