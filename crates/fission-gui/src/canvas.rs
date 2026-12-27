// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! An interactive preview of a frame as it looks when it starts.

use std::collections::HashSet;

use eframe::egui::{
    self, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use fission_core::Project;
use fission_core::ast::Frame;

use crate::command::{self, ViewCommand};
use crate::cx::Cx;
use crate::icons::{self, Icon};
use crate::look::Look;
use crate::place::QueryKind;
use crate::style::text;
use crate::theme;
use crate::viewport::{self, Viewport};

/// Opacity of objects that aren't visible yet, while they are shown anyway.
const GHOST: f32 = 0.35;

pub struct Item {
    /// Position in the frame's instance list.
    pub instance: usize,
    pub layer: usize,
    look: Look,
    at: Pos2,
    pub hidden: bool,
    opacity: f32,
}

/// Everything in one frame, from back to front.
struct Scene {
    frame: usize,
    items: Vec<Item>,
}

impl Scene {
    fn new(project: &Project, frame: &Frame) -> Self {
        let mut items: Vec<Item> = frame
            .instances
            .iter()
            .enumerate()
            .filter_map(|(index, instance)| {
                let object = project.object_by_handle(instance.object_info)?;
                let layer = usize::try_from(instance.layer).unwrap_or(0);
                let layer_hidden = frame
                    .layers
                    .get(layer)
                    .is_some_and(fission_core::ast::FrameLayer::is_hidden_at_start);
                Some(Item {
                    instance: index,
                    layer,
                    look: Look::of(project, object),
                    at: pos2(instance.x as f32, instance.y as f32),
                    hidden: layer_hidden || !object.visible_at_start || object.opacity() <= 0.0,
                    opacity: object.opacity(),
                })
            })
            .collect();
        // Within a layer, backdrops are always behind other objects.
        items.sort_by_key(|item| (item.layer, !item.look.is_backdrop()));
        Self {
            frame: frame.index,
            items,
        }
    }
}

pub struct Canvas {
    view: Viewport,
    scene: Option<Scene>,
    hidden_layers: HashSet<usize>,
    /// Show objects that are invisible when the frame starts.
    show_hidden: bool,
    /// Outline the part of the frame the game window shows first.
    show_window: bool,
    /// Instance that was last brought into view.
    revealed: Option<usize>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            view: Viewport::new(1.0),
            scene: None,
            hidden_layers: HashSet::new(),
            show_hidden: false,
            show_window: true,
            revealed: None,
        }
    }
}

impl Canvas {
    fn load(&mut self, project: &Project, frame: &Frame) {
        if self.scene.as_ref().is_some_and(|s| s.frame == frame.index) {
            return;
        }
        self.scene = Some(Scene::new(project, frame));
        self.hidden_layers.clear();
        self.revealed = None;
        self.view.fit();
    }

    pub fn is_layer_shown(&self, layer: usize) -> bool {
        !self.hidden_layers.contains(&layer)
    }

    pub fn toggle_layer(&mut self, layer: usize) {
        if !self.hidden_layers.remove(&layer) {
            self.hidden_layers.insert(layer);
        }
    }

    fn is_shown(&self, item: &Item, selected: Option<usize>) -> bool {
        self.is_layer_shown(item.layer)
            && (self.show_hidden || !item.hidden || selected == Some(item.instance))
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>, frame: &Frame) {
        self.load(cx.project, frame);
        if cx.input.take(ViewCommand::ToggleHidden) {
            self.show_hidden = !self.show_hidden;
        }
        if cx.input.take(ViewCommand::Deselect) {
            cx.place.instance = None;
        }

        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        response.widget_info(|| {
            WidgetInfo::labeled(egui::Role::Image, true, format!("Layout of {}", frame.name))
        });
        let bounds = Rect::from_min_size(Pos2::ZERO, frame_size(frame));
        self.reveal_selection(cx);
        self.view.update(&response, bounds, cx.input);

        let painter = ui.painter_at(rect);
        let surface = theme::mix(cx.colors.canvas, egui::Color32::BLACK, 0.25);
        painter.rect_filled(rect, 0.0, surface);
        let page = self.view.to_screen(bounds);
        let [r, g, b] = frame.background_rgb();
        painter.rect_filled(page, 0.0, egui::Color32::from_rgb(r, g, b));
        self.paint_items(&painter, cx);
        self.paint_outlines(&painter, cx, page);

        let under_pointer = response
            .hover_pos()
            .map(|p| self.items_at(self.view.to_content(p), cx))
            .unwrap_or_default();
        self.paint_hover(&painter, cx, frame, &under_pointer);
        if response.clicked() {
            cx.place.instance = next_pick(&under_pointer, cx.place.instance);
            self.revealed = cx.place.instance;
        }
        self.context_menu(&response, cx, frame);

        let (show_hidden, show_window) = (&mut self.show_hidden, &mut self.show_window);
        viewport::controls(ui, rect, &mut self.view, cx.colors, |ui| {
            let icon = if *show_hidden {
                Icon::Visible
            } else {
                Icon::Hidden
            };
            let tooltip = command::TOGGLE_HIDDEN.tooltip(ui.ctx());
            if icons::button(ui, icon, &tooltip, *show_hidden).clicked() {
                *show_hidden = !*show_hidden;
            }
            if icons::button(ui, Icon::Window, "Outline the game window", *show_window).clicked() {
                *show_window = !*show_window;
            }
            ui.separator();
        });
    }

