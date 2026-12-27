// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! File dialogs and exports, which run on their own thread so the window stays responsive.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use fission_core::Project;
use fission_core::assets::DecodedImage;
use fission_core::ast::{Animation, AnimationDirection, ObjectVisual};
use fission_core::export::{
    encode_animation_gif, encode_sprite_sheet_png, sanitize_file_stem, sound_export_name,
    write_file_atomic,
};
use fission_core::format::{animation_name, format_frame_events};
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
        not_found: bool,
    },
    Opened {
        id: u64,
        project: Box<Project>,
        path: PathBuf,
        took: Duration,
    },
    Built(Result<Option<(PathBuf, Vec<String>)>, String>),
    ExportStarted(&'static str),
    Saved(PathBuf),
    Exported(String),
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
                    Err(error) => {
                        let not_found = !path.exists();
                        Outcome::OpenFailed {
                            id,
                            path,
                            error: error.to_string(),
                            not_found,
                        }
                    }
                });
            }
            Some(match Project::open(&path) {
                Ok(project) => Outcome::Opened {
                    id,
                    project: Box::new(project),
                    path,
                    took: start.elapsed(),
                },
                Err(error) => {
                    let not_found = !path.exists();
                    Outcome::OpenFailed {
                        id,
                        path,
                        error: error.to_string(),
                        not_found,
                    }
                }
            })
        });
        id
    }

    /// Validates `export`, asks where to put it, encodes the payload, and writes it atomically.
    pub fn export(&self, project: &Arc<Project>, export: Export) {
        let project = Arc::clone(project);
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        self.run(move || {
            let notify_start = || {
                let _ = sender.send(Outcome::ExportStarted(export_status_label(export)));
                ctx.request_repaint();
            };
            if let Some(title) = folder_export_title(export) {
                let folder = rfd::FileDialog::new().set_title(title).pick_folder()?;
                notify_start();
                return Some(match export_to_folder(&project, export, &folder) {
                    Ok(summary) => Outcome::Exported(summary),
                    Err(error) => Outcome::Failed(format!("Couldn't export: {error}")),
                });
            }
            let prepared = match prepare(&project, export) {
                Ok(prepared) => prepared,
                Err(error) => return Some(Outcome::Failed(format!("Couldn't export: {error}"))),
            };
            let path = rfd::FileDialog::new()
                .set_title("Save as")
                .set_file_name(prepared.file_name())
                .save_file()?;
            notify_start();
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
        .set_title("Save as .mfa")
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
                Export::AnimationGif {
                    object,
                    sequence,
                    direction,
                } => {
                    let (_, _, dir, frames) =
                        decode_animation_frames(project, object, sequence, direction)?;
                    let rate = project
                        .app_header()
                        .map_or(60.0, |h| h.frame_rate.max(1) as f32);
                    encode_animation_gif(&frames, dir.max_speed, dir.repeat, rate).map_err(text)
                }
                Export::AnimationSheet {
                    object,
                    sequence,
                    direction,
                } => {
                    let (_, _, _, frames) =
                        decode_animation_frames(project, object, sequence, direction)?;
                    encode_sprite_sheet_png(&frames).map_err(text)
                }
                Export::AnimationFrames { .. }
                | Export::ObjectAnimations { .. }
                | Export::AllImages
                | Export::AllAnimations
                | Export::AllSounds
                | Export::AllShaders
                | Export::AllAssets => Err("expected a folder export".into()),
            },
        }
    }
}

const fn export_status_label(export: Export) -> &'static str {
    match export {
        Export::AllAssets => "Exporting all assets…",
        Export::AllImages => "Exporting all images…",
        Export::AllAnimations => "Exporting all animations…",
        Export::AllSounds => "Exporting all sounds…",
        Export::AllShaders => "Exporting all shaders…",
        Export::ObjectAnimations { .. } => "Exporting object animations…",
        Export::AnimationGif { .. } => "Encoding animated GIF…",
        Export::AnimationSheet { .. } => "Encoding sprite sheet…",
        Export::AnimationFrames { .. } => "Exporting animation frames…",
        Export::Image(_) => "Exporting image…",
        Export::Sound(_) => "Exporting sound…",
        Export::Events(_) => "Exporting events…",
        Export::Shader(_) => "Exporting shader…",
        Export::Chunk(_) => "Exporting chunk…",
    }
}

