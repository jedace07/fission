// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Plays the animations of an Active object.

use eframe::egui::{
    self, Color32, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, vec2,
};
use fission_core::ast::{Animation, AnimationDirection};
use fission_core::format::animation_name;

use crate::command::{self, Command, Export, ViewCommand};
use crate::cx::Cx;
use crate::icons::{self, Icon};
use crate::style::{margin, radius, size, space, text};
use crate::theme::{self, Colors};
use crate::viewport::{self, Viewport};
use crate::widgets;

const DIRECTIONS: u8 = 32;
const DIAL: f32 = 76.0;
const THUMBNAIL: f32 = 48.0;

/// Which image of an animation is showing, advanced one game tick at a time.
#[derive(Debug, Clone, PartialEq)]
struct Playhead {
    frame: usize,
    /// Progress to the next image. An image lasts until 100 have been counted.
    counter: f32,
    /// Times the sequence has finished.
    finished: u16,
    playing: bool,
}

impl Playhead {
    const fn new(playing: bool) -> Self {
        Self {
            frame: 0,
            counter: 0.0,
            finished: 0,
            playing,
        }
    }

    fn advance(&mut self, ticks: f32, animation: &AnimationDirection) {
        /// Limits catching up after the window was hidden.
        const MAX_STEPS: usize = 1000;
        if !self.playing || animation.frames.is_empty() {
            return;
        }
        self.counter += ticks * f32::from(animation.max_speed);
        for _ in 0..MAX_STEPS {
            if self.counter < 100.0 || !self.playing {
                return;
            }
            self.counter -= 100.0;
            if self.frame + 1 < animation.frames.len() {
                self.frame += 1;
                continue;
            }
            self.finished = self.finished.saturating_add(1);
            // A repeat count of zero loops forever.
            if animation.repeat != 0 && self.finished >= animation.repeat {
                self.playing = false;
            } else {
                self.frame = usize::from(animation.back_to).min(animation.frames.len() - 1);
            }
        }
        self.counter = 0.0;
    }

    fn toggle(&mut self, animation: &AnimationDirection) {
        self.playing = !self.playing;
        let ended = self.frame + 1 >= animation.frames.len();
        if self.playing && ended && animation.repeat != 0 {
            *self = Self::new(true);
        }
    }

    const fn step(&mut self, forward: bool, count: usize) {
        self.playing = false;
        self.counter = 0.0;
        if count > 0 {
            let offset = if forward { 1 } else { count - 1 };
            self.frame = (self.frame + offset) % count;
        }
    }
}

pub struct SpriteViewer {
    view: Viewport,
    object: Option<u16>,
    /// Position in the object's animation list.
    sequence: usize,
    /// Position in the sequence's direction list.
    direction: usize,
    playhead: Playhead,
    show_origin: bool,
}

impl Default for SpriteViewer {
    fn default() -> Self {
        Self {
            view: Viewport::new(4.0),
            object: None,
            sequence: 0,
            direction: 0,
            playhead: Playhead::new(true),
            show_origin: false,
        }
    }
}

impl SpriteViewer {
    fn restart(&mut self) {
        self.playhead = Playhead::new(true);
        self.view.fit();
    }

    /// Switches the viewer to a different sequence on `object` and restarts playback.
    pub fn select_sequence(&mut self, object: u16, sequence: usize) {
        if self.object != Some(object) || self.sequence != sequence {
            self.object = Some(object);
            self.sequence = sequence;
            self.direction = 0;
            self.restart();
        }
    }

    /// Returns `(sequence_index, direction_index, current_image_bank_index)` for the open object.
    pub fn selection(
        &self,
        project: &fission_core::Project,
        object: u16,
        animations: &[Animation],
    ) -> Option<(usize, usize, Option<usize>)> {
        let (seq_idx, dir_idx) = if self.object == Some(object) {
            (self.sequence, self.direction)
        } else {
            (default_sequence(animations), 0)
        };
        let sequence = animations.get(seq_idx)?;
        let direction = sequence.directions.get(dir_idx)?;
        let frame_idx = if self.object == Some(object) {
            self.playhead
                .frame
                .min(direction.frames.len().saturating_sub(1))
        } else {
            0
        };
        let image = direction
            .frames
            .get(frame_idx)
            .and_then(|&h| project.image_index(u32::from(h)));
        Some((seq_idx, dir_idx, image))
    }

