// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The application window: toolbar, navigation, status bar, and the open project.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, RichText, Stroke, Ui, vec2};
use fission_core::Project;
use serde::{Deserialize, Serialize};

use crate::audio::Player;
use crate::command::{self, Command, GROUPS, ViewInput};
use crate::cx::{Cx, Usage};
use crate::icons::{self, Icon};
use crate::images::ImageStore;
use crate::jobs::{self, Jobs, Outcome};
use crate::notice::Notices;
use crate::place::{History, Section};
use crate::style::{margin, size, space, text};
use crate::theme::{self, Colors, ThemeKind};
use crate::views::{self, Views};
use crate::widgets::{self, Row};

/// Preferences kept between sessions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    theme: ThemeKind,
    volume: f32,
    sidebar_collapsed: bool,
    /// Most recently opened files, latest first.
    recent: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeKind::System,
            volume: 0.7,
            sidebar_collapsed: false,
            recent: Vec::new(),
        }
    }
}

impl Settings {
    const MAX_RECENT: usize = 8;

    fn remember(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(Self::MAX_RECENT);
    }
}

/// An open compiled game and everything the interface keeps about it.
struct Document {
    project: Arc<Project>,
    /// Name shown in the toolbar.
    title: String,
    status: String,
    usage: Usage,
    images: ImageStore,
    history: History,
    views: Views,
}

impl Document {
    fn new(ctx: &egui::Context, project: Project, path: &Path, took: std::time::Duration) -> Self {
        let project = Arc::new(project);
        let title = project
            .summary()
            .app_name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| jobs::name(path));
        let status = format!("{}  ·  opened in {} ms", path.display(), took.as_millis());
        Self {
            usage: Usage::new(&project),
            images: ImageStore::new(ctx, &project),
            history: History::default(),
            views: Views::default(),
            title,
            status,
            project,
        }
    }
}

enum Workspace {
    Empty,
    Compiled(Box<Document>),
    Source(Box<crate::mfa::Reader>),
}

impl Workspace {
    fn document(&self) -> Option<&Document> {
        match self {
            Self::Compiled(doc) => Some(doc),
            Self::Empty | Self::Source(_) => None,
        }
    }

    fn document_mut(&mut self) -> Option<&mut Document> {
        match self {
            Self::Compiled(doc) => Some(doc),
            Self::Empty | Self::Source(_) => None,
        }
    }
}

enum Modal {
    None,
    Shortcuts,
    BuildReport(String),
}

pub struct App {
    settings: Settings,
    colors: Colors,
    workspace: Workspace,
    /// Request ID and path of the file currently being opened.
    opening: Option<(u64, PathBuf)>,
    jobs: Jobs,
    player: Player,
    notices: Notices,
    building: bool,
    /// Active export count and status label for background saves/bulk exports.
    exporting: (usize, Option<&'static str>),
    modal: Modal,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, path: Option<PathBuf>) -> Self {
        let settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
            .unwrap_or_default();
        let ctx = &cc.egui_ctx;
        let colors = theme::resolve(ctx, settings.theme);
        theme::apply(ctx, colors);

        let mut app = Self {
            player: Player::new(ctx, settings.volume),
            jobs: Jobs::new(ctx),
            settings,
            colors,
            workspace: Workspace::Empty,
            opening: None,
            notices: Notices::default(),
            building: false,
            exporting: (0, None),
            modal: Modal::None,
        };
        if let Some(path) = path {
            app.open(path);
        }
        app
    }

    fn open(&mut self, path: PathBuf) {
        let id = self.jobs.open(path.clone());
        self.opening = Some((id, path));
    }