const fn folder_export_title(export: Export) -> Option<&'static str> {
    match export {
        Export::AnimationFrames { .. } => Some("Choose folder for animation frames"),
        Export::ObjectAnimations { .. } => Some("Choose folder for object animations"),
        Export::AllImages => Some("Choose folder to export all images"),
        Export::AllAnimations => Some("Choose folder to export all animations"),
        Export::AllSounds => Some("Choose folder to export all sounds"),
        Export::AllShaders => Some("Choose folder to export all shaders"),
        Export::AllAssets => Some("Choose folder to export all assets"),
        _ => None,
    }
}

fn animation_stem(object_name: &str, sequence: &Animation, dir: &AnimationDirection) -> String {
    let obj = sanitize_file_stem(object_name);
    let seq = sanitize_file_stem(&animation_name(sequence.index));
    format!("{obj}_{seq}_dir{:02}", dir.direction)
}

fn find_animation(
    project: &Project,
    object: u16,
    sequence: usize,
    direction: usize,
) -> Result<(&str, &Animation, &AnimationDirection), String> {
    let obj = project
        .object_by_handle(object)
        .ok_or("the object doesn't exist")?;
    let Some(ObjectVisual::Active { animations }) = &obj.visual else {
        return Err("this object has no animations".into());
    };
    let seq = animations
        .get(sequence)
        .ok_or("the animation sequence doesn't exist")?;
    let dir = seq
        .directions
        .get(direction)
        .ok_or("the animation direction doesn't exist")?;
    Ok((obj.name.as_str(), seq, dir))
}

fn decode_animation_frames(
    project: &Project,
    object: u16,
    sequence: usize,
    direction: usize,
) -> Result<(&str, &Animation, &AnimationDirection, Vec<DecodedImage>), String> {
    let (obj_name, seq, dir) = find_animation(project, object, sequence, direction)?;
    let mut frames = Vec::with_capacity(dir.frames.len());
    for &handle in &dir.frames {
        if let Ok(image) = project.decode_image_by_handle(u32::from(handle))
            && image.width > 0
            && image.height > 0
        {
            frames.push(image);
        }
    }
    if frames.is_empty() {
        return Err("the animation has no decodable frames".into());
    }
    Ok((obj_name, seq, dir, frames))
}

