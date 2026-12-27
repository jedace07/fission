// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::fs;
use std::path::Path;

use fission_core::Project;
use fission_core::assets::detect_audio_extension;
use fission_core::export::{sound_export_name, write_file_atomic};
use fission_mfa::bank::ImageBank;
use fission_mfa::view::ProjectView;

use super::{CliResult, open_mfa};

#[derive(Debug, Clone, Copy, Default)]
pub struct DumpOptions {
    pub images: bool,
    pub sounds: bool,
    pub shaders: bool,
    pub limit: Option<usize>,
}

impl DumpOptions {
    const fn dump_all(self) -> bool {
        !self.images && !self.sounds && !self.shaders
    }
}

pub fn dump(path: &Path, output: &Path, opts: DumpOptions) -> CliResult {
    if ProjectView::matches(path) {
        return dump_mfa(path, output, opts);
    }
    let proj = Project::open(path)?;
    let protected = proj.protected_paths();

    if opts.dump_all() || opts.images {
        dump_images(&proj, output, opts.limit, &protected)?;
    }
    if opts.dump_all() || opts.sounds {
        dump_sounds(&proj, output, opts.limit, &protected)?;
    }
    if opts.dump_all() || opts.shaders {
        dump_shaders(&proj, output, opts.limit, &protected)?;
    }
    Ok(())
}

fn dump_images(
    proj: &Project,
    output: &Path,
    limit: Option<usize>,
    protected: &[&Path],
) -> CliResult {
    let dir = output.join("images");
    fs::create_dir_all(&dir)?;
    let entries = proj.image_entries();
    let max_n = limit.unwrap_or(entries.len()).min(entries.len());
    let mut ok = 0usize;
    for (i, entry) in entries.iter().take(max_n).enumerate() {
        let handle = entry.handle;
        match proj
            .decode_image_by_index(i)
            .and_then(|img| img.to_png_bytes())
        {
            Ok(png) => {
                write_file_atomic(&dir.join(format!("{handle:05}.png")), &png, protected, true)?;
                ok += 1;
            }
            Err(err) => {
                eprintln!("warning: failed to decode image #{i} (handle {handle}): {err}");
            }
        }
    }
    println!("Dumped {ok}/{max_n} images to {}", dir.display());
    Ok(())
}

fn dump_sounds(
    proj: &Project,
    output: &Path,
    limit: Option<usize>,
    protected: &[&Path],
) -> CliResult {
    let dir = output.join("sounds");
    fs::create_dir_all(&dir)?;
    let entries = proj.sound_entries();
    let max_n = limit.unwrap_or(entries.len()).min(entries.len());
    let mut ok = 0usize;
    for (i, entry) in entries.iter().take(max_n).enumerate() {
        let handle = entry.handle;
        match proj.decode_sound_by_index(i) {
            Ok(snd) => {
                let fname = sound_export_name(snd.handle, &snd.name, snd.extension);
                write_file_atomic(&dir.join(fname), &snd.data, protected, true)?;
                ok += 1;
            }
            Err(err) => {
                eprintln!("warning: failed to decode sound #{i} (handle {handle}): {err}");
            }
        }
    }
    println!("Dumped {ok}/{max_n} sounds to {}", dir.display());
    Ok(())
}

fn dump_shaders(
    proj: &Project,
    output: &Path,
    limit: Option<usize>,
    protected: &[&Path],
) -> CliResult {
    let dir = output.join("shaders");
    fs::create_dir_all(&dir)?;
    let shaders = proj.shaders();
    let max_n = limit.unwrap_or(shaders.len()).min(shaders.len());
    for sh in &shaders[..max_n] {
        let stem = sh.export_stem();
        if let Some(source) = &sh.source {
            write_file_atomic(
                &dir.join(format!("{stem}.fx")),
                source.as_bytes(),
                protected,
                true,
            )?;
        }
        for (variant, code) in sh.bytecode.iter().enumerate() {
            write_file_atomic(
                &dir.join(format!("{stem}.{variant}.dxbc")),
                code,
                protected,
                true,
            )?;
        }
    }
    println!("Dumped {max_n} shaders to {}", dir.display());
    Ok(())
}

pub fn dump_mfa(path: &Path, output: &Path, opts: DumpOptions) -> CliResult {
    let project = open_mfa(path)?;
    let protected = [path];

    if opts.dump_all() || opts.images {
        dump_mfa_bank("icons", &project.icons, output, opts.limit, &protected)?;
        dump_mfa_bank("images", &project.images, output, opts.limit, &protected)?;
    }

    if opts.dump_all() || opts.sounds {
        let folder = output.join("sounds");
        fs::create_dir_all(&folder)?;
        let sounds: Vec<_> = project.sounds.iter().chain(&project.music).collect();
        let max_n = opts.limit.unwrap_or(sounds.len()).min(sounds.len());
        for sound in &sounds[..max_n] {
            let data = &sound.data.0;
            let name = sound_export_name(sound.handle, &sound.name(), detect_audio_extension(data));
            write_file_atomic(&folder.join(name), data, &protected, true)?;
        }
        println!("Dumped {max_n} sounds to {}", folder.display());
    }

    if opts.shaders {
        eprintln!("warning: .mfa files do not contain compiled shader banks");
    }
    Ok(())
}

fn dump_mfa_bank(
    name: &str,
    bank: &ImageBank,
    output: &Path,
    limit: Option<usize>,
    protected: &[&Path],
) -> CliResult {
    let folder = output.join(name);
    fs::create_dir_all(&folder)?;
    let max_n = limit.unwrap_or(bank.images.len()).min(bank.images.len());
    let mut ok = 0usize;
    for image in &bank.images[..max_n] {
        match image.decode().and_then(|img| img.to_png_bytes()) {
            Ok(png) => {
                write_file_atomic(
                    &folder.join(format!("{:05}.png", image.handle)),
                    &png,
                    protected,
                    true,
                )?;
                ok += 1;
            }
            Err(err) => {
                eprintln!(
                    "warning: failed to decode {name} image handle {}: {err}",
                    image.handle
                );
            }
        }
    }
    println!("Dumped {ok}/{max_n} images to {}", folder.display());
    Ok(())
}