    /// Renders a primary `"Export GIF…"` button (`Ctrl+S`) and an `"Export ▾"` menu for additional
    /// formats (sprite sheet, PNG frames, current frame, or all animations of this object).
    pub fn export_menu(&self, ui: &mut Ui, cx: &mut Cx<'_>, object: u16, animations: &[Animation]) {
        let Some((sequence, direction, current_image)) =
            self.selection(cx.project, object, animations)
        else {
            return;
        };
        if cx.input.take(ViewCommand::Export) {
            cx.commands.push(Command::Export(Export::AnimationGif {
                object,
                sequence,
                direction,
            }));
        }
        ui.menu_button("Export ▾", |ui| {
            if ui.button("Sprite sheet (PNG)…").clicked() {
                cx.commands.push(Command::Export(Export::AnimationSheet {
                    object,
                    sequence,
                    direction,
                }));
                ui.close();
            }
            if ui
                .add_enabled(!cx.exporting, egui::Button::new("Frames (PNGs)…"))
                .clicked()
            {
                cx.commands.push(Command::Export(Export::AnimationFrames {
                    object,
                    sequence,
                    direction,
                }));
                ui.close();
            }
            if let Some(image) = current_image
                && ui.button("Current frame (PNG)…").clicked()
            {
                cx.commands.push(Command::Export(Export::Image(image)));
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(
                    !cx.exporting,
                    egui::Button::new("All animations of object (GIFs)…"),
                )
                .clicked()
            {
                cx.commands
                    .push(Command::Export(Export::ObjectAnimations { object }));
                ui.close();
            }
        });
        let gif_tip = command::EXPORT.tooltip(ui.ctx());
        if ui.button("Export GIF…").on_hover_text(gif_tip).clicked() {
            cx.commands.push(Command::Export(Export::AnimationGif {
                object,
                sequence,
                direction,
            }));
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>, object: u16, animations: &[Animation]) {
        if self.object != Some(object) {
            self.object = Some(object);
            (self.sequence, self.direction) = (default_sequence(animations), 0);
            self.restart();
        }
        let colors = cx.colors;
        let Some(sequence) = animations.get(self.sequence) else {
            widgets::empty_state(ui, Icon::Image, "No animations", "", colors);
            return;
        };
        let Some(animation) = sequence.directions.get(self.direction) else {
            self.direction = 0;
            return;
        };
        self.play(ui, cx, animation);

        let panel = egui::Frame::new()
            .fill(colors.panel)
            .inner_margin(margin::SECTION);
        egui::Panel::bottom("sprite_controls")
            .frame(panel)
            .show_separator_line(false)
            .show(ui, |ui| {
                self.controls(ui, cx, animations);
                self.filmstrip(ui, cx, animation);
            });
        self.stage(ui, cx, animation);
    }

    /// Handles the playback shortcuts and moves the animation forward.
    fn play(&mut self, ui: &Ui, cx: &mut Cx<'_>, animation: &AnimationDirection) {
        const DEFAULT_RATE: f32 = 60.0;
        let count = animation.frames.len();
        if cx.input.take(ViewCommand::TogglePlay) {
            self.playhead.toggle(animation);
        }
        if cx.input.take(ViewCommand::StepBack) {
            self.playhead.step(false, count);
        }
        if cx.input.take(ViewCommand::StepForward) {
            self.playhead.step(true, count);
        }

        let rate = cx
            .project
            .app_header()
            .map_or(DEFAULT_RATE, |h| h.frame_rate.max(1) as f32);
        let elapsed = ui.input(|i| i.stable_dt).min(0.25);
        // Wait for the first image, so the start isn't skipped while it loads.
        let first = animation.frames.first().copied();
        if first
            .and_then(|h| sprite_index(cx, h))
            .is_none_or(|i| cx.images.peek(i).is_some())
        {
            self.playhead.advance(elapsed * rate, animation);
        }
        let moves = count > 1 && animation.max_speed > 0;
        if self.playhead.playing && moves {
            ui.ctx().request_repaint();
        }
    }

    fn stage(&mut self, ui: &mut Ui, cx: &mut Cx<'_>, animation: &AnimationDirection) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(egui::Role::Image, true, "Animation preview"));
        let painter = ui.painter_at(rect);

        // Prefetch up to 64 frames of this sequence so playback stays smooth and steady.
        for &handle in animation.frames.iter().take(64) {
            if let Some(index) = sprite_index(cx, handle) {
                cx.images.get(index);
            }
        }
        // Estimate unloaded frames' hotspot ratio from the first loaded frame so mixing
        // hotspot-centered frames with unloaded (0, 0) fallback rects doesn't inflate bounds.
        let hotspot_ratio = animation
            .frames
            .iter()
            .filter_map(|&h| sprite_index(cx, h).and_then(|i| cx.images.peek(i)))
            .find(|s| s.size.x > 0.0 && s.size.y > 0.0)
            .map(|s| vec2(s.hotspot.x / s.size.x, s.hotspot.y / s.size.y));

        // Images are drawn around their hotspot, and the view fits all of them at once.
        let mut bounds = Rect::NOTHING;
        for handle in &animation.frames {
            let Some(index) = sprite_index(cx, *handle) else {
                continue;
            };
            if let Some(sprite) = cx.images.peek(index) {
                let min = Pos2::ZERO - sprite.hotspot;
                bounds = bounds.union(Rect::from_min_size(min, sprite.size));
            } else if let Some(entry) = cx.project.image_entries().get(index)
                && let (Some(w), Some(h)) = (entry.width, entry.height)
            {
                let size = vec2(f32::from(w), f32::from(h));
                let hotspot = hotspot_ratio.map_or(Vec2::ZERO, |r| size * r);
                bounds = bounds.union(Rect::from_min_size(Pos2::ZERO - hotspot, size));
            }
        }
        let bounds = if bounds.is_positive() {
            bounds
        } else {
            Rect::from_center_size(Pos2::ZERO, Vec2::splat(64.0))
        };
        self.view.update(&response, bounds, cx.input);

        painter.rect_filled(rect, 0.0, cx.colors.canvas);
        let area = self.view.to_screen(bounds);
        viewport::paint_checkerboard(&painter, area, cx.colors.dark);
        let handle = animation.frames.get(self.playhead.frame).copied();
        let index = handle.and_then(|h| sprite_index(cx, h));
        if let Some(sprite) = index.and_then(|i| cx.images.get(i)) {
            let min = Pos2::ZERO - sprite.hotspot;
            let target = Rect::from_min_size(min, sprite.size);
            sprite.paint(&painter, self.view.to_screen(target), Color32::WHITE);
        } else if index.is_none_or(|i| cx.images.has_failed(i)) {
            viewport::message(ui, rect, "This image is missing", cx.colors);
        }
        if self.show_origin {
            let origin = self.view.point_to_screen(Pos2::ZERO);
            let stroke = Stroke::new(1.0, cx.colors.accent);
            painter.hline(rect.x_range(), origin.y, stroke);
            painter.vline(origin.x, rect.y_range(), stroke);
        }

        let show_origin = &mut self.show_origin;
        viewport::controls(ui, rect, &mut self.view, cx.colors, |ui| {
            if icons::button(ui, Icon::Origin, "Show the hotspot", *show_origin).clicked() {
                *show_origin = !*show_origin;
            }
            ui.separator();
        });
    }

    fn controls(&mut self, ui: &mut Ui, cx: &mut Cx<'_>, animations: &[Animation]) {
        let sequence = &animations[self.sequence];
        let animation = &sequence.directions[self.direction];
        let (mut picked_sequence, mut picked_direction) = (self.sequence, self.direction);
        let count = animation.frames.len();
        ui.horizontal(|ui| {
            let back = command::STEP_BACK.tooltip(ui.ctx());
            if icons::button(ui, Icon::StepBack, &back, false).clicked() {
                self.playhead.step(false, count);
            }
            let icon = if self.playhead.playing {
                Icon::Pause
            } else {
                Icon::Play
            };
            let play = command::PLAY.tooltip(ui.ctx());
            if icons::button(ui, icon, &play, false).clicked() {
                self.playhead.toggle(animation);
            }
            let forward = command::STEP_FORWARD.tooltip(ui.ctx());
            if icons::button(ui, Icon::StepForward, &forward, false).clicked() {
                self.playhead.step(true, count);
            }
            ui.add_space(space::SM);

            egui::ComboBox::from_id_salt("sequence")
                .selected_text(animation_name(sequence.index))
                .width(140.0)
                .show_ui(ui, |ui| {
                    for (i, a) in animations.iter().enumerate() {
                        ui.selectable_value(&mut picked_sequence, i, animation_name(a.index));
                    }
                });
            if sequence.directions.len() > 1 {
                direction_dial(ui, &sequence.directions, &mut picked_direction, cx.colors);
            }

            ui.add_space(space::SM);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let position = format!(
                    "Image {} of {}",
                    self.playhead.frame + 1,
                    animation.frames.len()
                );
                ui.label(RichText::new(position).size(text::LABEL));
                widgets::hint(ui, &timing(animation), cx.colors);
            });
        });
        if (picked_sequence, picked_direction) != (self.sequence, self.direction) {
            if picked_sequence != self.sequence {
                picked_direction = 0;
            }
            (self.sequence, self.direction) = (picked_sequence, picked_direction);
            self.restart();
        }
    }

