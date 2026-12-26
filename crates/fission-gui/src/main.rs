mod style;
mod theme;
mod widgets;

use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui::{self, Color32, ColorImage, RichText, Stroke, TextureHandle, TextureOptions};
use fission_core::Project;
use fission_core::ast::ParameterValue;
use fission_core::format::{format_action, format_condition, format_frame_events};
use fission_core::xref::{XrefHit, XrefTarget};

use crate::style::{margin, radius, size, space, text};
use crate::theme::{Colors, ThemeKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavSection {
    Overview,
    Frames,
    Objects,
    Globals,
    Extensions,
    Images,
    Sounds,
    Shaders,
    Xrefs,
    Chunks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum XrefKindUi {
    GlobalValue,
    GlobalString,
    Object,
    Fastloop,
    StringLiteral,
}

impl XrefKindUi {
    const ALL: [Self; 5] = [
        Self::GlobalValue,
        Self::GlobalString,
        Self::Object,
        Self::Fastloop,
        Self::StringLiteral,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::GlobalValue => "Global Value",
            Self::GlobalString => "Global String",
            Self::Object => "Object Handle",
            Self::Fastloop => "Fastloop",
            Self::StringLiteral => "String Literal",
        }
    }
}

struct CachedTexture {
    handle: TextureHandle,
    width: u32,
    height: u32,
    hotspot: (i16, i16),
    action_pt: (i16, i16),
}

struct FissionApp {
    theme_kind: ThemeKind,
    colors: Colors,
    path_input: String,
    status_msg: String,
    error_msg: Option<String>,
    project: Option<Project>,

    section: NavSection,
    selected_frame: usize,
    event_filter: String,
    highlighted_event: Option<usize>,

    object_filter: String,
    selected_object: Option<u16>,

    selected_image: Option<usize>,
    image_cache: HashMap<usize, CachedTexture>,

    selected_sound: Option<usize>,
    selected_shader: Option<usize>,
    selected_chunk: Option<usize>,

    xref_kind: XrefKindUi,
    xref_query: String,
    xref_results: Vec<XrefHit>,
}

impl FissionApp {
    fn new(cc: &eframe::CreationContext<'_>, initial_path: Option<PathBuf>) -> Self {
        let theme_kind = ThemeKind::System;
        let colors = theme::resolve(theme_kind);
        theme::apply(&cc.egui_ctx, colors);

        let mut app = Self {
            theme_kind,
            colors,
            path_input: String::new(),
            status_msg: "Drop a Clickteam Fusion .exe, .dat, or .ccn file to begin".to_string(),
            error_msg: None,
            project: None,
            section: NavSection::Overview,
            selected_frame: 0,
            event_filter: String::new(),
            highlighted_event: None,
            object_filter: String::new(),
            selected_object: None,
            selected_image: None,
            image_cache: HashMap::new(),
            selected_sound: None,
            selected_shader: None,
            selected_chunk: None,
            xref_kind: XrefKindUi::GlobalValue,
            xref_query: "0".to_string(),
            xref_results: Vec::new(),
        };

        if let Some(p) = initial_path {
            app.path_input = p.display().to_string();
            app.open_project_path(&p);
        }

        app
    }

    fn open_project_path(&mut self, path: &std::path::Path) {
        let start = std::time::Instant::now();
        match Project::open(path) {
            Ok(proj) => {
                let s = proj.summary();
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                self.status_msg = format!(
                    "Loaded {} (build {}, {} frames, {} objects, {} images, {} sounds) in {:.1} ms",
                    s.app_name.as_deref().unwrap_or("<unnamed>"),
                    s.ccn_header.product_build,
                    proj.frames().len(),
                    proj.objects().len(),
                    proj.image_entries().len(),
                    proj.sound_entries().len(),
                    ms
                );
                self.error_msg = None;
                self.project = Some(proj);
                self.selected_frame = 0;
                self.selected_object = None;
                self.selected_image = None;
                self.image_cache.clear();
                self.selected_sound = None;
                self.selected_shader = None;
                self.selected_chunk = None;
                self.xref_results.clear();
                self.highlighted_event = None;
                self.section = NavSection::Overview;
            }
            Err(err) => {
                self.error_msg = Some(format!("Failed to open {}: {err}", path.display()));
            }
        }
    }

    fn run_xref_query(&mut self) {
        let Some(ref proj) = self.project else {
            return;
        };
        let target = match self.xref_kind {
            XrefKindUi::GlobalValue => self
                .xref_query
                .trim()
                .parse()
                .ok()
                .map(XrefTarget::GlobalValue),
            XrefKindUi::GlobalString => self
                .xref_query
                .trim()
                .parse()
                .ok()
                .map(XrefTarget::GlobalString),
            XrefKindUi::Object => self.xref_query.trim().parse().ok().map(XrefTarget::Object),
            XrefKindUi::Fastloop => Some(XrefTarget::Fastloop(self.xref_query.clone())),
            XrefKindUi::StringLiteral => Some(XrefTarget::StringContains(self.xref_query.clone())),
        };
        if let Some(t) = target {
            self.xref_results = proj.xrefs().find(&t);
            self.status_msg = format!("Found {} cross-reference(s)", self.xref_results.len());
        } else {
            self.xref_results.clear();
            self.error_msg = Some("Invalid query value for selected xref kind".to_string());
        }
    }

    fn jump_to_xref(&mut self, kind: XrefKindUi, query: String) {
        self.xref_kind = kind;
        self.xref_query = query;
        self.section = NavSection::Xrefs;
        self.run_xref_query();
    }

    fn ensure_image_texture(&mut self, ctx: &egui::Context, idx: usize) {
        if self.image_cache.contains_key(&idx) {
            return;
        }
        let Some(ref proj) = self.project else {
            return;
        };
        if let Ok(decoded) = proj.decode_image_by_index(idx)
            && decoded.width > 0
            && decoded.height > 0
        {
            if self.image_cache.len() > 64 {
                self.image_cache.clear();
            }
            let color_img = ColorImage::from_rgba_unmultiplied(
                [decoded.width as usize, decoded.height as usize],
                &decoded.rgba,
            );
            let handle = ctx.load_texture(
                format!("fission_img_{}", decoded.handle),
                color_img,
                TextureOptions::NEAREST,
            );
            self.image_cache.insert(
                idx,
                CachedTexture {
                    handle,
                    width: decoded.width,
                    height: decoded.height,
                    hotspot: (decoded.hotspot_x, decoded.hotspot_y),
                    action_pt: (decoded.action_x, decoded.action_y),
                },
            );
        }
    }
}

impl eframe::App for FissionApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Handle drag-and-drop files anywhere on the window.
        let dropped: Option<PathBuf> =
            ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(p) = dropped {
            self.path_input = p.display().to_string();
            self.open_project_path(&p);
        }

        let colors = self.colors;

        // Top Toolbar
        egui::Panel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(colors.panel)
                    .inner_margin(margin::TOOLBAR)
                    .stroke(Stroke::new(1.0, colors.border.gamma_multiply(0.5))),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("FISSION")
                            .size(text::BODY)
                            .strong()
                            .color(colors.accent),
                    );
                    ui.add_space(space::SM);

                    let path_edit = ui.add(
                        egui::TextEdit::singleline(&mut self.path_input)
                            .hint_text("Path to Clickteam .exe / .dat / .ccn (or drag & drop)")
                            .desired_width(ui.available_width() - 250.0),
                    );
                    let enter =
                        path_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Open").clicked() || enter {
                        let trimmed = self.path_input.trim().trim_matches('"');
                        if !trimmed.is_empty() {
                            self.open_project_path(&PathBuf::from(trimmed));
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("theme_picker")
                            .selected_text(self.theme_kind.label())
                            .width(108.0)
                            .show_ui(ui, |ui| {
                                for kind in ThemeKind::ALL {
                                    if ui
                                        .selectable_value(&mut self.theme_kind, kind, kind.label())
                                        .changed()
                                    {
                                        self.colors = theme::resolve(self.theme_kind);
                                        theme::apply(&ctx, self.colors);
                                    }
                                }
                            });

                        if let Some(ref proj) = self.project {
                            let s = proj.summary();
                            let tag = format!(
                                "b{}{}",
                                s.ccn_header.product_build,
                                if s.plus { " · 2.5+" } else { "" }
                            );
                            widgets::badge(
                                ui,
                                &tag,
                                theme::mix(colors.panel, colors.accent, 0.22),
                                colors.accent,
                            );
                        }
                    });
                });
            });

        // Bottom Status Bar
        egui::Panel::bottom("status_bar")
            .frame(
                egui::Frame::new()
                    .fill(colors.panel)
                    .inner_margin(margin::STATUS_BAR)
                    .stroke(Stroke::new(1.0, colors.border.gamma_multiply(0.5))),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(ref err) = self.error_msg {
                        ui.label(
                            RichText::new(err)
                                .size(text::SMALL)
                                .color(Color32::from_rgb(239, 120, 120)),
                        );
                    } else {
                        ui.label(
                            RichText::new(&self.status_msg)
                                .size(text::SMALL)
                                .color(colors.muted),
                        );
                    }
                });
            });

        // Left Navigation Rail
        egui::Panel::left("nav_sidebar")
            .exact_size(size::SIDEBAR_WIDTH)
            .frame(
                egui::Frame::new()
                    .fill(colors.panel)
                    .inner_margin(margin::SIDEBAR)
                    .stroke(Stroke::new(1.0, colors.border.gamma_multiply(0.5))),
            )
            .show(ui, |ui| {
                let (fc, oc, gc, ec, ic, sc, shc, chc) = self.project.as_ref().map_or(
                    (None, None, None, None, None, None, None, None),
                    |p| {
                        (
                            Some(p.frames().len()),
                            Some(p.objects().len()),
                            Some(p.global_values().len() + p.global_strings().len()),
                            Some(p.extensions().len()),
                            Some(p.image_entries().len()),
                            Some(p.sound_entries().len()),
                            Some(p.shaders().len()),
                            Some(p.package().chunks().len()),
                        )
                    },
                );

                widgets::caption(ui, "Project", colors);
                ui.add_space(space::XS);
                if widgets::nav_item(
                    ui,
                    "Overview",
                    None,
                    self.section == NavSection::Overview,
                    colors,
                ) {
                    self.section = NavSection::Overview;
                }
                if widgets::nav_item(
                    ui,
                    "Frames & Events",
                    fc,
                    self.section == NavSection::Frames,
                    colors,
                ) {
                    self.section = NavSection::Frames;
                }
                if widgets::nav_item(
                    ui,
                    "Objects",
                    oc,
                    self.section == NavSection::Objects,
                    colors,
                ) {
                    self.section = NavSection::Objects;
                }
                if widgets::nav_item(
                    ui,
                    "Globals",
                    gc,
                    self.section == NavSection::Globals,
                    colors,
                ) {
                    self.section = NavSection::Globals;
                }
                if widgets::nav_item(
                    ui,
                    "Extensions",
                    ec,
                    self.section == NavSection::Extensions,
                    colors,
                ) {
                    self.section = NavSection::Extensions;
                }

                ui.add_space(space::MD);
                widgets::caption(ui, "Assets", colors);
                ui.add_space(space::XS);
                if widgets::nav_item(ui, "Images", ic, self.section == NavSection::Images, colors) {
                    self.section = NavSection::Images;
                }
                if widgets::nav_item(ui, "Sounds", sc, self.section == NavSection::Sounds, colors) {
                    self.section = NavSection::Sounds;
                }
                if widgets::nav_item(
                    ui,
                    "Shaders",
                    shc,
                    self.section == NavSection::Shaders,
                    colors,
                ) {
                    self.section = NavSection::Shaders;
                }

                ui.add_space(space::MD);
                widgets::caption(ui, "Analysis", colors);
                ui.add_space(space::XS);
                if widgets::nav_item(
                    ui,
                    "Cross-References",
                    None,
                    self.section == NavSection::Xrefs,
                    colors,
                ) {
                    self.section = NavSection::Xrefs;
                }
                if widgets::nav_item(
                    ui,
                    "Raw Chunks",
                    chc,
                    self.section == NavSection::Chunks,
                    colors,
                ) {
                    self.section = NavSection::Chunks;
                }
            });

        // Main Workspace Canvas
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(colors.canvas)
                    .inner_margin(margin::CONTENT),
            )
            .show(ui, |ui| {
                if self.project.is_none() {
                    self.render_empty_state(ui);
                    return;
                }

                match self.section {
                    NavSection::Overview => self.render_overview(ui),
                    NavSection::Frames => self.render_frames(ui),
                    NavSection::Objects => self.render_objects(ui),
                    NavSection::Globals => self.render_globals(ui),
                    NavSection::Extensions => self.render_extensions(ui),
                    NavSection::Images => self.render_images(ui, &ctx),
                    NavSection::Sounds => self.render_sounds(ui),
                    NavSection::Shaders => self.render_shaders(ui),
                    NavSection::Xrefs => self.render_xrefs(ui),
                    NavSection::Chunks => self.render_chunks(ui),
                }
            });
    }
}

