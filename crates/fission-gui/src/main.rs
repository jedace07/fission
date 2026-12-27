// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Desktop inspector for games made with Clickteam Fusion.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod audio;
mod canvas;
mod command;
mod cx;
mod icons;
mod images;
mod jobs;
mod look;
mod mfa;
mod notice;
mod place;
mod sheet;
mod sprites;
mod style;
mod theme;
mod viewport;
mod views;
mod widgets;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use eframe::egui;

fn main() -> eframe::Result {
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Fission")
            .with_app_id("fission")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([960.0, 600.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "fission",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, path)))),
    )
}
