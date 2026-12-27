// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Frames, as a layout preview or as an event sheet.

use eframe::egui::{self, RichText, Sense, Ui};
use fission_core::ast::{Frame, FrameInstance};
use fission_core::format::format_event;

use crate::canvas::{Canvas, instance_name};
use crate::command::{self, Command, Export, ViewCommand};
use crate::cx::{Cx, object_icon};
use crate::icons::{self, Icon};
use crate::place::{FrameTab, QueryKind};
use crate::sheet::Sheet;
use crate::style::{size, space, text};
use crate::widgets::{self, Row};

#[derive(Default)]
pub struct Frames {
    canvas: Canvas,
    /// The sheet of the frame it was built for.
    sheet: Option<(usize, Sheet)>,
    event_filter: String,
    object_filter: String,
}

impl Frames {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let project = cx.project;
        super::list_panel(ui, cx, frame_list);
        let Some(frame) = project.frames().get(cx.place.frame) else {
            super::body(ui, cx, |ui, cx| {
                let detail = "This project has no frames.";
                widgets::empty_state(ui, Icon::Frame, "No frames", detail, cx.colors);
            });
            return;
        };

        if cx.input.take(ViewCommand::SwitchTab) {
            cx.place.tab = match cx.place.tab {
                FrameTab::Layout => FrameTab::Events,
                FrameTab::Events => FrameTab::Layout,
            };
        }
        Self::header(ui, cx, frame);
        match cx.place.tab {
            FrameTab::Layout => {
                super::inspector(ui, cx, |ui, cx| self.inspector(ui, cx, frame));
                super::stage(ui, cx, |ui, cx| self.canvas.show(ui, cx, frame));
            }
            FrameTab::Events => super::body(ui, cx, |ui, cx| self.events(ui, cx, frame)),
        }
    }

    fn header(ui: &mut Ui, cx: &mut Cx<'_>, frame: &Frame) {
        super::header(
            ui,
            cx,
            &frame.name,
            |ui, cx| {
                let size = format!("{} × {}", frame.width, frame.height);
                widgets::badge(ui, &size, cx.colors);
            },
            |ui, cx| {
                let tabs = [(FrameTab::Layout, "Layout"), (FrameTab::Events, "Events")];
                let tooltip = command::SWITCH_TAB.tooltip(ui.ctx());
                ui.scope(|ui| widgets::segmented(ui, &mut cx.place.tab, tabs, cx.colors))
                    .response
                    .on_hover_text(tooltip);
                if cx.place.tab == FrameTab::Events {
                    Self::sheet_actions(ui, cx, frame);
                }
            },
        );
    }

    fn sheet_actions(ui: &mut Ui, cx: &mut Cx<'_>, frame: &Frame) {
        ui.add_space(space::SM);
        if super::header_action(ui, cx, "Export", &command::EXPORT, ViewCommand::Export) {
            cx.commands
                .push(Command::Export(Export::Events(frame.index)));
        }
        // Copies the selected event, or the whole sheet when none is.
        let selected = cx.place.event.and_then(|e| frame.events.events.get(e));
        let copy_label = if selected.is_some() {
            "Copy event"
        } else {
            "Copy sheet"
        };
        if super::header_action(ui, cx, copy_label, &command::COPY, ViewCommand::Copy) {
            if let Some(event) = selected {
                super::copy(cx, format_event(cx.project, event), "event");
            } else {
                let sheet = fission_core::format::format_frame_events(cx.project, frame.index);
                super::copy(cx, sheet.unwrap_or_default(), "event sheet");
            }
        }
    }

    fn events(&mut self, ui: &mut Ui, cx: &mut Cx<'_>, frame: &Frame) {
        let sheet = match &mut self.sheet {
            Some((index, sheet)) if *index == frame.index => sheet,
            slot => {
                self.event_filter.clear();
                &mut slot
                    .insert((frame.index, Sheet::of_frame(cx.project, frame.index)))
                    .1
            }
        };
        if cx.input.take(ViewCommand::Deselect) {
            cx.place.event = None;
        }
        // Jumping to an event that the filter hides clears the filter.
        let filter = &mut self.event_filter;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::MD;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let total = widgets::counted(frame.events.events.len(), "event");
                let label = if filter.is_empty() {
                    total
                } else {
                    format!("{} of {total}", widgets::count(sheet.event_count()))
                };
                widgets::hint(ui, &label, cx.colors);
                let hint = "Filter by object, action, or text";
                widgets::filter_field(ui, filter, hint, cx.input, cx.colors);
            });
        });
        sheet.set_filter(filter);
        ui.add_space(space::XS);

        if sheet.is_empty() && !frame.events.events.is_empty() {
            widgets::no_matches(ui, filter, "events", cx.colors);
            return;
        }
        if frame.events.events.is_empty() {
            let detail = "This frame has no events.";
            widgets::empty_state(ui, Icon::Events, "No events", detail, cx.colors);
            return;
        }
        if cx.place.event.is_some() {
            widgets::hint(
                ui,
                "Right-click an event to jump to its objects, or press Esc to clear selection.",
                cx.colors,
            );
            ui.add_space(space::XS);
        }
        let selected = cx.place.event.map(|e| (frame.index, e));
        if let Some((_, event)) = sheet.show(ui, cx, selected) {
            cx.place.event = Some(event);
        }
        if sheet.filter_was_cleared() {
            filter.clear();
        }
    }

    fn inspector(&mut self, ui: &mut Ui, cx: &mut Cx<'_>, frame: &Frame) {
        if let Some((index, instance)) = cx
            .place
            .instance
            .and_then(|i| Some((i, frame.instances.get(i)?)))
        {
            selection(ui, cx, frame, index, instance);
        }
        if !frame.layers.is_empty() {
            self.layers(ui, cx, frame);
        }
        self.instances(ui, cx, frame);
    }

    /// Layers from front to back, each with a visibility toggle.
    fn layers(&mut self, ui: &mut Ui, cx: &Cx<'_>, frame: &Frame) {
        const MAX_HEIGHT: f32 = 180.0;
        let colors = cx.colors;
        widgets::caption(ui, "Layers", colors);
        egui::ScrollArea::vertical()
            .id_salt("layers")
            .max_height(MAX_HEIGHT)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for layer in frame.layers.iter().rev() {
                    let shown = self.canvas.is_layer_shown(layer.index);
                    let size = egui::vec2(ui.available_width(), size::ROW);
                    let (_, response) = ui.allocate_exact_size(size, Sense::click());
                    let count = frame
                        .instances
                        .iter()
                        .filter(|i| usize::try_from(i.layer) == Ok(layer.index))
                        .count();
                    let label = if layer.name.is_empty() {
                        format!("Layer {}", layer.index + 1)
                    } else {
                        layer.name.clone()
                    };
                    let detail = if layer.is_hidden_at_start() {
                        format!("starts hidden · {count}")
                    } else {
                        count.to_string()
                    };
                    let icon = if shown { Icon::Visible } else { Icon::Hidden };
                    let row = Row::new(label, detail).icon(icon).dimmed(!shown);
                    widgets::paint_row(ui, &response, &row, false, colors);
                    if response.on_hover_text("Show or hide this layer").clicked() {
                        self.canvas.toggle_layer(layer.index);
                    }
                }
            });
        ui.add_space(space::LG);
    }

    /// Everything placed in the frame.
    fn instances(&mut self, ui: &mut Ui, cx: &mut Cx<'_>, frame: &Frame) {
        let (project, colors) = (cx.project, cx.colors);
        let title = format!("Objects ({})", widgets::count(frame.instances.len()));
        widgets::caption(ui, &title, colors);
        let hint = "Filter objects";
        widgets::filter_field(ui, &mut self.object_filter, hint, cx.input, colors);

        let needle = self.object_filter.trim().to_lowercase();
        let shown: Vec<usize> = (0..frame.instances.len())
            .filter(|i| widgets::matches(instance_name(project, frame, *i), &needle))
            .collect();
        if shown.is_empty() && !frame.instances.is_empty() {
            widgets::no_matches(ui, &mut self.object_filter, "objects", colors);
            return;
        }
        let selected = cx
            .place
            .instance
            .and_then(|i| shown.iter().position(|s| *s == i));
        let outcome = widgets::list(
            ui,
            "instances",
            shown.len(),
            selected,
            cx.input,
            colors,
            |row| {
                let instance = &frame.instances[shown[row]];
                let object = project.object_by_handle(instance.object_info);
                Row::new(
                    object.map_or("Unknown object", |o| o.name.as_str()),
                    format!("{}, {}", instance.x, instance.y),
                )
                .icon(object.map_or(Icon::Object, object_icon))
                .dimmed(object.is_some_and(|o| !o.visible_at_start))
            },
        );
        if let Some(row) = outcome.selected {
            cx.place.instance = Some(shown[row]);
        }
        if let Some(row) = outcome.double_clicked {
            cx.go(cx
                .place
                .with_object(frame.instances[shown[row]].object_info));
        }
    }
}

