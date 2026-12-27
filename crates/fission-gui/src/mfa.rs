//! Read-only project sheets. Object handles belong to individual frames.
use eframe::egui::{self, Ui};
use fission_mfa::view::SourceProject;

#[derive(Default)]
enum Page {
    #[default]
    Globals,
    Frame(usize),
}

pub struct Reader {
    source: SourceProject,
    page: Page,
    text: String,
}

impl Reader {
    pub fn new(source: SourceProject) -> Self {
        let mut reader = Self {
            source,
            page: Page::Globals,
            text: String::new(),
        };
        if reader.source.view.global_events().is_none() && !reader.source.view.frames().is_empty() {
            reader.page = Page::Frame(0);
        }
        reader.refresh();
        reader
    }
    fn refresh(&mut self) {
        let view = &self.source.view;
        self.text = match self.page {
            Page::Globals => view
                .format_global_events()
                .unwrap_or_else(|| "No global events.".into()),
            Page::Frame(i) => view.format_events(&view.frames()[i]),
        };
    }
    pub fn show(&mut self, ui: &mut Ui) {
        let view = &self.source.view;
        let mut next = None;
        egui::Panel::left("project_frames")
            .default_size(230.0)
            .show(ui, |ui| {
                ui.heading(&self.source.name);
                ui.label(format!("Fusion project · Build {}", self.source.build));
                if self.source.frame_count > view.frames().len() {
                    ui.label(format!(
                        "{} unreadable frames",
                        self.source.frame_count - view.frames().len()
                    ));
                }
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if ui
                        .selectable_label(matches!(self.page, Page::Globals), "Global events")
                        .clicked()
                    {
                        next = Some(Page::Globals);
                    }
                    for (i, f) in view.frames().iter().enumerate() {
                        let label = format!("{}  {}", f.frame.index, f.frame.name);
                        if ui
                            .selectable_label(matches!(self.page,Page::Frame(n) if n==i), label)
                            .clicked()
                        {
                            next = Some(Page::Frame(i));
                        }
                    }
                });
            });
        if let Some(page) = next {
            self.page = page;
            self.refresh();
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if let Page::Frame(i) = self.page {
                    let f = &self.source.view.frames()[i];
                    ui.heading(&f.frame.name);
                    ui.label(format!(
                        "{} × {} · {} objects · {} events",
                        f.frame.width,
                        f.frame.height,
                        f.objects.len(),
                        f.sheet.events.events.len()
                    ));
                }
                if ui.button("Copy sheet").clicked() {
                    ui.ctx().copy_text(self.text.clone());
                }
            });
            ui.separator();
            let id = match self.page {
                Page::Globals => None,
                Page::Frame(i) => Some(i),
            };
            egui::ScrollArea::both().id_salt(id).show(ui, |ui| {
                ui.monospace(&self.text);
            });
        });
    }
}
