// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! File dialogs and exports, which run on their own thread so the window stays responsive.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use fission_core::Project;
use fission_core::export::{sanitize_file_stem, write_file_atomic};
use fission_core::format::format_frame_events;
use fission_mfa::view::ProjectView;

use crate::command::Export;

/// Finished work.
pub enum Outcome {
    /// The user picked a file to open.
    Chosen(PathBuf),
    Source {
        id: u64,
        source: Box<ProjectView>,
        path: PathBuf,
        took: Duration,
    },
    OpenFailed {
        id: u64,
        path: PathBuf,
        error: String,
    },
    Opened {
        id: u64,
        project: Box<Project>,
        path: PathBuf,
        took: Duration,
    },
    Built(Result<Option<(PathBuf, Vec<String>)>, String>),
    Saved(PathBuf),
    Failed(String),
}

#[cfg(test)]
pub type ProjectPicker = Arc<dyn Fn(&Path) -> Option<PathBuf> + Send + Sync>;

pub struct Jobs {
    ctx: egui::Context,
    sender: Sender<Outcome>,
    receiver: Receiver<Outcome>,
    next_open_id: u64,
    #[cfg(test)]
    pub project_picker: ProjectPicker,
}

impl Jobs {
    pub fn new(ctx: &egui::Context) -> Self {
        let (sender, receiver) = channel();
        Self {
            ctx: ctx.clone(),
            sender,
            receiver,
            next_open_id: 0,
            #[cfg(test)]
            project_picker: Arc::new(choose_project_path),
        }
    }

    pub fn poll(&self) -> Option<Outcome> {
        self.receiver.try_recv().ok()
    }

    /// Runs `job` in the background. It returns nothing when the user cancelled.
    fn run(&self, job: impl FnOnce() -> Option<Outcome> + Send + 'static) {
        let (sender, ctx) = (self.sender.clone(), self.ctx.clone());
        thread::spawn(move || {
            if let Some(outcome) = job() {
                let _ = sender.send(outcome);
                ctx.request_repaint();
            }
        });
    }

    pub fn save_project(&self, project: Arc<Project>) {
        #[cfg(test)]
        let pick = Arc::clone(&self.project_picker);
        self.run(move || {
            #[cfg(test)]
            let path = pick(project.package().container().source_path());
            #[cfg(not(test))]
            let path = choose_project_path(project.package().container().source_path());
            Some(Outcome::Built(
                path.map(|path| {
                    fission_mfa::reconstruct::reconstruct_to_file(&project, &path)
                        .map(|notes| (path, notes))
                        .map_err(|e| e.to_string())
                })
                .transpose(),
            ))
        });
    }

    pub fn choose_file(&self) {
        self.run(|| {
            rfd::FileDialog::new()
                .set_title("Open a Clickteam Fusion file")
                .add_filter("Clickteam Fusion files", &["exe", "dat", "ccn", "mfa"])
                .add_filter("All files", &["*"])
                .pick_file()
                .map(Outcome::Chosen)
        });
    }

    pub fn open(&mut self, path: PathBuf) -> u64 {
        let id = self.next_open_id;
        self.next_open_id += 1;
        self.run(move || {
            let start = Instant::now();
            if ProjectView::matches(&path) {
                return Some(match ProjectView::open(&path) {
                    Ok(source) => Outcome::Source {
                        id,
                        source: Box::new(source),
                        path,
                        took: start.elapsed(),
                    },
                    Err(error) => Outcome::OpenFailed {
                        id,
                        path,
                        error: error.to_string(),
                    },
                });
            }
            Some(match Project::open(&path) {
                Ok(project) => Outcome::Opened {
                    id,
                    project: Box::new(project),
                    path,
                    took: start.elapsed(),
                },
                Err(error) => Outcome::OpenFailed {
                    id,
                    path,
                    error: error.to_string(),
                },
            })
        });
        id
    }

    /// Validates `export`, asks where to put it, encodes the payload, and writes it atomically.
    pub fn export(&self, project: &Arc<Project>, export: Export) {
        let project = Arc::clone(project);
        self.run(move || {
            let prepared = match prepare(&project, export) {
                Ok(prepared) => prepared,
                Err(error) => return Some(Outcome::Failed(format!("Couldn't export: {error}"))),
            };
            let path = rfd::FileDialog::new()
                .set_title("Save as")
                .set_file_name(prepared.file_name())
                .save_file()?;
            let data = match prepared.encode(&project) {
                Ok(data) => data,
                Err(error) => return Some(Outcome::Failed(format!("Couldn't export: {error}"))),
            };
            let protected = project.protected_paths();
            Some(match write_file_atomic(&path, &data, &protected, true) {
                Ok(()) => Outcome::Saved(path),
                Err(error) => Outcome::Failed(format!("Couldn't save {}: {error}", name(&path))),
            })
        });
    }
}

