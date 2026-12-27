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
use crate::sprites::SpriteViewer;
use crate::style::{space, text};
use crate::widgets::{self, Row};

#[derive(Default)]
pub struct Animations {
    filter: String,
    viewer: SpriteViewer,
}

impl Animations {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let animated: Vec<(&ObjectInfo, &[Animation])> = cx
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

        if animated.is_empty() {
            super::body(ui, cx, |ui, cx| {
                let detail = "This project has no Active objects with animations.";
                widgets::empty_state(ui, Icon::Play, "No animations", detail, cx.colors);
            });
            return;
        }

        // Default to the first animated object so opening Animations shows a live preview immediately.
        if cx
            .place
            .animation_object
            .is_none_or(|h| !animated.iter().any(|(o, _)| o.handle == h))
        {
            cx.place.animation_object = Some(animated[0].0.handle);
        }

        super::list_panel(ui, cx, |ui, cx| self.list(ui, cx, &animated));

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

    fn list(&mut self, ui: &mut Ui, cx: &mut Cx<'_>, animated: &[(&ObjectInfo, &[Animation])]) {
        let colors = cx.colors;
        let title = format!("Animations ({})", widgets::count(animated.len()));
        widgets::caption(ui, &title, colors);
        let hint = "Filter animated objects";
        widgets::filter_field(ui, &mut self.filter, hint, cx.input, colors);

        let needle = self.filter.trim().to_lowercase();
        let shown: Vec<(&ObjectInfo, &[Animation])> = animated
            .iter()
            .copied()
            .filter(|(o, _)| widgets::matches(&o.name, &needle))
            .collect();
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
                let meta = format!("{} anims · {frames} fr", animations.len());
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
        let active_seq = self
            .viewer
            .selection(cx.project, object.handle, animations)
            .map(|(seq_idx, dir_idx, current_image)| {
                let sequence = &animations[seq_idx];
                let direction = &sequence.directions[dir_idx];

                widgets::section(ui, "Export", colors, |ui| {
                    ui.spacing_mut().item_spacing.y = space::XS;
                    if super::wide_button(ui, Icon::Save, "Export as GIF…").clicked() {
                        cx.commands.push(Command::Export(Export::AnimationGif {
                            object: object.handle,
                            sequence: seq_idx,
                            direction: dir_idx,
                        }));
                    }
                    if super::wide_button(ui, Icon::Image, "Export sprite sheet (PNG)…").clicked()
                    {
                        cx.commands.push(Command::Export(Export::AnimationSheet {
                            object: object.handle,
                            sequence: seq_idx,
                            direction: dir_idx,
                        }));
                    }
                    if super::wide_button(ui, Icon::Open, "Export frames (PNGs)…").clicked() {
                        cx.commands.push(Command::Export(Export::AnimationFrames {
                            object: object.handle,
                            sequence: seq_idx,
                            direction: dir_idx,
                        }));
                    }
                    if let Some(image) = current_image
                        && super::wide_button(ui, Icon::Save, "Export current frame (PNG)…")
                            .clicked()
                    {
                        cx.commands.push(Command::Export(Export::Image(image)));
                    }
                    ui.add_space(space::XS);
                    if super::wide_button(ui, Icon::Play, "Export all of object (GIFs)…").clicked()
                    {
                        cx.commands.push(Command::Export(Export::ObjectAnimations {
                            object: object.handle,
                        }));
                    }
                });

                widgets::section(ui, "Sequence", colors, |ui| {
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

                seq_idx
            });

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
    }
}