    /// Pans to an instance that was selected from outside the canvas.
    fn reveal_selection(&mut self, cx: &Cx<'_>) {
        if self.revealed == cx.place.instance {
            return;
        }
        self.revealed = cx.place.instance;
        let target = self.items().find(|i| Some(i.instance) == self.revealed);
        if let Some(rect) = target.map(|i| i.look.bounds(i.at, cx.project, cx.images)) {
            self.view.reveal(rect);
        }
    }

    fn items(&self) -> impl DoubleEndedIterator<Item = &Item> {
        self.scene.iter().flat_map(|s| &s.items)
    }

    fn paint_items(&self, painter: &egui::Painter, cx: &mut Cx<'_>) {
        let visible = self.view.visible();
        for item in self.items() {
            if !self.is_shown(item, cx.place.instance) {
                continue;
            }
            let bounds = item.look.bounds(item.at, cx.project, cx.images);
            // An image's hotspot is unknown until it loads, so look a full image further.
            let loaded = item
                .look
                .images()
                .iter()
                .all(|i| cx.images.peek(*i).is_some());
            let reach = if loaded { Vec2::ZERO } else { bounds.size() };
            if !visible.intersects(bounds.expand2(reach)) {
                continue;
            }
            if !loaded {
                for image in item.look.images() {
                    cx.images.get(*image);
                }
            }
            let opacity = if item.hidden { GHOST } else { item.opacity };
            item.look
                .paint(painter, &self.view, bounds, cx.images, opacity, cx.colors);
        }
    }

    /// Outlines the frame, the game window, and the selection.
    fn paint_outlines(&self, painter: &egui::Painter, cx: &Cx<'_>, page: Rect) {
        let edge = Stroke::new(1.0, cx.colors.muted.gamma_multiply(0.5));
        painter.rect_stroke(page, 0.0, edge, StrokeKind::Outside);

        if self.show_window
            && let Some(header) = cx.project.app_header()
        {
            let size = vec2(
                f32::from(header.window_width),
                f32::from(header.window_height),
            );
            let window = self.view.to_screen(Rect::from_min_size(Pos2::ZERO, size));
            if page.expand(1.0) != window.expand(1.0) {
                let corners = [
                    window.left_top(),
                    window.right_top(),
                    window.right_bottom(),
                    window.left_bottom(),
                    window.left_top(),
                ];
                let stroke = Stroke::new(1.0, cx.colors.accent.gamma_multiply(0.8));
                painter.extend(egui::Shape::dashed_line(&corners, stroke, 6.0, 4.0));
            }
        }

        let selected = self.items().find(|i| Some(i.instance) == cx.place.instance);
        if let Some(item) = selected {
            let rect = self
                .view
                .to_screen(item.look.bounds(item.at, cx.project, cx.images));
            let stroke = Stroke::new(2.0, cx.colors.accent);
            painter.rect_stroke(rect, 2.0, stroke, StrokeKind::Outside);
            painter.circle_filled(self.view.point_to_screen(item.at), 3.0, cx.colors.accent);
        }
    }

