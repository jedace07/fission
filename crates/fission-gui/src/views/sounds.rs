// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The sound bank. Playback controls live in the bar at the bottom of the window.

use eframe::egui::{self, Ui};
use fission_core::assets::SoundEntry;

use crate::command::{self, Command, Export, ViewCommand};
use crate::cx::Cx;
use crate::icons::Icon;
use crate::place::QueryKind;
use crate::widgets::{self, Row};

#[derive(Default)]
pub struct Sounds {
    filter: String,
}

impl Sounds {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let project = cx.project;
        super::body(ui, cx, |ui, cx| {
            if project.sound_entries().is_empty() {
                let detail = "This project has no sound bank.";
                widgets::empty_state(ui, Icon::Sound, "No sounds", detail, cx.colors);
                return;
            }
            ui.set_max_width(980.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button("Export all…")
                        .on_hover_text("Export every sound effect to a folder")
                        .clicked()
                    {
                        cx.commands.push(Command::Export(Export::AllSounds));
                    }
                    ui.add_enabled_ui(cx.place.sound.is_some(), |ui| {
                        actions(ui, cx, project.sound_entries());
                    });
                    let hint = "Filter by name";
                    widgets::filter_field(ui, &mut self.filter, hint, cx.input, cx.colors);
                });
            });

            let needle = self.filter.trim().to_lowercase();
            let shown: Vec<&SoundEntry> = project
                .sound_entries()
                .iter()
                .filter(|e| widgets::matches(&e.name, &needle))
                .collect();
            if shown.is_empty() {
                let detail = "No sound has this in its name.";
                widgets::empty_state(ui, Icon::Search, "No matches", detail, cx.colors);
                return;
            }
            self::list(ui, cx, &shown);
        });
    }
}

fn list(ui: &mut Ui, cx: &mut Cx<'_>, shown: &[&SoundEntry]) {
    if cx.input.take(ViewCommand::TogglePlay) {
        match cx.place.sound {
            // Space on another sound starts that one instead of resuming the loaded one.
            Some(index) if cx.player.index() != Some(index) => {
                cx.commands.push(Command::PlaySound(index));
            }
            _ => cx.commands.push(Command::TogglePlayback),
        }
    }
    let selected = cx
        .place
        .sound
        .and_then(|i| shown.iter().position(|e| e.index == i));
    let loaded = cx.player.index();
    let playing = cx.player.is_playing();
    let outcome = widgets::list(
        ui,
        "sounds",
        shown.len(),
        selected,
        cx.input,
        cx.colors,
        |i| {
            let entry = shown[i];
            let icon = match (loaded == Some(entry.index), playing) {
                (true, true) => Icon::Volume,
                (true, false) => Icon::Pause,
                _ => Icon::Play,
            };
            let size = widgets::file_size(entry.raw_size);
            Row::new(&entry.name, size).icon(icon)
        },
    );
    if let Some(row) = outcome.selected {
        cx.place.sound = Some(shown[row].index);
    }
    if let Some(row) = outcome.double_clicked {
        cx.commands.push(Command::PlaySound(shown[row].index));
    }
}

/// Buttons for the selected sound, from right to left.
fn actions(ui: &mut Ui, cx: &mut Cx<'_>, entries: &[SoundEntry]) {
    let tip = command::EXPORT.tooltip(ui.ctx());
    let export =
        ui.button("Export").on_hover_text(tip).clicked() || cx.input.take(ViewCommand::Export);
    let references = ui.button("References").clicked();
    let play = ui.button("Play").clicked();
    let Some(entry) = cx.place.sound.and_then(|i| entries.get(i)) else {
        return;
    };
    if export {
        cx.commands
            .push(Command::Export(Export::Sound(entry.index)));
    }
    if references {
        let query = entry.handle.to_string();
        cx.go(cx.place.with_query(QueryKind::Sound, query));
    }
    if play {
        cx.commands.push(Command::PlaySound(entry.index));
    }
}