fn choose_project_path(source: &Path) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Save as project (experimental)")
        .add_filter("Fusion project", &["mfa"])
        .set_file_name(name(&source.with_extension("mfa")))
        .save_file()
}

/// Validated export with its suggested filename, encoded only after the user confirms a path.
enum PreparedExport {
    Deferred { file_name: String, export: Export },
    Ready { file_name: String, data: Vec<u8> },
}

impl PreparedExport {
    fn file_name(&self) -> &str {
        match self {
            Self::Deferred { file_name, .. } | Self::Ready { file_name, .. } => file_name,
        }
    }

    fn encode(self, project: &Project) -> Result<Vec<u8>, String> {
        let text = |e: fission_core::error::FissionError| e.to_string();
        match self {
            Self::Ready { data, .. } => Ok(data),
            Self::Deferred { export, .. } => match export {
                Export::Image(index) => {
                    let image = project.decode_image_by_index(index).map_err(text)?;
                    image.to_png_bytes().map_err(text)
                }
                Export::Sound(index) => {
                    let sound = project.decode_sound_by_index(index).map_err(text)?;
                    Ok(sound.data)
                }
                Export::Events(index) => format_frame_events(project, index)
                    .map(String::into_bytes)
                    .ok_or_else(|| "the frame doesn't exist".into()),
                Export::Shader(index) => {
                    let shader = project
                        .shaders()
                        .iter()
                        .find(|s| s.index == index)
                        .ok_or("the shader doesn't exist")?;
                    match (&shader.source, shader.bytecode.first()) {
                        (Some(source), _) => Ok(source.clone().into_bytes()),
                        (None, Some(code)) => Ok(code.clone()),
                        (None, None) => Err("the shader has no code".into()),
                    }
                }
                Export::Chunk(index) => {
                    let chunk = project
                        .package()
                        .chunks()
                        .get(index)
                        .ok_or("the chunk doesn't exist")?;
                    let data = project.package().read_chunk(chunk).map_err(text)?;
                    Ok(data.into_owned())
                }
            },
        }
    }
}

/// Validates the target index and computes the suggested filename before opening the save dialog.
fn prepare(project: &Project, export: Export) -> Result<PreparedExport, String> {
    let text = |e: fission_core::error::FissionError| e.to_string();
    match export {
        Export::Image(index) => {
            let entry = project
                .image_entries()
                .get(index)
                .ok_or("the image doesn't exist")?;
            Ok(PreparedExport::Deferred {
                file_name: format!("image_{:05}.png", entry.handle),
                export,
            })
        }
        Export::Sound(index) => {
            // Extension is detected from the sound's header bytes.
            let sound = project.decode_sound_by_index(index).map_err(text)?;
            let stem = sanitize_file_stem(&sound.name);
            Ok(PreparedExport::Ready {
                file_name: format!("{stem}.{}", sound.extension),
                data: sound.data,
            })
        }
        Export::Events(index) => {
            let frame = project
                .frames()
                .get(index)
                .ok_or("the frame doesn't exist")?;
            let stem = sanitize_file_stem(&frame.name);
            Ok(PreparedExport::Deferred {
                file_name: format!("{index:02}_{stem}.txt"),
                export,
            })
        }
        Export::Shader(index) => {
            let shader = project
                .shaders()
                .iter()
                .find(|s| s.index == index)
                .ok_or("the shader doesn't exist")?;
            let label = shader.label();
            let stem = sanitize_file_stem(label.strip_suffix(".fx").unwrap_or(&label));
            let ext = match (&shader.source, shader.bytecode.first()) {
                (Some(_), _) => "fx",
                (None, Some(_)) => "dxbc",
                (None, None) => return Err("the shader has no code".into()),
            };
            Ok(PreparedExport::Deferred {
                file_name: format!("{stem}.{ext}"),
                export,
            })
        }
        Export::Chunk(index) => {
            let chunk = project
                .package()
                .chunks()
                .get(index)
                .ok_or("the chunk doesn't exist")?;
            let stem = sanitize_file_stem(chunk.name);
            Ok(PreparedExport::Deferred {
                file_name: format!("{index:03}_{:04x}_{stem}.bin", chunk.id),
                export,
            })
        }
    }
}

/// File name of `path`, for messages.
pub fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}