    /// Takes in the results of background work.
    fn poll(&mut self, ctx: &egui::Context) {
        while let Some(outcome) = self.jobs.poll() {
            match outcome {
                Outcome::Chosen(path) => self.open(path),
                Outcome::Source {
                    id,
                    source,
                    path,
                    took,
                } => {
                    if self
                        .opening
                        .as_ref()
                        .is_none_or(|(open_id, _)| *open_id != id)
                    {
                        continue;
                    }
                    self.opening = None;
                    self.player.close();
                    self.modal = Modal::None;
                    self.settings.remember(&path);
                    let reader = crate::mfa::Reader::new(*source, &path, took);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
                        "{} — Fission",
                        reader.title()
                    )));
                    self.workspace = Workspace::Source(Box::new(reader));
                }
                Outcome::Opened {
                    id,
                    project,
                    path,
                    took,
                } => {
                    // Skip a file that was replaced by another one before it finished.
                    if self
                        .opening
                        .as_ref()
                        .is_none_or(|(open_id, _)| *open_id != id)
                    {
                        continue;
                    }
                    self.opening = None;
                    self.player.close();
                    self.modal = Modal::None;
                    self.settings.remember(&path);
                    let document = Document::new(ctx, *project, &path, took);
                    let title = format!("{} — Fission", document.title);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
                    self.workspace = Workspace::Compiled(Box::new(document));
                }
                Outcome::Built(result) => {
                    self.building = false;
                    match result {
                        Ok(Some((path, notes))) if notes.is_empty() => {
                            self.modal = Modal::BuildReport(format!("Saved {}", path.display()));
                        }
                        Ok(Some((path, notes))) => {
                            self.modal = Modal::BuildReport(format!(
                                "Saved {}\n\n• {}.",
                                path.display(),
                                notes.join(".\n• ")
                            ));
                        }
                        Ok(None) => {}
                        Err(e) => {
                            self.modal =
                                Modal::BuildReport(format!("Couldn't save the project. {e}"));
                        }
                    }
                }
                Outcome::ExportStarted(label) => {
                    self.exporting.0 += 1;
                    self.exporting.1 = Some(label);
                }
                Outcome::Saved(path) => {
                    self.finish_export();
                    self.notices.info(format!("Saved {}", jobs::name(&path)));
                }
                Outcome::Exported(message) => {
                    self.finish_export();
                    self.notices.info(message);
                }
                Outcome::OpenFailed {
                    id,
                    path,
                    error,
                    not_found,
                } => {
                    if self
                        .opening
                        .as_ref()
                        .is_some_and(|(open_id, _)| *open_id == id)
                    {
                        self.opening = None;
                        let hint = if not_found {
                            let removed = self.settings.recent.iter().any(|p| p == &path);
                            self.settings.recent.retain(|p| p != &path);
                            if removed {
                                "The file no longer exists and was removed from Recent."
                            } else {
                                "Check that the file path exists."
                            }
                        } else {
                            "Check that it's a valid Fusion 2.5/2.5+ file and any paired .dat is beside it."
                        };
                        self.notices.error(format!(
                            "Couldn't open {}: {error} {hint}",
                            jobs::name(&path)
                        ));
                    }
                }
                Outcome::Failed(message) => {
                    self.finish_export();
                    self.notices.error(message);
                }
            }
        }
        if let Some(error) = self.player.poll() {
            self.notices.error(error);
        }
        if let Some(document) = self.workspace.document_mut() {
            document.images.poll();
        }
    }

    fn finish_export(&mut self) {
        self.exporting.0 = self.exporting.0.saturating_sub(1);
        if self.exporting.0 == 0 {
            self.exporting.1 = None;
        }
    }

    fn run(&mut self, ctx: &egui::Context, command: Command) {
        match command {
            Command::SaveProject => {
                if !self.building
                    && let Some(doc) = self.workspace.document()
                {
                    self.building = true;
                    self.jobs.save_project(Arc::clone(&doc.project));
                }
            }
            Command::CloseProject => {
                if !matches!(self.workspace, Workspace::Empty) {
                    self.player.close();
                    self.modal = Modal::None;
                    self.workspace = Workspace::Empty;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Title("Fission".into()));
                }
            }
            Command::ToggleSidebar => {
                self.settings.sidebar_collapsed = !self.settings.sidebar_collapsed;
            }
            Command::ChooseFile => self.jobs.choose_file(),
            Command::Open(path) => self.open(path),
            Command::ToggleShortcuts => {
                self.modal = match self.modal {
                    Modal::Shortcuts => Modal::None,
                    Modal::None | Modal::BuildReport(_) => Modal::Shortcuts,
                };
            }
            Command::TogglePlayback => self.player.toggle(),
            Command::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Command::Copy { text, what } => {
                ctx.copy_text(text);
                self.notices.info(format!("Copied {what}"));
            }
            Command::Go(_)
            | Command::Section(_)
            | Command::Back
            | Command::Forward
            | Command::Export(_)
            | Command::PlaySound(_) => self.run_on_document(command),
        }
        ctx.request_repaint();
    }

    fn run_on_document(&mut self, command: Command) {
        let Some(document) = self.workspace.document_mut() else {
            return;
        };
        let history = &mut document.history;
        match command {
            Command::Go(place) => history.go(place),
            Command::Section(section) => {
                let mut place = history.current.clone();
                place.section = section;
                history.go(place);
            }
            Command::Back => history.back(),
            Command::Forward => history.forward(),
            Command::Export(export) => self.jobs.export(&document.project, export),
            Command::PlaySound(index) => self.player.play(&document.project, index),
            _ => {}
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        let colors = self.colors;
        egui::Panel::top("toolbar")
            .exact_size(size::TOOLBAR)
            .frame(self.bar(margin::TOOLBAR))
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.theme_menu(ui);
                    command::SHORTCUTS.button(ui, Icon::Keyboard, commands);
                    if !matches!(self.workspace, Workspace::Empty) {
                        command::CLOSE_PROJECT.button(ui, Icon::Close, commands);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        command::OPEN.button(ui, Icon::Open, commands);
                        if !self.settings.recent.is_empty()
                            && !matches!(self.workspace, Workspace::Empty)
                        {
                            self.recent_menu(ui, commands);
                        }
                        let history = self.workspace.document().map(|d| &d.history);
                        ui.add_enabled_ui(history.is_some_and(History::can_go_back), |ui| {
                            command::BACK.button(ui, Icon::Back, commands);
                        });
                        ui.add_enabled_ui(history.is_some_and(History::can_go_forward), |ui| {
                            command::FORWARD.button(ui, Icon::Forward, commands);
                        });
                        ui.add_space(space::SM);
                        match &self.workspace {
                            Workspace::Empty => {}
                            Workspace::Compiled(document) => {
                                let title = RichText::new(&document.title).size(text::TITLE);
                                ui.add(egui::Label::new(title).truncate());
                                let summary = document.project.summary();
                                let edition = if summary.plus { "2.5+" } else { "2.5" };
                                let build = summary.ccn_header.product_build;
                                widgets::accent_badge(ui, &format!("Fusion {edition}"), colors);
                                widgets::badge(ui, &format!("build {build}"), colors);
                            }
                            Workspace::Source(reader) => {
                                let title = RichText::new(reader.title()).size(text::TITLE);
                                ui.add(egui::Label::new(title).truncate());
                                widgets::accent_badge(ui, "Fusion project", colors);
                                widgets::badge(ui, &format!("build {}", reader.build()), colors);
                            }
                        }
                    });
                });
            });
    }

    fn recent_menu(&self, ui: &mut Ui, commands: &mut Vec<Command>) {
        ui.menu_button("Recent", |ui| {
            for path in &self.settings.recent {
                let label = jobs::name(path);
                if ui
                    .button(&label)
                    .on_hover_text(path.display().to_string())
                    .clicked()
                {
                    commands.push(Command::Open(path.clone()));
                    ui.close();
                }
            }
        });
    }

    fn theme_menu(&mut self, ui: &mut Ui) {
        let button = icons::button(ui, Icon::Theme, "Theme", false);
        egui::Popup::menu(&button).show(|ui| {
            for kind in ThemeKind::ALL {
                let selected = self.settings.theme == kind;
                if ui.selectable_label(selected, kind.label()).clicked() {
                    self.settings.theme = kind;
                    self.colors = theme::resolve(ui.ctx(), kind);
                    theme::apply(ui.ctx(), self.colors);
                }
            }
        });
    }

    /// Frame of the bars and panels around the content.
    fn bar(&self, margin: egui::Margin) -> egui::Frame {
        egui::Frame::new()
            .fill(self.colors.panel)
            .inner_margin(margin)
    }

    fn status_bar(&self, ui: &mut Ui) {
        let busy = self.opening.is_some() || self.building || self.exporting.0 > 0;
        let status = match (&self.opening, &self.workspace) {
            (Some((_, path)), _) => format!("Opening {}…", jobs::name(path)),
            (None, _) if self.building => "Saving project…".to_owned(),
            (None, _) if let Some(label) = self.exporting.1 => label.to_owned(),
            (None, Workspace::Compiled(document)) => document.status.clone(),
            (None, Workspace::Source(reader)) => reader.status().to_owned(),
            (None, Workspace::Empty) => return,
        };
        egui::Panel::bottom("status_bar")
            .exact_size(size::STATUS_BAR)
            .frame(self.bar(margin::STATUS_BAR))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if busy {
                        ui.add(egui::Spinner::new().size(size::SMALL_ICON));
                    }
                    let label = RichText::new(status)
                        .size(text::SMALL)
                        .color(self.colors.muted);
                    ui.add(egui::Label::new(label).truncate());
                });
            });
    }

    fn navigation(&self, ui: &mut Ui, commands: &mut Vec<Command>) {
        let Some(document) = self.workspace.document() else {
            return;
        };
        let current = document.history.current.section;
        let collapsed = self.settings.sidebar_collapsed;
        let width = if collapsed {
            size::SIDEBAR_COLLAPSED
        } else {
            size::SIDEBAR
        };
        egui::Panel::left("navigation")
            .exact_size(width)
            .resizable(false)
            .frame(self.bar(margin::SIDEBAR))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for section in Section::ALL {
                    if let Some(heading) = section.group_heading() {
                        if section != Section::Overview {
                            ui.add_space(space::MD);
                        }
                        if !collapsed {
                            ui.horizontal(|ui| {
                                ui.add_space(space::SM);
                                widgets::caption(ui, heading, self.colors);
                            });
                            ui.add_space(2.0);
                        }
                    }
                    let shortcut = ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        section.key(),
                    ));
                    let count = count_of(&document.project, section).map(widgets::count);
                    if collapsed {
                        let tip = match &count {
                            Some(n) => format!("{} ({n}) · {shortcut}", section.label()),
                            None => format!("{} · {shortcut}", section.label()),
                        };
                        let response = icons::button(ui, section.icon(), &tip, section == current);
                        if widgets::activated(ui, &response) {
                            commands.push(Command::Section(section));
                        }
                    } else {
                        let size = vec2(ui.available_width(), size::CONTROL);
                        let (_, response) = ui.allocate_exact_size(size, egui::Sense::click());
                        let row = Row::new(section.label(), count.unwrap_or_default())
                            .icon(section.icon());
                        widgets::paint_row(ui, &response, &row, section == current, self.colors);
                        let activated = widgets::activated(ui, &response);
                        response.on_hover_text(format!("{} · {shortcut}", section.label()));
                        if activated {
                            commands.push(Command::Section(section));
                        }
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    let (icon, label) = if collapsed {
                        (Icon::Right, "Expand sidebar")
                    } else {
                        (Icon::Back, "Collapse sidebar")
                    };
                    let tip = format!(
                        "{label} · {}",
                        command::TOGGLE_SIDEBAR.shortcut_text(ui.ctx())
                    );
                    if icons::button(ui, icon, &tip, false).clicked() {
                        commands.push(Command::ToggleSidebar);
                    }
                });
            });
    }

    fn content(&mut self, ui: &mut Ui, input: &mut ViewInput, commands: &mut Vec<Command>) {
        let colors = self.colors;
        match &mut self.workspace {
            Workspace::Empty => {
                let frame = egui::Frame::new().fill(colors.canvas);
                egui::CentralPanel::default()
                    .frame(frame)
                    .show(ui, |ui| self.welcome(ui, commands));
            }
            Workspace::Source(reader) => {
                reader.show(ui, colors, input, commands);
            }
            Workspace::Compiled(document) => {
                let mut cx = Cx {
                    building: self.building,
                    exporting: self.exporting.0 > 0,
                    project: &document.project,
                    usage: &document.usage,
                    images: &mut document.images,
                    place: &mut document.history.current,
                    player: &self.player,
                    colors,
                    input,
                    commands,
                };
                document.views.show(ui, &mut cx);
            }
        }
    }

    fn welcome(&self, ui: &mut Ui, commands: &mut Vec<Command>) {
        const WIDTH: f32 = 420.0;
        const MARK: f32 = 52.0;
        let colors = self.colors;
        ui.vertical_centered(|ui| {
            ui.set_max_width(WIDTH);
            ui.add_space(ui.available_height() * 0.24);
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(MARK), egui::Sense::hover());
            icons::paint(ui.painter(), Icon::Logo, rect.center(), MARK, colors.accent);
            ui.add_space(space::SM);
            ui.label(RichText::new("Fission").size(text::HEADING));
            widgets::hint(
                ui,
                "See inside games made with Clickteam Fusion 2.5",
                colors,
            );
            ui.add_space(space::XL);

            let open = egui::Button::new("Open file")
                .fill(theme::mix(
                    colors.panel,
                    colors.accent,
                    if colors.dark { 0.20 } else { 0.28 },
                ))
                .stroke(Stroke::new(1.0, colors.accent.gamma_multiply(0.65)))
                .min_size(vec2(148.0, size::CONTROL + 4.0));
            let shortcut = command::OPEN.shortcut_text(ui.ctx());
            if ui.add(open).on_hover_text(shortcut).clicked() {
                commands.push(Command::ChooseFile);
            }
            ui.add_space(space::XS);
            widgets::hint(ui, "or drop an .exe, .dat, .ccn, or .mfa file here", colors);

            if self.settings.recent.is_empty() {
                return;
            }
            ui.add_space(space::XL);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                widgets::caption(ui, "Recent", colors);
                ui.spacing_mut().item_spacing.y = 2.0;
                for path in &self.settings.recent {
                    let size = vec2(ui.available_width(), size::ROW);
                    let (_, response) = ui.allocate_exact_size(size, egui::Sense::click());
                    let row = Row::new(jobs::name(path), "").icon(Icon::Window);
                    widgets::paint_row(ui, &response, &row, false, colors);
                    if widgets::activated(ui, &response) {
                        commands.push(Command::Open(path.clone()));
                    }
                    response.on_hover_text(path.display().to_string());
                }
            });
        });
    }

    fn show_modal(&mut self, ctx: &egui::Context, commands: &mut Vec<Command>) {
        let colors = self.colors;
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(margin::DIALOG);
        let close = match &self.modal {
            Modal::None => false,
            Modal::Shortcuts => {
                let modal = egui::Modal::new(egui::Id::unique("shortcuts"))
                    .frame(frame)
                    .show(ctx, |ui| {
                        ui.set_width(660.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Keyboard shortcuts").size(text::TITLE));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                icons::small_button(ui, Icon::Close, "Close").clicked()
                            })
                            .inner
                        })
                        .inner
                            | {
                                ui.add_space(space::SM);
                                ui.spacing_mut().item_spacing.x = space::XL * 1.5;
                                ui.columns(2, |columns| {
                                    for (i, (title, actions)) in GROUPS.iter().enumerate() {
                                        shortcut_group(&mut columns[i % 2], title, actions, colors);
                                    }
                                });
                                mouse_tips(ui, colors);
                                let sections = "Ctrl+1 to Ctrl+0 open the first 10 sidebar sections; Ctrl+B opens Chunks.";
                                widgets::hint(ui, sections, colors);
                                false
                            }
                    });
                modal.inner || modal.should_close()
            }
            Modal::BuildReport(report) => {
                let modal = egui::Modal::new(egui::Id::unique("build_report"))
                    .frame(frame)
                    .show(ctx, |ui| {
                        ui.set_width(540.0);
                        ui.heading("Save as project (experimental)");
                        ui.label("Nobody has opened a rebuilt project in the Fusion editor yet.");
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .max_height(ctx.content_rect().height() * 0.5)
                            .show(ui, |ui| {
                                ui.label(report);
                            });
                        ui.horizontal(|ui| {
                            if ui.button("Copy notes").clicked() {
                                commands.push(Command::Copy {
                                    text: report.clone(),
                                    what: "notes",
                                });
                            }
                            ui.button("Close").clicked()
                        })
                        .inner
                    });
                modal.inner || modal.should_close()
            }
        };
        if close {
            self.modal = Modal::None;
        }
    }
}