    /// Thumbnails of every image in the sequence.
    fn filmstrip(&mut self, ui: &mut Ui, cx: &mut Cx<'_>, animation: &AnimationDirection) {
        if animation.frames.len() < 2 {
            return;
        }
        ui.add_space(space::XS);
        let stride = THUMBNAIL + space::XS;
        let width = stride * animation.frames.len() as f32;
        egui::ScrollArea::horizontal()
            .id_salt(("filmstrip", self.object, self.sequence, self.direction))
            .auto_shrink([false, true])
            .show_viewport(ui, |ui, visible| {
                let (strip, _) = ui.allocate_exact_size(vec2(width, THUMBNAIL), Sense::hover());
                let first = (visible.left() / stride).floor().max(0.0) as usize;
                let last = (visible.right() / stride).ceil() as usize;
                let shown = animation.frames.iter().enumerate();
                for (i, handle) in shown.take(last).skip(first) {
                    let min = strip.min + vec2(stride * i as f32, 0.0);
                    let rect = Rect::from_min_size(min, Vec2::splat(THUMBNAIL));
                    let id = ui.scope_id().with(i);
                    let response = ui.interact(rect, id, Sense::click());
                    let index = sprite_index(cx, *handle);
                    let active = i == self.playhead.frame;
                    thumbnail(ui, cx, &response, index, active);
                    if response.clicked() {
                        self.playhead.playing = false;
                        self.playhead.frame = i;
                    }
                    if response.double_clicked()
                        && let Some(index) = index
                    {
                        cx.go(cx.place.with_image(index));
                    }
                }
            });
    }
}