fn export_to_folder(project: &Project, export: Export, folder: &Path) -> Result<String, String> {
    let text = |e: fission_core::error::FissionError| e.to_string();
    let protected = project.protected_paths();
    match export {
        Export::AnimationFrames {
            object,
            sequence,
            direction,
        } => {
            let (obj_name, seq, dir, frames) =
                decode_animation_frames(project, object, sequence, direction)?;
            let stem = animation_stem(obj_name, seq, dir);
            let target = folder.join(&stem);
            for (i, frame) in frames.iter().enumerate() {
                let png = frame.to_png_bytes().map_err(text)?;
                let path = target.join(format!("{i:03}.png"));
                write_file_atomic(&path, &png, &protected, true).map_err(text)?;
            }
            Ok(format!("Exported {} frames to {}", frames.len(), stem))
        }
        Export::ObjectAnimations { object } => {
            let obj = project
                .object_by_handle(object)
                .ok_or("the object doesn't exist")?;
            let Some(ObjectVisual::Active { animations }) = &obj.visual else {
                return Err("this object has no animations".into());
            };
            let rate = project
                .app_header()
                .map_or(60.0, |h| h.frame_rate.max(1) as f32);
            let mut exported = 0usize;
            let mut skipped = 0usize;
            for seq in animations {
                for dir in &seq.directions {
                    let frames: Vec<DecodedImage> = dir
                        .frames
                        .iter()
                        .filter_map(|&h| project.decode_image_by_handle(u32::from(h)).ok())
                        .filter(|img| img.width > 0 && img.height > 0)
                        .collect();
                    if frames.is_empty() {
                        skipped += 1;
                        continue;
                    }
                    let gif = encode_animation_gif(&frames, dir.max_speed, dir.repeat, rate)
                        .map_err(text)?;
                    let file = format!("{}.gif", animation_stem(&obj.name, seq, dir));
                    write_file_atomic(&folder.join(file), &gif, &protected, true).map_err(text)?;
                    exported += 1;
                }
            }
            Ok(format_skipped(
                format!("Exported {exported} animations to {}", name(folder)),
                skipped,
            ))
        }
        Export::AllImages => {
            let (exported, skipped) = export_all_images(project, folder)?;
            Ok(format_skipped(
                format!("Exported {exported} images to {}", name(folder)),
                skipped,
            ))
        }
        Export::AllAnimations => {
            let (exported, skipped) = export_all_animations(project, folder)?;
            Ok(format_skipped(
                format!("Exported {exported} animations to {}", name(folder)),
                skipped,
            ))
        }
        Export::AllSounds => {
            let (exported, skipped) = export_all_sounds(project, folder)?;
            Ok(format_skipped(
                format!("Exported {exported} sounds to {}", name(folder)),
                skipped,
            ))
        }
        Export::AllShaders => {
            let (exported, skipped) = export_all_shaders(project, folder)?;
            Ok(format_skipped(
                format!("Exported {exported} shaders to {}", name(folder)),
                skipped,
            ))
        }
        Export::AllAssets => {
            let dir_name = project_export_dir(project);
            let target = if folder
                .file_name()
                .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&dir_name))
            {
                folder.to_path_buf()
            } else {
                folder.join(&dir_name)
            };
            let (images, skipped_images) = if project.image_entries().is_empty() {
                (0, 0)
            } else {
                export_all_images(project, &target.join("images"))?
            };
            let (animations, skipped_animations) =
                export_all_animations(project, &target.join("animations"))?;
            let (sounds, skipped_sounds) = if project.sound_entries().is_empty() {
                (0, 0)
            } else {
                export_all_sounds(project, &target.join("sounds"))?
            };
            Ok(format_skipped(
                format!(
                    "Exported {images} images, {animations} animations, {sounds} sounds to {}",
                    name(&target)
                ),
                skipped_images + skipped_animations + skipped_sounds,
            ))
        }
        _ => Err("expected a folder export".into()),
    }
}

fn project_export_dir(project: &Project) -> String {
    let summary = project.summary();
    let raw = summary
        .app_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || {
                project
                    .package()
                    .container()
                    .source_path()
                    .file_stem()
                    .map_or_else(
                        || "fission_assets".to_owned(),
                        |s| s.to_string_lossy().into_owned(),
                    )
            },
            str::to_owned,
        );
    sanitize_file_stem(&raw)
}

fn format_skipped(summary: String, skipped: usize) -> String {
    if skipped == 0 {
        summary
    } else {
        format!("{summary} ({skipped} skipped)")
    }
}

fn export_all_images(project: &Project, folder: &Path) -> Result<(usize, usize), String> {
    let protected = project.protected_paths();
    let (mut exported, mut skipped) = (0usize, 0usize);
    for entry in project.image_entries() {
        if let Ok(image) = project.decode_image_by_index(entry.index)
            && let Ok(png) = image.to_png_bytes()
        {
            let path = folder.join(format!("{:05}.png", image.handle));
            write_file_atomic(&path, &png, &protected, true).map_err(|e| e.to_string())?;
            exported += 1;
        } else {
            skipped += 1;
        }
    }
    Ok((exported, skipped))
}

