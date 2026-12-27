//! File dialogs and exports, which run on their own thread so the window stays responsive.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use fission_core::Project;
use fission_core::format::format_frame_events;
use fission_mfa::view::SourceProject;

use crate::command::Export;

/// Finished work.
pub enum Outcome {
    /// The user picked a file to open.
    Chosen(PathBuf),
    Source(PathBuf, Box<SourceProject>),
    OpenFailed(PathBuf, String),
    Opened {
        project: Box<Project>,
        path: PathBuf,
        took: Duration,
    },
    Built(Result<Option<(PathBuf, Vec<String>)>, String>),
    Saved(PathBuf),
    Failed(String),
}

pub type ProjectPicker = Arc<dyn Fn(&Path) -> Option<PathBuf> + Send + Sync>;

pub struct Jobs {
    ctx: egui::Context,
    sender: Sender<Outcome>,
    receiver: Receiver<Outcome>,
    pub project_picker: ProjectPicker,
}

impl Jobs {
    pub fn new(ctx: &egui::Context) -> Self {
        let (sender, receiver) = channel();
        Self {
            ctx: ctx.clone(),
            sender,
            receiver,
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
        let pick = Arc::clone(&self.project_picker);
        self.run(move || {
            let path = pick(project.package().container().source_path());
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

    pub fn open(&self, path: PathBuf) {
        self.run(move || {
            if SourceProject::matches(&path) {
                return Some(match SourceProject::open(&path) {
                    Ok(source) => Outcome::Source(path, Box::new(source)),
                    Err(error) => Outcome::OpenFailed(path, error.to_string()),
                });
            }
            let start = Instant::now();
            Some(match Project::open(&path) {
                Ok(project) => Outcome::Opened {
                    project: Box::new(project),
                    path,
                    took: start.elapsed(),
                },
                Err(error) => Outcome::OpenFailed(path, error.to_string()),
            })
        });
    }

    /// Encodes `export`, asks where to put it, and saves it there.
    pub fn export(&self, project: &Arc<Project>, export: Export) {
        let project = Arc::clone(project);
        self.run(move || {
            let (file_name, data) = match encode(&project, export) {
                Ok(encoded) => encoded,
                Err(error) => return Some(Outcome::Failed(format!("Couldn't export: {error}"))),
            };
            let path = rfd::FileDialog::new()
                .set_title("Save as")
                .set_file_name(file_name)
                .save_file()?;
            Some(match std::fs::write(&path, data) {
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

/// Suggested file name and contents of an export.
fn encode(project: &Project, export: Export) -> Result<(String, Vec<u8>), String> {
    let text = |e: fission_core::error::FissionError| e.to_string();
    match export {
        Export::Image(index) => {
            let image = project.decode_image_by_index(index).map_err(text)?;
            let png = image.to_png_bytes().map_err(text)?;
            Ok((format!("image_{:05}.png", image.handle), png))
        }
        Export::Sound(index) => {
            let sound = project.decode_sound_by_index(index).map_err(text)?;
            let stem = safe_file_stem(&sound.name);
            Ok((format!("{stem}.{}", sound.extension), sound.data))
        }
        Export::Events(index) => {
            let sheet = format_frame_events(project, index).ok_or("the frame doesn't exist")?;
            let stem = safe_file_stem(&project.frames()[index].name);
            Ok((format!("{index:02}_{stem}.txt"), sheet.into_bytes()))
        }
        Export::Shader(index) => {
            let shader = project
                .shaders()
                .iter()
                .find(|s| s.index == index)
                .ok_or("the shader doesn't exist")?;
            let label = shader.label();
            let stem = safe_file_stem(label.strip_suffix(".fx").unwrap_or(&label));
            match (&shader.source, shader.bytecode.first()) {
                (Some(source), _) => Ok((format!("{stem}.fx"), source.clone().into_bytes())),
                (None, Some(code)) => Ok((format!("{stem}.dxbc"), code.clone())),
                (None, None) => Err("the shader has no code".into()),
            }
        }
        Export::Chunk(index) => {
            let chunk = &project.package().chunks()[index];
            let data = project.package().read_chunk(chunk).map_err(text)?;
            Ok((
                format!("{index:03}_{:04x}_{}.bin", chunk.id, chunk.name),
                data.into_owned(),
            ))
        }
    }
}

fn safe_file_stem(name: &str) -> String {
    let stem: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let stem = stem.trim().trim_start_matches('.');
    if stem.is_empty() {
        "unnamed".into()
    } else {
        stem.into()
    }
}

/// File name of `path`, for messages.
pub fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::safe_file_stem;

    #[test]
    fn exported_names_cannot_leave_the_folder() {
        assert_eq!(safe_file_stem("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_file_stem("  a:b\n "), "a_b");
        assert_eq!(safe_file_stem("..."), "unnamed");
    }
}