/// Whether any sequence in `animations` actually animates (has at least one multi-frame direction).
pub fn has_multiframe_animation(animations: &[Animation]) -> bool {
    animations
        .iter()
        .any(|a| a.directions.iter().any(|d| d.frames.len() > 1))
}

/// Picks the first multi-frame sequence (skipping 1-frame `Stopped` placeholders), or `0`.
pub fn default_sequence(animations: &[Animation]) -> usize {
    animations
        .iter()
        .position(|a| a.directions.iter().any(|d| d.frames.len() > 1))
        .unwrap_or(0)
}

fn sprite_index(cx: &Cx<'_>, handle: u16) -> Option<usize> {
    cx.project.image_index(u32::from(handle))
}

/// A square showing a scaled-down image, or an icon while it loads.
pub fn thumbnail(
    ui: &Ui,
    cx: &mut Cx<'_>,
    response: &egui::Response,
    index: Option<usize>,
    active: bool,
) {
    let (rect, colors) = (response.rect, cx.colors);
    let fill = theme::mix(colors.panel, colors.canvas, 0.6);
    let stroke = if active {
        Stroke::new(2.0, colors.accent)
    } else if response.hovered() {
        Stroke::new(1.0, colors.muted)
    } else {
        Stroke::new(1.0, colors.border)
    };
    ui.painter().rect_filled(rect, radius::CONTROL, fill);
    let room = rect.shrink(4.0);
    match index.and_then(|i| cx.images.get(i)) {
        Some(sprite) => {
            // Small images stay at their real size, so they remain recognizable.
            let scale = (room.size() / sprite.size).min_elem().min(1.0);
            let target = Rect::from_center_size(rect.center(), sprite.size * scale);
            sprite.paint(ui.painter(), target, Color32::WHITE);
        }
        None => icons::paint(
            ui.painter(),
            Icon::Image,
            rect.center(),
            size::SMALL_ICON,
            colors.muted.gamma_multiply(0.4),
        ),
    }
    ui.painter()
        .rect_stroke(rect, radius::CONTROL, stroke, StrokeKind::Inside);
    response.widget_info(|| {
        let label = index.map_or_else(|| "Missing image".into(), |i| format!("Image {i}"));
        WidgetInfo::selected(egui::Role::ListItem, true, active, label)
    });
}

fn timing(animation: &AnimationDirection) -> String {
    let speed = if animation.min_speed == animation.max_speed {
        format!("Speed {}", animation.max_speed)
    } else {
        format!("Speed {} to {}", animation.min_speed, animation.max_speed)
    };
    match (animation.repeat, animation.back_to) {
        (0, 0) => format!("{speed}, loops"),
        (0, back) => format!("{speed}, loops back to image {}", back + 1),
        (1, _) => format!("{speed}, plays once"),
        (n, _) => format!("{speed}, plays {n} times"),
    }
}