fn shortcut_group(ui: &mut Ui, title: &str, actions: &[command::Action], colors: Colors) {
    widgets::caption(ui, title, colors);
    ui.spacing_mut().item_spacing.y = 2.0;
    for action in actions {
        ui.horizontal(|ui| {
            ui.label(RichText::new(action.label).size(text::LABEL));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                widgets::badge(ui, &action.shortcut_text(ui.ctx()), colors);
            });
        });
    }
    ui.add_space(space::LG);
}

fn mouse_tips(ui: &mut Ui, colors: Colors) {
    widgets::caption(ui, "Mouse & canvas", colors);
    ui.spacing_mut().item_spacing.y = 2.0;
    for (action, gesture) in [
        (
            "Open object / play sound / inspect frame image",
            "Double-click",
        ),
        ("Cycle overlapping objects on frame canvas", "Click again"),
        ("Jump to object or copy event", "Right-click"),
        ("Pan and zoom canvas or sprite stage", "Drag / Scroll"),
    ] {
        ui.horizontal(|ui| {
            ui.label(RichText::new(action).size(text::LABEL));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                widgets::badge(ui, gesture, colors);
            });
        });
    }
    ui.add_space(space::MD);
}

fn count_of(project: &Project, section: Section) -> Option<usize> {
    Some(match section {
        Section::Overview | Section::References => return None,
        Section::Frames => project.frames().len(),
        Section::Objects => project.objects().len(),
        Section::Globals => project.global_values().len() + project.global_strings().len(),
        Section::Extensions => project.extensions().len(),
        Section::Images => project.image_entries().len(),
        Section::Animations => project
            .objects()
            .iter()
            .filter(|o| {
                matches!(
                    &o.visual,
                    Some(fission_core::ast::ObjectVisual::Active { animations })
                        if crate::sprites::has_multiframe_animation(animations)
                )
            })
            .count(),
        Section::Sounds => project.sound_entries().len(),
        Section::Shaders => project.shaders().len(),
        Section::Chunks => project.package().chunks().len(),
    })
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);

        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(path) = dropped {
            self.open(path);
        }
        let (key_commands, mut input) =
            command::read_keyboard(&ctx, !matches!(self.modal, Modal::None));
        for command in key_commands {
            self.run(&ctx, command);
        }

        let mut commands = Vec::new();
        self.toolbar(ui, &mut commands);
        self.status_bar(ui);
        views::player::show(ui, &mut self.player, self.colors, &mut commands);
        self.navigation(ui, &mut commands);
        self.content(ui, &mut input, &mut commands);
        self.show_modal(&ctx, &mut commands);
        self.notices.show(&ctx, self.colors, size::STATUS_BAR);
        drop_hint(&ctx, self.colors);

        for command in commands {
            self.run(&ctx, command);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.settings.volume = self.player.volume();
        eframe::set_value(storage, eframe::APP_KEY, &self.settings);
    }
}