impl FissionApp {
    fn render_empty_state(&self, ui: &mut egui::Ui) {
        let colors = self.colors;
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.28);
            ui.label(
                RichText::new("Fission")
                    .size(28.0)
                    .strong()
                    .color(colors.text),
            );
            ui.add_space(space::XS);
            ui.label(
                RichText::new("Clean-room Clickteam Fusion 2.5 / 2.5+ Inspector & Event Decompiler")
                    .size(text::BODY)
                    .color(colors.muted),
            );
            ui.add_space(space::LG);
            ui.label(
                RichText::new("Drag & drop a .exe, .dat, or .ccn file here — or paste a path in the toolbar above.")
                    .size(text::LABEL)
                    .color(colors.muted),
            );
        });
    }

    fn render_overview(&self, ui: &mut egui::Ui) {
        let colors = self.colors;
        let Some(ref proj) = self.project else { return };
        let s = proj.summary();
        let total_events: usize = proj.frames().iter().map(|f| f.events.events.len()).sum();

        egui::ScrollArea::vertical().show(ui, |ui| {
            widgets::section(ui, "Application", colors, |ui| {
                egui::Grid::new("app_grid")
                    .num_columns(2)
                    .spacing([24.0, 6.0])
                    .show(ui, |ui| {
                        kv(
                            ui,
                            "App Name",
                            s.app_name.as_deref().unwrap_or("<unnamed>"),
                            colors,
                        );
                        kv(ui, "Author", s.author.as_deref().unwrap_or("-"), colors);
                        kv(
                            ui,
                            "Copyright",
                            s.copyright.as_deref().unwrap_or("-"),
                            colors,
                        );
                        kv(
                            ui,
                            "Editor File",
                            s.editor_filename.as_deref().unwrap_or("-"),
                            colors,
                        );
                        kv(ui, "Source Path", &s.source_path, colors);
                        kv(
                            ui,
                            "Runtime",
                            &format!(
                                "{} · build {} · product_ver {} · 2.5+={} · unicode={}",
                                s.ccn_header.magic,
                                s.ccn_header.product_build,
                                s.ccn_header.product_version,
                                s.plus,
                                s.ccn_header.unicode
                            ),
                            colors,
                        );
                        if let Some(hdr) = proj.app_header() {
                            kv(
                                ui,
                                "Window",
                                &format!(
                                    "{}×{} @ {} FPS (D3D{})",
                                    hdr.window_width,
                                    hdr.window_height,
                                    hdr.frame_rate,
                                    hdr.d3d_version
                                ),
                                colors,
                            );
                        }
                    });
            });

            widgets::section(ui, "Inventory", colors, |ui| {
                egui::Grid::new("inv_grid")
                    .num_columns(4)
                    .spacing([24.0, 8.0])
                    .show(ui, |ui| {
                        stat_cell(ui, "Frames", proj.frames().len(), colors);
                        stat_cell(ui, "Events", total_events, colors);
                        stat_cell(ui, "Objects", proj.objects().len(), colors);
                        stat_cell(ui, "Fastloops", proj.xrefs().fastloop_names().len(), colors);
                        ui.end_row();
                        stat_cell(ui, "Images (lazy)", proj.image_entries().len(), colors);
                        stat_cell(ui, "Sounds (lazy)", proj.sound_entries().len(), colors);
                        stat_cell(ui, "Shaders", proj.shaders().len(), colors);
                        stat_cell(
                            ui,
                            "PackData Files",
                            proj.package().packed_files().len(),
                            colors,
                        );
                        ui.end_row();
                    });
            });

            if !proj.package().packed_files().is_empty() {
                widgets::section(ui, "Packed Native Binaries (PackData)", colors, |ui| {
                    for entry in proj.package().packed_files() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&entry.name).monospace().size(text::MONO));
                            ui.label(
                                RichText::new(format!(
                                    "{} KB{}",
                                    entry.raw_size / 1024,
                                    if entry.compressed { " (zlib)" } else { "" }
                                ))
                                .size(text::SMALL)
                                .color(colors.muted),
                            );
                        });
                    }
                });
            }
        });
    }

    fn render_frames(&mut self, ui: &mut egui::Ui) {
        let colors = self.colors;
        let Some(ref proj) = self.project else { return };

        ui.columns(2, |cols| {
            // Left: frame selector
            cols[0].set_max_width(290.0);
            widgets::caption(&mut cols[0], "Frames", colors);
            cols[0].add_space(space::XS);
            egui::ScrollArea::vertical()
                .id_salt("frame_list")
                .show(&mut cols[0], |ui| {
                    for f in proj.frames() {
                        let active = self.selected_frame == f.index;
                        let label = format!("{:02}  {}", f.index, f.name);
                        if widgets::nav_item(
                            ui,
                            &label,
                            Some(f.events.events.len()),
                            active,
                            colors,
                        ) {
                            self.selected_frame = f.index;
                            self.highlighted_event = None;
                        }
                    }
                });

            // Right: searchable Event Sheet
            let right = &mut cols[1];
            let Some(frame) = proj.frames().get(self.selected_frame) else {
                return;
            };
            right.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Frame {}: {}", frame.index, frame.name))
                        .size(text::HEADING)
                        .strong(),
                );
                ui.add_space(space::SM);
                widgets::badge(
                    ui,
                    &format!(
                        "{}×{} · {} events",
                        frame.width,
                        frame.height,
                        frame.events.events.len()
                    ),
                    colors.raised,
                    colors.muted,
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Copy Text").clicked()
                        && let Some(full) = format_frame_events(proj, frame.index)
                    {
                        ui.ctx().copy_text(full);
                    }
                });
            });
            right.add_space(space::XS);
            right.add(
                egui::TextEdit::singleline(&mut self.event_filter)
                    .hint_text("Filter events (object, string, action, loop...)")
                    .desired_width(right.available_width()),
            );
            right.add_space(space::SM);

            let filter = self.event_filter.to_ascii_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("event_sheet")
                .show(right, |ui| {
                    let mut indent: usize = 0;
                    for ev in &frame.events.events {
                        if let Some(first) = ev.conditions.first()
                            && first.object_type == -1
                        {
                            if first.num == -10 {
                                let gname = first
                                    .parameters
                                    .first()
                                    .and_then(|p| match &p.value {
                                        ParameterValue::Group { name, id, .. } => {
                                            Some(if name.is_empty() {
                                                format!("Group #{id}")
                                            } else {
                                                name.clone()
                                            })
                                        }
                                        _ => None,
                                    })
                                    .unwrap_or_else(|| "Group".to_string());
                                if filter.is_empty() || gname.to_ascii_lowercase().contains(&filter)
                                {
                                    ui.add_space(space::XS);
                                    ui.label(
                                        RichText::new(format!("{}▸ {gname}", "  ".repeat(indent)))
                                            .strong()
                                            .color(colors.group_color),
                                    );
                                }
                                indent = indent.saturating_add(1);
                                continue;
                            }
                            if first.num == -11 {
                                indent = indent.saturating_sub(1);
                                continue;
                            }
                        }

                        let conds: Vec<String> = ev
                            .conditions
                            .iter()
                            .map(|c| format_condition(proj, c))
                            .collect();
                        let acts: Vec<String> =
                            ev.actions.iter().map(|a| format_action(proj, a)).collect();

                        if !filter.is_empty()
                            && !conds
                                .iter()
                                .any(|s| s.to_ascii_lowercase().contains(&filter))
                            && !acts
                                .iter()
                                .any(|s| s.to_ascii_lowercase().contains(&filter))
                        {
                            continue;
                        }

                        let is_hl = self.highlighted_event == Some(ev.index);
                        let card_fill = if is_hl {
                            theme::mix(colors.panel, colors.accent, 0.20)
                        } else {
                            theme::mix(colors.panel, colors.canvas, 0.45)
                        };
                        let stroke = if is_hl {
                            Stroke::new(1.5, colors.accent)
                        } else {
                            Stroke::new(1.0, colors.border.gamma_multiply(0.4))
                        };

                        ui.horizontal(|ui| {
                            let pad = (indent + usize::from(ev.is_child())) as f32 * 14.0;
                            if pad > 0.0 {
                                ui.add_space(pad);
                            }
                            egui::Frame::new()
                                .fill(card_fill)
                                .stroke(stroke)
                                .corner_radius(radius::CONTROL)
                                .inner_margin(egui::Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(format!("#{}", ev.index))
                                            .monospace()
                                            .size(text::CAPTION)
                                            .color(colors.muted),
                                    );
                                    for c in &conds {
                                        ui.label(
                                            RichText::new(format!("IF  {c}"))
                                                .monospace()
                                                .size(text::MONO)
                                                .color(colors.cond_color),
                                        );
                                    }
                                    for a in &acts {
                                        ui.label(
                                            RichText::new(format!("DO  {a}"))
                                                .monospace()
                                                .size(text::MONO)
                                                .color(colors.act_color),
                                        );
                                    }
                                });
                        });
                        ui.add_space(3.0);
                    }
                });
        });
    }

    fn render_objects(&mut self, ui: &mut egui::Ui) {
        let colors = self.colors;
        let mut jump_obj: Option<u16> = None;

        if let Some(ref proj) = self.project {
            ui.add(
                egui::TextEdit::singleline(&mut self.object_filter)
                    .hint_text("Filter objects by name or type...")
                    .desired_width(360.0),
            );
            ui.add_space(space::SM);
            let needle = self.object_filter.to_ascii_lowercase();

            ui.columns(2, |cols| {
                egui::ScrollArea::vertical()
                    .id_salt("obj_list")
                    .show(&mut cols[0], |ui| {
                        for o in proj.objects() {
                            if !needle.is_empty()
                                && !o.name.to_ascii_lowercase().contains(&needle)
                                && !o.type_name.to_ascii_lowercase().contains(&needle)
                            {
                                continue;
                            }
                            let active = self.selected_object == Some(o.handle);
                            let label = format!("#{:<4} {} ({})", o.handle, o.name, o.type_name);
                            if widgets::nav_item(ui, &label, None, active, colors) {
                                self.selected_object = Some(o.handle);
                            }
                        }
                    });

                if let Some(h) = self.selected_object
                    && let Some(obj) = proj.object_by_handle(h)
                {
                    egui::ScrollArea::vertical()
                        .id_salt("obj_detail")
                        .show(&mut cols[1], |ui| {
                            widgets::section(ui, &obj.name, colors, |ui| {
                                ui.horizontal(|ui| {
                                    widgets::badge(
                                        ui,
                                        &obj.type_name,
                                        colors.raised,
                                        colors.accent,
                                    );
                                    widgets::badge(
                                        ui,
                                        &format!("handle {}", obj.handle),
                                        colors.raised,
                                        colors.muted,
                                    );
                                    if ui.button("Find Xrefs").clicked() {
                                        jump_obj = Some(obj.handle);
                                    }
                                });
                                ui.add_space(space::SM);
                                if let Some(c) = obj.counter_initial {
                                    ui.label(format!("Initial Counter: {c}"));
                                }
                                if !obj.qualifiers.is_empty() {
                                    ui.label(format!("Qualifiers: {:?}", obj.qualifiers));
                                }
                                if !obj.alterable_values.is_empty() {
                                    ui.add_space(space::XS);
                                    widgets::caption(ui, "Alterable Values", colors);
                                    for av in &obj.alterable_values {
                                        ui.label(
                                            RichText::new(format!(
                                                "  [{}] = {:?}",
                                                av.index, av.initial
                                            ))
                                            .monospace()
                                            .size(text::MONO),
                                        );
                                    }
                                }
                                if !obj.alterable_strings.is_empty() {
                                    ui.add_space(space::XS);
                                    widgets::caption(ui, "Alterable Strings", colors);
                                    for s in &obj.alterable_strings {
                                        ui.label(
                                            RichText::new(format!(
                                                "  [{}] = {:?}",
                                                s.index, s.initial
                                            ))
                                            .monospace()
                                            .size(text::MONO),
                                        );
                                    }
                                }
                                if !obj.initial_paragraphs.is_empty() {
                                    ui.add_space(space::XS);
                                    widgets::caption(ui, "Initial Paragraphs", colors);
                                    for (i, p) in obj.initial_paragraphs.iter().enumerate() {
                                        ui.label(
                                            RichText::new(format!("  [{i}] {p:?}"))
                                                .monospace()
                                                .size(text::MONO),
                                        );
                                    }
                                }
                            });
                        });
                }
            });
        }

        if let Some(h) = jump_obj {
            self.jump_to_xref(XrefKindUi::Object, h.to_string());
        }
    }

    fn render_globals(&mut self, ui: &mut egui::Ui) {
        let colors = self.colors;
        let mut jump: Option<(XrefKindUi, String)> = None;

        if let Some(ref proj) = self.project {
            egui::ScrollArea::vertical().show(ui, |ui| {
                widgets::section(ui, "Global Values", colors, |ui| {
                    for gv in proj.global_values() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "[{:>3}] {:<28} = {:?}",
                                    gv.index,
                                    gv.name.as_deref().unwrap_or("<unnamed>"),
                                    gv.value
                                ))
                                .monospace()
                                .size(text::MONO),
                            );
                            if ui.small_button("Xrefs").clicked() {
                                jump = Some((XrefKindUi::GlobalValue, gv.index.to_string()));
                            }
                        });
                    }
                });

                widgets::section(ui, "Global Strings", colors, |ui| {
                    for gs in proj.global_strings() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "[{:>3}] {:<28} = {:?}",
                                    gs.index,
                                    gs.name.as_deref().unwrap_or("<unnamed>"),
                                    gs.value
                                ))
                                .monospace()
                                .size(text::MONO),
                            );
                            if ui.small_button("Xrefs").clicked() {
                                jump = Some((XrefKindUi::GlobalString, gs.index.to_string()));
                            }
                        });
                    }
                });
            });
        }

        if let Some((kind, q)) = jump {
            self.jump_to_xref(kind, q);
        }
    }

    fn render_extensions(&self, ui: &mut egui::Ui) {
        let colors = self.colors;
        let Some(ref proj) = self.project else { return };
        let schemas = proj.ace_db().extension_schemas();

        egui::ScrollArea::vertical().show(ui, |ui| {
            widgets::section(ui, "Referenced Extensions (.mfx)", colors, |ui| {
                for ext in proj.extensions() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&ext.name).strong().monospace());
                        widgets::badge(
                            ui,
                            &format!("ObjectType {}", ext.object_type),
                            colors.raised,
                            colors.muted,
                        );
                        if let Some(schema) = schemas.get(&ext.object_type) {
                            widgets::badge(
                                ui,
                                &format!(
                                    "ACE extracted (C:{} A:{} E:{})",
                                    schema.conditions.len() / 2,
                                    schema.actions.len(),
                                    schema.expressions.len()
                                ),
                                theme::mix(colors.panel, colors.accent, 0.24),
                                colors.accent,
                            );
                        }
                    });
                }
            });
        });
    }

    fn render_images(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let colors = self.colors;
        let total = self.project.as_ref().map_or(0, |p| p.image_entries().len());
        if total == 0 {
            ui.label("No ImageBank found in this project.");
            return;
        }

        let mut clicked_idx: Option<usize> = None;
        let mut export_idx: Option<usize> = None;

        ui.columns(2, |cols| {
            cols[0].set_max_width(280.0);
            widgets::caption(&mut cols[0], &format!("Images ({total})"), colors);
            cols[0].add_space(space::XS);
            if let Some(ref proj) = self.project {
                egui::ScrollArea::vertical().id_salt("img_list").show_rows(
                    &mut cols[0],
                    32.0,
                    total,
                    |ui, row_range| {
                        for idx in row_range {
                            let e = &proj.image_entries()[idx];
                            let dims = match (e.width, e.height) {
                                (Some(w), Some(h)) => format!(" ({w}×{h})"),
                                _ => String::new(),
                            };
                            let label = format!("#{:<5}{dims}", e.handle);
                            if widgets::nav_item(
                                ui,
                                &label,
                                None,
                                self.selected_image == Some(idx),
                                colors,
                            ) {
                                clicked_idx = Some(idx);
                            }
                        }
                    },
                );
            }

            let right = &mut cols[1];
            if let Some(idx) = self.selected_image {
                if let Some(tex) = self.image_cache.get(&idx) {
                    right.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Image {}×{}", tex.width, tex.height))
                                .size(text::HEADING)
                                .strong(),
                        );
                        widgets::badge(
                            ui,
                            &format!(
                                "hotspot ({}, {}) · action ({}, {})",
                                tex.hotspot.0, tex.hotspot.1, tex.action_pt.0, tex.action_pt.1
                            ),
                            colors.raised,
                            colors.muted,
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Export PNG").clicked() {
                                export_idx = Some(idx);
                            }
                        });
                    });
                    right.add_space(space::SM);

                    let avail = right.available_size();
                    let (rect, _) = right.allocate_exact_size(avail, egui::Sense::hover());
                    widgets::paint_checkerboard(right, rect, colors.dark);

                    let scale = (rect.width() / tex.width as f32)
                        .min(rect.height() / tex.height as f32)
                        .min(4.0);
                    let img_size = egui::vec2(tex.width as f32 * scale, tex.height as f32 * scale);
                    let img_rect = egui::Rect::from_center_size(rect.center(), img_size);
                    right.painter().image(
                        tex.handle.id(),
                        img_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    right.label("Decoding sprite...");
                }
            } else {
                right.label(
                    RichText::new("Select an image from the list to decode and preview on demand.")
                        .color(colors.muted),
                );
            }
        });

        if let Some(idx) = clicked_idx {
            self.selected_image = Some(idx);
            self.ensure_image_texture(ctx, idx);
        }
        if let Some(idx) = export_idx
            && let Some(ref proj) = self.project
            && let Ok(img) = proj.decode_image_by_index(idx)
            && let Ok(png) = img.to_png_bytes()
        {
            let out = format!("fission_image_{:05}.png", img.handle);
            match std::fs::write(&out, png) {
                Ok(()) => self.status_msg = format!("Exported {out}"),
                Err(e) => self.error_msg = Some(format!("Export failed: {e}")),
            }
        }
    }

    fn render_sounds(&mut self, ui: &mut egui::Ui) {
        let mut export_idx: Option<usize> = None;

        if let Some(ref proj) = self.project {
            let entries = proj.sound_entries();
            if entries.is_empty() {
                ui.label("No SoundBank found in this project.");
                return;
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for e in entries {
                    ui.horizontal(|ui| {
                        let active = self.selected_sound == Some(e.index);
                        if ui
                            .selectable_label(
                                active,
                                RichText::new(format!(
                                    "Sound #{:<4}  {:>8} KB (raw)",
                                    e.handle,
                                    e.raw_size / 1024
                                ))
                                .monospace(),
                            )
                            .clicked()
                        {
                            self.selected_sound = Some(e.index);
                        }
                        if ui.small_button("Export").clicked() {
                            export_idx = Some(e.index);
                        }
                    });
                }
            });
        }

        if let Some(idx) = export_idx
            && let Some(ref proj) = self.project
            && let Ok(snd) = proj.decode_sound_by_index(idx)
        {
            let safe: String = snd
                .name
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || matches!(c, '-' | '_') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let out = format!("fission_sound_{:04}_{safe}.{}", snd.handle, snd.extension);
            match std::fs::write(&out, snd.data) {
                Ok(()) => self.status_msg = format!("Exported {out}"),
                Err(e) => self.error_msg = Some(format!("Export failed: {e}")),
            }
        }
    }

    fn render_shaders(&mut self, ui: &mut egui::Ui) {
        let colors = self.colors;
        let Some(ref proj) = self.project else { return };
        if proj.shaders().is_empty() {
            ui.label("No shaders found in this project.");
            return;
        }
        ui.columns(2, |cols| {
            cols[0].set_max_width(260.0);
            egui::ScrollArea::vertical()
                .id_salt("shader_list")
                .show(&mut cols[0], |ui| {
                    for sh in proj.shaders() {
                        if widgets::nav_item(
                            ui,
                            &sh.name,
                            Some(sh.parameters.len()),
                            self.selected_shader == Some(sh.index),
                            colors,
                        ) {
                            self.selected_shader = Some(sh.index);
                        }
                    }
                });
            if let Some(idx) = self.selected_shader
                && let Some(sh) = proj.shaders().get(idx)
            {
                egui::ScrollArea::vertical()
                    .id_salt("shader_code")
                    .show(&mut cols[1], |ui| {
                        widgets::section(ui, &sh.name, colors, |ui| {
                            ui.label(
                                RichText::new(sh.source.as_deref().unwrap_or_default())
                                    .monospace()
                                    .size(text::MONO),
                            );
                        });
                    });
            }
        });
    }

    fn render_xrefs(&mut self, ui: &mut egui::Ui) {
        let colors = self.colors;
        let mut run_now = false;

        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("xref_kind")
                .selected_text(self.xref_kind.label())
                .show_ui(ui, |ui| {
                    for k in XrefKindUi::ALL {
                        ui.selectable_value(&mut self.xref_kind, k, k.label());
                    }
                });
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.xref_query)
                    .hint_text("Index, handle, loop name, or text...")
                    .desired_width(260.0),
            );
            if ui.button("Search Xrefs").clicked()
                || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                run_now = true;
            }
        });
        if run_now {
            self.run_xref_query();
        }
        ui.add_space(space::SM);

        let mut jump: Option<(usize, usize)> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for h in &self.xref_results {
                egui::Frame::new()
                    .fill(theme::mix(colors.panel, colors.canvas, 0.45))
                    .stroke(Stroke::new(1.0, colors.border.gamma_multiply(0.4)))
                    .corner_radius(radius::CONTROL)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Frame {} ({})  ·  Event #{}",
                                    h.frame_index, h.frame_name, h.event_index
                                ))
                                .strong(),
                            );
                            widgets::badge(
                                ui,
                                &format!("{:?}", h.role),
                                colors.raised,
                                colors.accent,
                            );
                            ui.label(
                                RichText::new(&h.detail)
                                    .size(text::SMALL)
                                    .color(colors.muted),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("Jump").clicked() {
                                        jump = Some((h.frame_index, h.event_index));
                                    }
                                },
                            );
                        });
                    });
                ui.add_space(3.0);
            }
        });

        if let Some((fi, ei)) = jump {
            self.selected_frame = fi;
            self.highlighted_event = Some(ei);
            self.event_filter.clear();
            self.section = NavSection::Frames;
        }
    }

    fn render_chunks(&mut self, ui: &mut egui::Ui) {
        let colors = self.colors;
        let Some(ref proj) = self.project else { return };

        ui.columns(2, |cols| {
            cols[0].set_max_width(300.0);
            egui::ScrollArea::vertical().id_salt("chunk_list").show(&mut cols[0], |ui| {
                for ch in proj.package().chunks() {
                    let label = format!("{:03}  {:#06x}  {}", ch.index, ch.id, ch.name);
                    if widgets::nav_item(ui, &label, None, self.selected_chunk == Some(ch.index), colors) {
                        self.selected_chunk = Some(ch.index);
                    }
                }
            });

            if let Some(idx) = self.selected_chunk
                && let Some(ch) = proj.package().chunks().get(idx)
            {
                egui::ScrollArea::vertical().id_salt("chunk_hex").show(&mut cols[1], |ui| {
                    widgets::section(ui, &format!("Chunk {:#06x} ({})", ch.id, ch.name), colors, |ui| {
                        ui.label(format!(
                            "flag={} · offset={:#x} · raw_size={} bytes",
                            ch.flag, ch.header_offset, ch.raw_size
                        ));
                        ui.add_space(space::XS);
                        if ch.raw_size > 16 * 1024 * 1024 {
                            ui.label(
                                RichText::new("Large bank chunk (>16 MB) — inspect via Images/Sounds tabs.")
                                    .color(colors.muted),
                            );
                        } else if let Ok(data) = proj.package().read_chunk(ch) {
                            let preview = &data[..data.len().min(512)];
                            let mut dump = String::new();
                            for (row, line) in preview.chunks(16).enumerate() {
                                use std::fmt::Write;
                                let _ = write!(dump, "{:04x}  ", row * 16);
                                for b in line {
                                    let _ = write!(dump, "{b:02x} ");
                                }
                                for _ in line.len()..16 {
                                    dump.push_str("   ");
                                }
                                dump.push(' ');
                                for &b in line {
                                    dump.push(if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' });
                                }
                                dump.push('\n');
                            }
                            ui.label(RichText::new(dump).monospace().size(text::MONO));
                        }
                    });
                });
            }
        });
    }
}

fn kv(ui: &mut egui::Ui, key: &str, value: &str, colors: Colors) {
    ui.label(RichText::new(key).size(text::LABEL).color(colors.muted));
    ui.label(RichText::new(value).size(text::LABEL).color(colors.text));
    ui.end_row();
}

fn stat_cell(ui: &mut egui::Ui, label: &str, value: usize, colors: Colors) {
    ui.vertical(|ui| {
        ui.label(
            RichText::new(value.to_string())
                .size(text::HEADING)
                .strong()
                .color(colors.text),
        );
        ui.label(RichText::new(label).size(text::SMALL).color(colors.muted));
    });
}

fn main() -> eframe::Result {
    let initial_path = std::env::args_os().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Fission — Clickteam Fusion Inspector")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([900.0, 560.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Fission",
        options,
        Box::new(move |cc| Ok(Box::new(FissionApp::new(cc, initial_path)))),
    )
}
