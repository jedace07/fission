// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Dedicated browser and exporter for Active object sprite animations.

use eframe::egui::{self, RichText, Ui};
use fission_core::ast::{Animation, ObjectInfo, ObjectVisual};
use fission_core::format::animation_name;

use crate::command::{Command, Export};
use crate::cx::Cx;
use crate::icons::Icon;
use crate::sprites::{self, SpriteViewer};
use crate::style::text;
use crate::widgets::{self, Row};

#[derive(Default)]
pub struct Animations {
    filter: String,
    show_single_frame: bool,
    viewer: SpriteViewer,
}

impl Animations {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let all_active: Vec<(&ObjectInfo, &[Animation])> = cx
            .project
            .objects()
            .iter()
            .filter_map(|o| match &o.visual {
                Some(ObjectVisual::Active { animations }) if !animations.is_empty() => {
                    Some((o, animations.as_slice()))
                }
                _ => None,
            })
            .collect();

        if all_active.is_empty() {
            super::body(ui, cx, |ui, cx| {
                let detail = "This project has no Active objects with animations.";
                widgets::empty_state(ui, Icon::Play, "No animations", detail, cx.colors);
            });
            return;
        }

        let has_multiframe = all_active
            .iter()
            .any(|(_, anims)| sprites::has_multiframe_animation(anims));
        // If another view jumped here for a 1-frame Active object, reveal 1-frame entries too.
        if let Some(handle) = cx.place.animation_object
            && all_active
                .iter()
                .any(|(o, anims)| o.handle == handle && !sprites::has_multiframe_animation(anims))
        {
            self.show_single_frame = true;
        }
        let include_single = self.show_single_frame || !has_multiframe;
        let animated: Vec<(&ObjectInfo, &[Animation])> = all_active
            .iter()
            .copied()
            .filter(|(_, anims)| include_single || sprites::has_multiframe_animation(anims))
            .collect();

        // Default to the first animated object so opening Animations shows a live preview immediately.
        if cx
            .place
            .animation_object
            .is_none_or(|h| !animated.iter().any(|(o, _)| o.handle == h))
        {
            cx.place.animation_object = animated.first().map(|(o, _)| o.handle);
        }

        super::list_panel(ui, cx, |ui, cx| {
            self.list(ui, cx, &animated, has_multiframe);
        });

        let Some(&(object, animations)) = cx
            .place
            .animation_object
            .and_then(|h| animated.iter().find(|(o, _)| o.handle == h))
        else {
            return;
        };

        super::header(
            ui,
            cx,
            &object.name,
            |ui, cx| {
                let badge = widgets::counted(animations.len(), "animation");
                widgets::badge(ui, &badge, cx.colors);
            },
            |ui, cx| {
                self.viewer.export_menu(ui, cx, object.handle, animations);
                if ui.button("Open object").clicked() {
                    cx.go(cx.place.with_object(object.handle));
                }
            },
        );
        super::inspector(ui, cx, |ui, cx| {
            egui::ScrollArea::vertical()
                .id_salt("animation_details")
                .auto_shrink(false)
                .show(ui, |ui| self.details(ui, cx, object, animations));
        });
        super::stage(ui, cx, |ui, cx| {
            self.viewer.show(ui, cx, object.handle, animations);
        });
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx<'_>,
        animated: &[(&ObjectInfo, &[Animation])],
        has_multiframe: bool,
    ) {
        let colors = cx.colors;
        ui.horizontal(|ui| {
            let title = format!("Animations ({})", widgets::count(animated.len()));
            widgets::caption(ui, &title, colors);
            if has_multiframe {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!cx.exporting, egui::Button::new("Export all…").small())
                        .on_hover_text("Export every multi-frame animation as a GIF to a folder")
                        .clicked()
                    {
                        cx.commands.push(Command::Export(Export::AllAnimations));
                    }
                });
            }
        });
        let hint = "Filter animated objects";
        widgets::filter_field(ui, &mut self.filter, hint, cx.input, colors);
        if has_multiframe {
            ui.checkbox(&mut self.show_single_frame, "Include 1-frame objects");
        }

        let needle = self.filter.trim().to_lowercase();
        let shown: Vec<(&ObjectInfo, &[Animation])> = animated
            .iter()
            .copied()
            .filter(|(o, _)| widgets::matches(&o.name, &needle))
            .collect();
        if shown.is_empty() {
            widgets::no_matches(ui, &mut self.filter, "animated objects", colors);
            return;
        }
        let selected = cx
            .place
            .animation_object
            .and_then(|h| shown.iter().position(|(o, _)| o.handle == h));
        let outcome = widgets::list(
            ui,
            "animations",
            shown.len(),
            selected,
            cx.input,
            colors,
            |i| {
                let (object, animations) = shown[i];
                let frames: usize = animations
                    .iter()
                    .flat_map(|a| &a.directions)
                    .map(|d| d.frames.len())
                    .sum();
                let anims = widgets::counted(animations.len(), "anim");
                let meta = format!("{anims} · {frames} fr");
                Row::new(&object.name, meta).icon(Icon::Play)
            },
        );
        if let Some(row) = outcome.selected {
            cx.place.animation_object = Some(shown[row].0.handle);
        }
    }

    fn details(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx<'_>,
        object: &ObjectInfo,
        animations: &[Animation],
    ) {
        let colors = cx.colors;
        let selection = self.viewer.selection(cx.project, object.handle, animations);
        let active_seq = selection.map(|(seq_idx, _, _)| seq_idx);

        widgets::section(ui, "Sequences", colors, |ui| {
            for (i, seq) in animations.iter().enumerate() {
                let dirs = seq.directions.len();
                let frames: usize = seq.directions.iter().map(|d| d.frames.len()).sum();
                let line = format!(
                    "{}  ·  {} dir{}, {} fr",
                    animation_name(seq.index),
                    dirs,
                    if dirs == 1 { "" } else { "s" },
                    frames
                );
                let selected = active_seq == Some(i);
                let label = RichText::new(line).size(text::SMALL).color(if selected {
                    colors.text
                } else {
                    colors.muted
                });
                if ui.selectable_label(selected, label).clicked() {
                    self.viewer.select_sequence(object.handle, i);
                }
            }
        });

        if let Some((seq_idx, dir_idx, _)) = selection {
            let sequence = &animations[seq_idx];
            let direction = &sequence.directions[dir_idx];

            widgets::section(ui, "Sequence details", colors, |ui| {
                widgets::property_grid(ui, "animation_props", |ui| {
                    widgets::property(ui, "Animation", animation_name(sequence.index), colors);
                    widgets::property(ui, "Direction", direction.direction.to_string(), colors);
                    widgets::property(ui, "Frames", direction.frames.len().to_string(), colors);
                    widgets::property(
                        ui,
                        "Speed",
                        if direction.min_speed == direction.max_speed {
                            direction.max_speed.to_string()
                        } else {
                            format!("{}–{}", direction.min_speed, direction.max_speed)
                        },
                        colors,
                    );
                    let repeat = match direction.repeat {
                        0 => format!("Loops (back to {})", direction.back_to + 1),
                        1 => "Once".to_owned(),
                        n => format!("{n} times"),
                    };
                    widgets::property(ui, "Repeat", repeat, colors);
                });
            });
        }
    }
}