/// A clock face with a dot for each direction the sequence has.
fn direction_dial(
    ui: &mut Ui,
    directions: &[AnimationDirection],
    selected: &mut usize,
    colors: Colors,
) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(DIAL), Sense::click());
    let center = rect.center();
    let reach = DIAL / 2.0 - 8.0;
    let point = |direction: u8| center + reach * angle(direction);
    let painter = ui.painter();
    painter.circle_filled(center, DIAL / 2.0, colors.raised);

    let nearest = response.hover_pos().and_then(|pointer| {
        (0..directions.len()).min_by(|a, b| {
            let distance = |i: &usize| point(directions[*i].direction).distance_sq(pointer);
            distance(a).total_cmp(&distance(b))
        })
    });
    let current = point(directions[*selected].direction);
    painter.line_segment([center, current], Stroke::new(2.0, colors.accent));
    for (i, direction) in directions.iter().enumerate() {
        let (dot, color) = if i == *selected {
            (5.0, colors.accent)
        } else if nearest == Some(i) {
            (4.5, colors.text)
        } else {
            (3.0, colors.muted)
        };
        painter.circle_filled(point(direction.direction), dot, color);
    }
    if response.has_focus() {
        painter.circle_stroke(center, DIAL / 2.0, Stroke::new(1.5, colors.accent));
        let count = directions.len();
        if count > 1 {
            if ui.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                *selected = (*selected + 1) % count;
            } else if ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                *selected = (*selected + count - 1) % count;
            }
        }
    }
    response.widget_info(|| {
        let label = format!("Direction {}", directions[*selected].direction);
        WidgetInfo::labeled(egui::Role::Button, true, label)
    });
    if response.clicked()
        && let Some(nearest) = nearest
    {
        *selected = nearest;
    }
    let shown = nearest.unwrap_or(*selected);
    response.on_hover_text(format!("Direction {}", directions[shown].direction));
}

/// Unit vector of a direction. Zero points right, and the rest go counterclockwise.
fn angle(direction: u8) -> Vec2 {
    let turn = f32::from(direction % DIRECTIONS) / f32::from(DIRECTIONS);
    Vec2::angled(-turn * std::f32::consts::TAU)
}

#[cfg(test)]
mod tests {
    use fission_core::ast::AnimationDirection;

    use super::{Playhead, angle};

    fn animation(speed: u8, repeat: u16, back_to: u16) -> AnimationDirection {
        AnimationDirection {
            direction: 0,
            min_speed: speed,
            max_speed: speed,
            repeat,
            back_to,
            frames: vec![1, 2, 3],
        }
    }

    #[test]
    fn full_speed_shows_one_image_per_tick() {
        let mut head = Playhead::new(true);
        head.advance(2.0, &animation(100, 0, 0));
        assert_eq!(head.frame, 2);
        head.advance(1.0, &animation(100, 0, 1));
        assert_eq!(head.frame, 1);
    }

    #[test]
    fn half_speed_takes_two_ticks() {
        let mut head = Playhead::new(true);
        head.advance(1.0, &animation(50, 0, 0));
        assert_eq!(head.frame, 0);
        head.advance(1.0, &animation(50, 0, 0));
        assert_eq!(head.frame, 1);
    }

    #[test]
    fn repeats_then_stops_on_the_last_image() {
        let twice = animation(100, 2, 0);
        let mut head = Playhead::new(true);
        head.advance(50.0, &twice);
        assert_eq!((head.frame, head.playing), (2, false));
        head.toggle(&twice);
        assert_eq!((head.frame, head.playing), (0, true));
    }

    #[test]
    fn stepping_wraps_around() {
        let mut head = Playhead::new(true);
        head.step(false, 3);
        assert_eq!((head.frame, head.playing), (2, false));
        head.step(true, 3);
        assert_eq!(head.frame, 0);
    }

    #[test]
    fn direction_eight_points_up() {
        let up = angle(8);
        assert!(up.x.abs() < 0.001 && (up.y + 1.0).abs() < 0.001);
    }

    #[test]
    fn default_sequence_skips_single_frame_stopped_placeholder() {
        let single = fission_core::ast::Animation {
            index: 0,
            directions: vec![AnimationDirection {
                frames: vec![1],
                ..animation(50, 1, 0)
            }],
        };
        let multi = fission_core::ast::Animation {
            index: 12,
            directions: vec![animation(50, 1, 0)],
        };
        assert_eq!(super::default_sequence(&[single.clone(), multi]), 1);
        assert_eq!(super::default_sequence(std::slice::from_ref(&single)), 0);
        assert!(!super::has_multiframe_animation(std::slice::from_ref(
            &single
        )));
    }
}