fn export_all_animations(project: &Project, folder: &Path) -> Result<(usize, usize), String> {
    let text = |e: fission_core::error::FissionError| e.to_string();
    let protected = project.protected_paths();
    let rate = project
        .app_header()
        .map_or(60.0, |h| h.frame_rate.max(1) as f32);

    // Count sanitized object stems so objects sharing the same name (e.g. multiple "Active")
    // get disambiguated with their handle instead of overwriting each other.
    let mut stem_counts: HashMap<String, usize> = HashMap::new();
    for obj in project.objects() {
        if let Some(ObjectVisual::Active { animations }) = &obj.visual
            && crate::sprites::has_multiframe_animation(animations)
        {
            *stem_counts
                .entry(sanitize_file_stem(&obj.name))
                .or_default() += 1;
        }
    }

    let (mut exported, mut skipped) = (0usize, 0usize);
    for obj in project.objects() {
        let Some(ObjectVisual::Active { animations }) = &obj.visual else {
            continue;
        };
        if !crate::sprites::has_multiframe_animation(animations) {
            continue;
        }
        let obj_stem = sanitize_file_stem(&obj.name);
        let prefix = if stem_counts.get(&obj_stem).copied().unwrap_or(0) > 1 {
            format!("{obj_stem}_{}", obj.handle)
        } else {
            obj_stem
        };
        for seq in animations {
            for dir in &seq.directions {
                if dir.frames.len() <= 1 {
                    continue;
                }
                let frames: Vec<DecodedImage> = dir
                    .frames
                    .iter()
                    .filter_map(|&h| project.decode_image_by_handle(u32::from(h)).ok())
                    .filter(|img| img.width > 0 && img.height > 0)
                    .collect();
                if frames.len() <= 1 {
                    skipped += 1;
                    continue;
                }
                let Ok(gif) = encode_animation_gif(&frames, dir.max_speed, dir.repeat, rate) else {
                    skipped += 1;
                    continue;
                };
                let seq_stem = sanitize_file_stem(&animation_name(seq.index));
                let file = format!("{prefix}_{seq_stem}_dir{:02}.gif", dir.direction);
                write_file_atomic(&folder.join(file), &gif, &protected, true).map_err(text)?;
                exported += 1;
            }
        }
    }
    Ok((exported, skipped))
}

fn export_all_sounds(project: &Project, folder: &Path) -> Result<(usize, usize), String> {
    let protected = project.protected_paths();
    let (mut exported, mut skipped) = (0usize, 0usize);
    for entry in project.sound_entries() {
        if let Ok(sound) = project.decode_sound_by_index(entry.index) {
            let file = sound_export_name(sound.handle, &sound.name, sound.extension);
            write_file_atomic(&folder.join(file), &sound.data, &protected, true)
                .map_err(|e| e.to_string())?;
            exported += 1;
        } else {
            skipped += 1;
        }
    }
    Ok((exported, skipped))
}

fn export_all_shaders(project: &Project, folder: &Path) -> Result<(usize, usize), String> {
    let protected = project.protected_paths();
    let (mut exported, mut skipped) = (0usize, 0usize);
    for shader in project.shaders() {
        let stem = shader.export_stem();
        let mut wrote = false;
        if let Some(source) = &shader.source {
            write_file_atomic(
                &folder.join(format!("{stem}.fx")),
                source.as_bytes(),
                &protected,
                true,
            )
            .map_err(|e| e.to_string())?;
            wrote = true;
        }
        for (variant, code) in shader.bytecode.iter().enumerate() {
            write_file_atomic(
                &folder.join(format!("{stem}.{variant}.dxbc")),
                code,
                &protected,
                true,
            )
            .map_err(|e| e.to_string())?;
            wrote = true;
        }
        if wrote {
            exported += 1;
        } else {
            skipped += 1;
        }
    }
    Ok((exported, skipped))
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
        Export::AnimationGif {
            object,
            sequence,
            direction,
        } => {
            let (obj_name, seq, dir) = find_animation(project, object, sequence, direction)?;
            Ok(PreparedExport::Deferred {
                file_name: format!("{}.gif", animation_stem(obj_name, seq, dir)),
                export,
            })
        }
        Export::AnimationSheet {
            object,
            sequence,
            direction,
        } => {
            let (obj_name, seq, dir) = find_animation(project, object, sequence, direction)?;
            Ok(PreparedExport::Deferred {
                file_name: format!("{}_sheet.png", animation_stem(obj_name, seq, dir)),
                export,
            })
        }
        Export::AnimationFrames { .. }
        | Export::ObjectAnimations { .. }
        | Export::AllImages
        | Export::AllAnimations
        | Export::AllSounds
        | Export::AllShaders
        | Export::AllAssets => Err("expected a folder export".into()),
    }
}

/// File name of `path`, for messages.
pub fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}
