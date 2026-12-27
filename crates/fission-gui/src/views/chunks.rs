// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The raw chunks of the file as a hex dump.

use std::fmt::Write;

use eframe::egui::{self, Align2, FontId, Sense, Ui, pos2, vec2};

use crate::command::{self, Command, Export, ViewCommand};
use crate::cx::Cx;
use crate::icons::Icon;
use crate::style::text;
use crate::widgets::{self, Row};

const BYTES_PER_LINE: usize = 16;
const LINE: f32 = 17.0;

#[derive(Default)]
pub struct Chunks {
    /// Decoded contents of the chunk they belong to.
    loaded: Option<(usize, Result<Vec<u8>, String>)>,
}

impl Chunks {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let project = cx.project;
        let chunks = project.package().chunks();
        if cx.place.chunk.is_none() && !chunks.is_empty() {
            cx.place.chunk = Some(0);
        }
        super::list_panel(ui, cx, |ui, cx| {
            widgets::caption(ui, &format!("Chunks ({})", chunks.len()), cx.colors);
            let outcome = widgets::list(
                ui,
                "chunks",
                chunks.len(),
                cx.place.chunk,
                cx.input,
                cx.colors,
                |i| {
                    let chunk = &chunks[i];
                    Row::new(chunk.name, widgets::file_size(chunk.raw_size))
                },
            );
            if outcome.selected.is_some() {
                cx.place.chunk = outcome.selected;
            }
        });

        let Some((index, chunk)) = cx.place.chunk.and_then(|i| Some((i, chunks.get(i)?))) else {
            super::body(ui, cx, |ui, cx| {
                let detail = "Pick one to see its decoded bytes.";
                widgets::empty_state(ui, Icon::Binary, "No chunk selected", detail, cx.colors);
            });
            return;
        };
        super::header(
            ui,
            cx,
            chunk.name,
            |ui, cx| {
                widgets::badge(ui, &format!("{:#06x}", chunk.id), cx.colors);
                let offset = format!("at {:#x}", chunk.header_offset);
                widgets::badge(ui, &offset, cx.colors);
            },
            |ui, cx| {
                if super::header_action(ui, cx, "Export", &command::EXPORT, ViewCommand::Export) {
                    cx.commands.push(Command::Export(Export::Chunk(index)));
                }
            },
        );

        if self.loaded.as_ref().is_none_or(|(i, _)| *i != index) {
            let data = project
                .package()
                .read_chunk(chunk)
                .map(std::borrow::Cow::into_owned)
                .map_err(|e| e.to_string());
            self.loaded = Some((index, data));
        }
        super::body(ui, cx, |ui, cx| match &self.loaded {
            Some((_, Ok(data))) if data.is_empty() => {
                let detail = "It only marks a position in the file.";
                widgets::empty_state(ui, Icon::Binary, "Empty chunk", detail, cx.colors);
            }
            Some((_, Ok(data))) => hex_dump(ui, cx, index, data),
            Some((_, Err(error))) => {
                widgets::empty_state(ui, Icon::Alert, "Can't decode chunk", error, cx.colors);
            }
            None => {}
        });
    }
}

fn hex_dump(ui: &mut Ui, cx: &Cx<'_>, chunk: usize, data: &[u8]) {
    let font = FontId::monospace(text::MONO);
    let lines = data.len().div_ceil(BYTES_PER_LINE);
    egui::ScrollArea::both()
        .id_salt(("hex", chunk))
        .auto_shrink(false)
        .show_viewport(ui, |ui, visible| {
            let glyph = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
            let size = vec2(glyph * 78.0, LINE * lines as f32);
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            let first = (visible.top() / LINE).floor().max(0.0) as usize;
            let last = ((visible.bottom() / LINE).ceil() as usize).min(lines);
            for line in first..last {
                let start = line * BYTES_PER_LINE;
                let bytes = &data[start..data.len().min(start + BYTES_PER_LINE)];
                let y = area.top() + LINE * line as f32;
                let paint = |column: f32, text: String, color| {
                    ui.painter().text(
                        pos2(area.left() + glyph * column, y),
                        Align2::LEFT_TOP,
                        text,
                        font.clone(),
                        color,
                    );
                };
                paint(0.0, format!("{start:08x}"), cx.colors.muted);
                paint(10.0, hex(bytes), cx.colors.text);
                paint(60.0, printable(bytes), cx.colors.literal);
            }
        });
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(BYTES_PER_LINE * 3 + 1);
    for (i, byte) in bytes.iter().enumerate() {
        if i == BYTES_PER_LINE / 2 {
            out.push(' ');
        }
        let _ = write!(out, "{byte:02x} ");
    }
    out
}

fn printable(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| match b {
            b' '..=b'~' => char::from(*b),
            _ => '.',
        })
        .collect()
}