/// Covers the window while a file is held over it.
fn drop_hint(ctx: &egui::Context, colors: Colors) {
    if ctx.input(|i| i.raw.hovered_files.is_empty()) {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("drop_hint"),
    ));
    let rect = ctx.content_rect();
    painter.rect_filled(rect, 0.0, colors.canvas.gamma_multiply(0.85));
    painter.rect_stroke(
        rect.shrink(space::LG),
        12.0,
        Stroke::new(2.0, colors.accent),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "Drop to open",
        egui::FontId::proportional(text::HEADING),
        colors.text,
    );
}

#[cfg(test)]
impl App {
    pub fn set_project_picker(
        &mut self,
        pick: impl Fn(&Path) -> Option<PathBuf> + Send + Sync + 'static,
    ) {
        self.jobs.project_picker = Arc::new(pick);
    }

    pub const fn has_document(&self) -> bool {
        !matches!(self.workspace, Workspace::Empty)
    }

    /// Whether files, images, and sounds have finished loading.
    pub fn is_settled(&self) -> bool {
        let loading = self
            .workspace
            .document()
            .is_some_and(|d| d.images.is_busy());
        let decoding = self.player.name().is_some() && self.player.clip().is_none();
        self.opening.is_none() && !self.building && self.exporting.0 == 0 && !loading && !decoding
    }

    pub fn project(&self) -> Option<&Arc<Project>> {
        self.workspace.document().map(|d| &d.project)
    }

    pub fn place(&mut self) -> &mut crate::place::Place {
        &mut self
            .workspace
            .document_mut()
            .expect("an open project")
            .history
            .current
    }

    pub fn send(&mut self, ctx: &egui::Context, command: Command) {
        self.run(ctx, command);
    }

    pub const fn player(&mut self) -> &mut Player {
        &mut self.player
    }

    pub fn use_light_theme(&mut self, ctx: &egui::Context) {
        self.colors = theme::resolve(ctx, ThemeKind::Paper);
        theme::apply(ctx, self.colors);
    }
}