    /// Outlines and names the object that a click would select.
    fn paint_hover(
        &self,
        painter: &egui::Painter,
        cx: &Cx<'_>,
        frame: &Frame,
        under_pointer: &[usize],
    ) {
        let Some(target) = next_pick(under_pointer, cx.place.instance) else {
            return;
        };
        let Some(item) = self.items().find(|i| i.instance == target) else {
            return;
        };
        let rect = self
            .view
            .to_screen(item.look.bounds(item.at, cx.project, cx.images));
        let stroke = Stroke::new(1.0, cx.colors.accent.gamma_multiply(0.7));
        painter.rect_stroke(rect, 2.0, stroke, StrokeKind::Outside);

        let name = instance_name(cx.project, frame, target);
        let label_text = if under_pointer.len() > 1 {
            let pos = under_pointer
                .iter()
                .position(|&i| i == target)
                .map_or(1, |p| p + 1);
            format!(
                "{name} ({pos}/{} · click to cycle · right-click)",
                under_pointer.len()
            )
        } else {
            name.to_owned()
        };
        let galley = painter.layout_no_wrap(
            label_text,
            FontId::proportional(text::SMALL),
            cx.colors.text,
        );
        // Keep the label inside the canvas when the object starts outside of it.
        let room = painter.clip_rect().shrink(6.0);
        let label = Rect::from_min_size(
            rect.left_top() - vec2(0.0, galley.size().y + 10.0),
            galley.size() + vec2(12.0, 6.0),
        );
        let min = label.min.min(room.max - label.size()).max(room.min);
        let label = Rect::from_min_size(min, label.size());
        painter.rect_filled(label, 5.0, cx.colors.panel);
        painter.galley(label.min + vec2(6.0, 3.0), galley, cx.colors.text);
    }

    /// Instances at a point in the frame, from front to back.
    fn items_at(&self, point: Pos2, cx: &Cx<'_>) -> Vec<usize> {
        self.items()
            .rev()
            .filter(|i| self.is_shown(i, cx.place.instance))
            .filter(|i| {
                i.look
                    .bounds(i.at, cx.project, cx.images)
                    .expand(2.0 / self.view.zoom)
                    .contains(point)
            })
            .map(|i| i.instance)
            .collect()
    }

    /// Lists the objects stacked under the pointer.
    fn context_menu(&self, response: &egui::Response, cx: &mut Cx<'_>, frame: &Frame) {
        const MAX_ITEMS: usize = 14;
        let memory = response.id.with("menu");
        if response.secondary_clicked()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let mut stack = self.items_at(self.view.to_content(pointer), cx);
            stack.truncate(MAX_ITEMS);
            response.ctx.data_mut(|d| d.insert_temp(memory, stack));
        }
        response.context_menu(|ui| {
            let stack: Vec<usize> = ui.data(|d| d.get_temp(memory)).unwrap_or_default();
            if stack.is_empty() {
                ui.label("No objects here");
                return;
            }
            for instance in stack {
                let name = instance_name(cx.project, frame, instance);
                let handle = frame.instances[instance].object_info;
                ui.menu_button(name, |ui| {
                    if ui.button("Select").clicked() {
                        cx.place.instance = Some(instance);
                        ui.close();
                    }
                    if ui.button("Open object").clicked() {
                        cx.go(cx.place.with_object(handle));
                        ui.close();
                    }
                    if ui.button("Find references").clicked() {
                        cx.go(cx.place.with_query(QueryKind::Object, handle.to_string()));
                        ui.close();
                    }
                });
            }
        });
    }
}

/// Clicking a stack of objects again selects the one behind the current selection.
fn next_pick(stack: &[usize], selected: Option<usize>) -> Option<usize> {
    let current = stack.iter().position(|i| Some(*i) == selected);
    let next = current.map_or(0, |i| (i + 1) % stack.len());
    stack.get(next).copied()
}

fn frame_size(frame: &Frame) -> Vec2 {
    vec2(frame.width.max(1) as f32, frame.height.max(1) as f32)
}

pub fn instance_name<'a>(project: &'a Project, frame: &Frame, instance: usize) -> &'a str {
    frame
        .instances
        .get(instance)
        .and_then(|i| project.object_by_handle(i.object_info))
        .map_or("Unknown object", |o| o.name.as_str())
}

#[cfg(test)]
mod tests {
    use super::next_pick;

    #[test]
    fn repeated_clicks_go_deeper_and_wrap() {
        let stack = [9, 4, 7];
        assert_eq!(next_pick(&stack, None), Some(9));
        assert_eq!(next_pick(&stack, Some(9)), Some(4));
        assert_eq!(next_pick(&stack, Some(7)), Some(9));
        assert_eq!(next_pick(&stack, Some(1)), Some(9));
        assert_eq!(next_pick(&[], Some(9)), None);
    }
}