fn frame_list(ui: &mut Ui, cx: &mut Cx<'_>) {
    let project = cx.project;
    widgets::caption(ui, "Frames", cx.colors);
    // On the layout page, the arrow keys move through the objects instead.
    let on_layout = cx.place.tab == FrameTab::Layout && cx.place.instance.is_some();
    let on_events = cx.place.tab == FrameTab::Events && cx.place.event.is_some();
    let mut unused = command::ViewInput::default();
    let input = if on_layout || on_events {
        &mut unused
    } else {
        &mut *cx.input
    };
    let outcome = widgets::list(
        ui,
        "frames",
        project.frames().len(),
        Some(cx.place.frame),
        input,
        cx.colors,
        |i| {
            let frame = &project.frames()[i];
            let events = widgets::count(frame.events.events.len());
            Row::new(format!("{}  {}", i + 1, frame.name), events)
        },
    );
    if let Some(index) = outcome.selected
        && index != cx.place.frame
    {
        cx.place.frame = index;
        cx.place.event = None;
        cx.place.instance = None;
    }
}

/// Details of the selected instance.
fn selection(ui: &mut Ui, cx: &mut Cx<'_>, frame: &Frame, index: usize, instance: &FrameInstance) {
    let (project, colors) = (cx.project, cx.colors);
    let object = project.object_by_handle(instance.object_info);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icons::small_button(ui, Icon::Close, "Clear selection").clicked() {
                cx.place.instance = None;
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let name = instance_name(project, frame, index);
                ui.add(egui::Label::new(RichText::new(name).size(text::TITLE)).truncate());
            });
        });
    });
    widgets::property_grid(ui, "selection", |ui| {
        if let Some(object) = object {
            widgets::property(ui, "Type", object.type_name.clone(), colors);
        }
        let position = format!("{}, {}", instance.x, instance.y);
        widgets::property(ui, "Position", position, colors);
        widgets::property(ui, "Layer", (instance.layer + 1).to_string(), colors);
        if let Some(object) = object {
            let hidden = if object.visible_at_start { "Yes" } else { "No" };
            widgets::property(ui, "Visible at start", hidden, colors);
            if object.opacity() < 1.0 {
                let opacity = format!("{:.0}%", object.opacity() * 100.0);
                widgets::property(ui, "Opacity", opacity, colors);
            }
        }
    });
    ui.add_space(space::XS);
    let handle = instance.object_info;
    if super::wide_button(ui, Icon::Object, "Open object").clicked() {
        cx.go(cx.place.with_object(handle));
    }
    if super::wide_button(ui, Icon::References, "Find references").clicked() {
        cx.go(cx.place.with_query(QueryKind::Object, handle.to_string()));
    }
    ui.add_space(space::LG);
}
