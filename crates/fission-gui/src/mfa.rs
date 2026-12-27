// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Read-only `.mfa` project sheets, reusing the virtualized [`Sheet`] widget.

use std::path::Path;
use std::time::Duration;

use eframe::egui::{self, RichText, Sense, Ui, vec2};
use fission_core::format::format_event;
use fission_mfa::view::ProjectView;

use crate::command::{self, Command, ViewCommand, ViewInput};
use crate::icons::Icon;
use crate::jobs;
use crate::sheet::Sheet;
use crate::style::{margin, size, space, text};
use crate::theme::Colors;
use crate::widgets::{self, Row};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Page {
    #[default]
    Globals,
    Frame(usize),
    Behavior(usize, usize),
}

pub struct Reader {
    source: ProjectView,
    title: String,
    status: String,
    page: Page,
    sheet: Option<Sheet>,
    filter: String,
    selected: Option<(usize, usize)>,
}

impl Reader {
    pub fn new(source: ProjectView, path: &Path, took: Duration) -> Self {
        let title = if source.name.trim().is_empty() {
            jobs::name(path)
        } else {
            source.name.clone()
        };
        let status = format!("{}  ·  opened in {} ms", path.display(), took.as_millis());
        let page = if source.global_events().is_none() && !source.frames().is_empty() {
            Page::Frame(0)
        } else {
            Page::Globals
        };
        let mut reader = Self {
            source,
            title,
            status,
            page,
            sheet: None,
            filter: String::new(),
            selected: None,
        };
        reader.rebuild_sheet();
        reader
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub const fn build(&self) -> u32 {
        self.source.build
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    fn rebuild_sheet(&mut self) {
        self.filter.clear();
        self.selected = None;
        self.sheet = match self.page {
            Page::Globals => match self.source.global_events() {
                Some(Ok(sheet)) => {
                    let names = self.source.global_names(sheet);
                    Some(Sheet::of_sheet(&names, 0, &sheet.events))
                }
                _ => None,
            },
            Page::Frame(index) => self.source.frames().get(index).map(|frame| {
                let names = self.source.names(frame);
                Sheet::of_sheet(&names, frame.frame.index, &frame.frame.events)
            }),
            Page::Behavior(frame_index, behavior_index) => {
                self.source.frames().get(frame_index).and_then(|frame| {
                    let behavior = frame.behaviors.get(behavior_index)?;
                    let sheet = behavior.sheet.as_ref().ok()?;
                    let names = self.source.behavior_names(frame, sheet);
                    Some(Sheet::of_sheet(&names, frame.frame.index, &sheet.events))
                })
            }
        };
    }

    fn copy_text(&self) -> String {
        match self.page {
            Page::Globals => self
                .source
                .format_global_events()
                .unwrap_or_else(|| "No global events.".into()),
            Page::Frame(index) => self
                .source
                .frames()
                .get(index)
                .map(|frame| self.source.format_events(frame))
                .unwrap_or_default(),
            Page::Behavior(frame_index, behavior_index) => self
                .source
                .frames()
                .get(frame_index)
                .and_then(|frame| {
                    let behavior = frame.behaviors.get(behavior_index)?;
                    Some(self.source.format_behavior(frame, behavior))
                })
                .unwrap_or_default(),
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        colors: Colors,
        input: &mut ViewInput,
        commands: &mut Vec<Command>,
    ) {
        self.sidebar(ui, colors);
        self.header(ui, colors, input, commands);
        self.body(ui, colors, input, commands);
    }

    fn sidebar(&mut self, ui: &mut Ui, colors: Colors) {
        let mut next = None;
        egui::Panel::left("project_frames")
            .default_size(size::LIST)
            .size_range(180.0..=520.0)
            .resizable(true)
            .frame(
                egui::Frame::new()
                    .fill(colors.panel)
                    .inner_margin(margin::LIST),
            )
            .show(ui, |ui| {
                widgets::caption(ui, "Sheets", colors);
                let unreadable = self
                    .source
                    .frame_count
                    .saturating_sub(self.source.frames().len());
                if unreadable > 0 {
                    widgets::hint(ui, &format!("{unreadable} unreadable frames"), colors);
                    ui.add_space(space::XS);
                }
                egui::ScrollArea::vertical()
                    .id_salt("mfa_sheets")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let row_size = vec2(ui.available_width(), size::ROW);

                        let globals_detail = match self.source.global_events() {
                            Some(Ok(sheet)) => widgets::count(sheet.events.events.len()),
                            Some(Err(_)) => "unreadable".into(),
                            None => String::new(),
                        };
                        let (_, response) = ui.allocate_exact_size(row_size, Sense::click());
                        let row = Row::new("Global events", globals_detail)
                            .icon(Icon::Events)
                            .dimmed(self.source.global_events().is_none());
                        widgets::paint_row(ui, &response, &row, self.page == Page::Globals, colors);
                        if widgets::activated(ui, &response) {
                            next = Some(Page::Globals);
                        }

                        if !self.source.frames().is_empty() {
                            ui.add_space(space::SM);
                        }
                        for (i, f) in self.source.frames().iter().enumerate() {
                            let label = format!("{}  {}", f.frame.index + 1, f.frame.name);
                            let events = widgets::count(f.frame.events.events.len());
                            let (_, response) = ui.allocate_exact_size(row_size, Sense::click());
                            let row = Row::new(label, events).icon(Icon::Frame);
                            widgets::paint_row(
                                ui,
                                &response,
                                &row,
                                self.page == Page::Frame(i),
                                colors,
                            );
                            if widgets::activated(ui, &response) {
                                next = Some(Page::Frame(i));
                            }
                            for (b_idx, behavior) in f.behaviors.iter().enumerate() {
                                let owner = f
                                    .object(behavior.object)
                                    .map_or("Object", |o| o.name.as_str());
                                let b_label = format!("    {owner} · {}", behavior.name);
                                let b_detail = match &behavior.sheet {
                                    Ok(sheet) => widgets::count(sheet.events.events.len()),
                                    Err(_) => "unreadable".into(),
                                };
                                let (_, response) =
                                    ui.allocate_exact_size(row_size, Sense::click());
                                let row = Row::new(b_label, b_detail).icon(Icon::Events);
                                widgets::paint_row(
                                    ui,
                                    &response,
                                    &row,
                                    self.page == Page::Behavior(i, b_idx),
                                    colors,
                                );
                                if widgets::activated(ui, &response) {
                                    next = Some(Page::Behavior(i, b_idx));
                                }
                            }
                        }
                    });
            });
        if let Some(page) = next
            && page != self.page
        {
            self.page = page;
            self.rebuild_sheet();
        }
    }

    fn header(
        &self,
        ui: &mut Ui,
        colors: Colors,
        input: &mut ViewInput,
        commands: &mut Vec<Command>,
    ) {
        egui::Panel::top(("header", "mfa"))
            .exact_size(size::TOOLBAR)
            .frame(
                egui::Frame::new()
                    .fill(colors.panel)
                    .inner_margin(margin::TOOLBAR),
            )
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let tip = command::COPY.tooltip(ui.ctx());
                    let clicked = ui.button("Copy sheet").on_hover_text(tip).clicked();
                    if clicked || input.take(ViewCommand::Copy) {
                        commands.push(Command::Copy {
                            text: self.copy_text(),
                            what: "event sheet",
                        });
                    }
                    ui.with_layout(
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| match self.page {
                            Page::Globals => {
                                let title = RichText::new("Global events").size(text::TITLE);
                                ui.add(egui::Label::new(title).truncate());
                            }
                            Page::Frame(index) => {
                                let Some(f) = self.source.frames().get(index) else {
                                    return;
                                };
                                let title = RichText::new(&f.frame.name).size(text::TITLE);
                                ui.add(egui::Label::new(title).truncate());
                                let dims = format!("{} × {}", f.frame.width, f.frame.height);
                                widgets::badge(ui, &dims, colors);
                                let objects = widgets::counted(f.objects.len(), "object");
                                widgets::badge(ui, &objects, colors);
                                if !f.behaviors.is_empty() {
                                    let behaviors = widgets::counted(f.behaviors.len(), "behavior");
                                    widgets::badge(ui, &behaviors, colors);
                                }
                            }
                            Page::Behavior(frame_index, behavior_index) => {
                                let Some(f) = self.source.frames().get(frame_index) else {
                                    return;
                                };
                                let Some(b) = f.behaviors.get(behavior_index) else {
                                    return;
                                };
                                let owner =
                                    f.object(b.object).map_or("Object", |o| o.name.as_str());
                                let title = RichText::new(&b.name).size(text::TITLE);
                                ui.add(egui::Label::new(title).truncate());
                                widgets::badge(ui, owner, colors);
                                widgets::badge(ui, &f.frame.name, colors);
                            }
                        },
                    );
                });
            });
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        colors: Colors,
        input: &mut ViewInput,
        commands: &mut Vec<Command>,
    ) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(colors.canvas)
                    .inner_margin(margin::CONTENT),
            )
            .show(ui, |ui| {
                if input.take(ViewCommand::Deselect) {
                    self.selected = None;
                }
                match self.page {
                    Page::Globals => match self.source.global_events() {
                        None => {
                            widgets::empty_state(
                                ui,
                                Icon::Events,
                                "No global events",
                                "This project does not include a global event sheet.",
                                colors,
                            );
                        }
                        Some(Err(err)) => {
                            widgets::empty_state(
                                ui,
                                Icon::Alert,
                                "Unreadable global events",
                                &err.to_string(),
                                colors,
                            );
                        }
                        Some(Ok(sheet_view)) if sheet_view.events.events.is_empty() => {
                            widgets::empty_state(
                                ui,
                                Icon::Events,
                                "No global events",
                                "The global event sheet is empty.",
                                colors,
                            );
                        }
                        Some(Ok(sheet_view)) => {
                            let names = self.source.global_names(sheet_view);
                            let total = sheet_view.events.events.len();
                            show_sheet(
                                ui,
                                self.sheet.as_mut(),
                                &mut self.filter,
                                &mut self.selected,
                                total,
                                colors,
                                input,
                                |ui, (_, index)| {
                                    if let Some(ev) = sheet_view.events.events.get(index)
                                        && ui.button("Copy event").clicked()
                                    {
                                        commands.push(Command::Copy {
                                            text: format_event(&names, ev),
                                            what: "event",
                                        });
                                        ui.close();
                                    }
                                },
                            );
                        }
                    },
                    Page::Frame(index) => {
                        let Some(frame) = self.source.frames().get(index) else {
                            return;
                        };
                        if frame.frame.events.events.is_empty() {
                            widgets::empty_state(
                                ui,
                                Icon::Events,
                                "No events",
                                "This frame has no events.",
                                colors,
                            );
                            return;
                        }
                        let names = self.source.names(frame);
                        let total = frame.frame.events.events.len();
                        show_sheet(
                            ui,
                            self.sheet.as_mut(),
                            &mut self.filter,
                            &mut self.selected,
                            total,
                            colors,
                            input,
                            |ui, (_, index)| {
                                if let Some(ev) = frame.frame.events.events.get(index)
                                    && ui.button("Copy event").clicked()
                                {
                                    commands.push(Command::Copy {
                                        text: format_event(&names, ev),
                                        what: "event",
                                    });
                                    ui.close();
                                }
                            },
                        );
                    }
                    Page::Behavior(frame_index, behavior_index) => {
                        let Some(frame) = self.source.frames().get(frame_index) else {
                            return;
                        };
                        let Some(behavior) = frame.behaviors.get(behavior_index) else {
                            return;
                        };
                        match &behavior.sheet {
                            Err(err) => {
                                widgets::empty_state(
                                    ui,
                                    Icon::Alert,
                                    "Unreadable behavior events",
                                    &err.to_string(),
                                    colors,
                                );
                            }
                            Ok(sheet_view) if sheet_view.events.events.is_empty() => {
                                widgets::empty_state(
                                    ui,
                                    Icon::Events,
                                    "No events",
                                    "This behavior has no events.",
                                    colors,
                                );
                            }
                            Ok(sheet_view) => {
                                let names = self.source.behavior_names(frame, sheet_view);
                                let total = sheet_view.events.events.len();
                                show_sheet(
                                    ui,
                                    self.sheet.as_mut(),
                                    &mut self.filter,
                                    &mut self.selected,
                                    total,
                                    colors,
                                    input,
                                    |ui, (_, index)| {
                                        if let Some(ev) = sheet_view.events.events.get(index)
                                            && ui.button("Copy event").clicked()
                                        {
                                            commands.push(Command::Copy {
                                                text: format_event(&names, ev),
                                                what: "event",
                                            });
                                            ui.close();
                                        }
                                    },
                                );
                            }
                        }
                    }
                }
            });
    }
}

#[allow(clippy::too_many_arguments)]
fn show_sheet(
    ui: &mut Ui,
    sheet: Option<&mut Sheet>,
    filter: &mut String,
    selected: &mut Option<(usize, usize)>,
    total_events: usize,
    colors: Colors,
    input: &mut ViewInput,
    context_menu: impl FnMut(&mut Ui, (usize, usize)),
) {
    let Some(sheet) = sheet else {
        return;
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::MD;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let total = widgets::counted(total_events, "event");
            let label = if filter.is_empty() {
                total
            } else {
                format!("{} of {total}", widgets::count(sheet.event_count()))
            };
            widgets::hint(ui, &label, colors);
            let hint = "Filter by object, action, or text";
            widgets::filter_field(ui, filter, hint, input, colors);
        });
    });
    sheet.set_filter(filter);
    ui.add_space(space::XS);

    if sheet.is_empty() {
        widgets::no_matches(ui, filter, "events", colors);
        return;
    }
    if let Some(chosen) = sheet.show_with(ui, colors, input, *selected, context_menu) {
        *selected = Some(chosen);
    }
    if sheet.filter_was_cleared() {
        filter.clear();
    }
}
