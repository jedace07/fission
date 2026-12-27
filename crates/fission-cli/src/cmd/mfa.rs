// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Commands for `.mfa` project files.

use std::path::{Path, PathBuf};

use clap::Subcommand;
use fission_core::Project;
use fission_mfa::Mfa;
use fission_mfa::reconstruct::{reconstruct_to_file, reconstruct_to_new_file};

use super::dump::{self, DumpOptions};
use super::events;
use super::{CliResult, open_mfa, open_mfa_view};

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Display the application settings, extensions, and a summary of the contents
    Info {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// List frames with dimensions, layers, instances, and event counts
    Frames {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// List the objects of each frame
    Objects {
        path: PathBuf,
        /// Only objects whose name or type contains this text
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Print event sheets and behaviors as readable pseudocode
    Events {
        path: PathBuf,
        /// Zero-based frame index (omitting prints global events and all frames)
        #[arg(short, long)]
        frame: Option<usize>,
        /// Folder with the extensions' `.mfx` files, for the names of what they do
        #[arg(long)]
        extensions: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Reconstruct a project from a compiled game
    Build {
        /// The game's `.exe`, `.dat`, or `.ccn`
        game: PathBuf,
        /// Where to save the project
        #[arg(short, long)]
        output: PathBuf,
        /// Replace the output file if it exists
        #[arg(long)]
        force: bool,
    },
    /// Extract images (PNG) and sounds
    Dump {
        path: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
}

pub fn run(command: Command) -> CliResult {
    match command {
        Command::Info { path, json } => info(&path, json),
        Command::Frames { path, json } => frames(&path, json),
        Command::Objects { path, filter, json } => objects(&path, filter.as_deref(), json),
        Command::Events {
            path,
            frame,
            extensions,
            json,
        } => events::events_mfa(&path, frame, extensions.as_deref(), json),
        Command::Build {
            game,
            output,
            force,
        } => build(&game, &output, force),
        Command::Dump { path, output } => dump::dump_mfa(&path, &output, DumpOptions::default()),
    }
}

fn info_json(project: &Mfa) -> serde_json::Value {
    let s = &project.settings;
    let exts: Vec<_> = s
        .extensions
        .iter()
        .map(|e| serde_json::json!({"handle": e.handle, "file": e.file.to_string(), "name": e.name.to_string()}))
        .collect();
    serde_json::json!({
        "name": project.header.name.to_string(), "path": project.header.path.to_string(),
        "format_version": project.header.format_version,
        "product_version": project.header.product_version, "build": project.header.build,
        "author": s.author.to_option(), "copyright": s.copyright.to_option(),
        "company": s.company.to_option(), "version": s.version.to_option(),
        "build_file": s.build_file.to_option(),
        "width": s.width, "height": s.height, "frame_rate": s.frame_rate,
        "frames": project.frames.len(),
        "global_values": s.global_values.len(), "global_strings": s.global_strings.len(),
        "images": project.images.images.len(), "sounds": project.sounds.len(),
        "music": project.music.len(), "fonts": project.fonts.len(), "extensions": exts,
    })
}

pub fn info(path: &Path, json: bool) -> CliResult {
    let project = open_mfa(path)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&info_json(&project))?);
        return Ok(());
    }
    let (h, s) = (&project.header, &project.settings);
    println!("Name:          {}", h.name);
    println!("Saved as:      {}", h.path);
    println!(
        "Format:        {} (build {}, product_ver {})",
        h.format_version, h.build, h.product_version
    );
    for (label, text) in [
        ("Author:", &s.author),
        ("Copyright:", &s.copyright),
        ("Company:", &s.company),
        ("Version:", &s.version),
        ("Builds:", &s.build_file),
    ] {
        if let Some(text) = text.to_option() {
            println!("{label:<14} {text}");
        }
    }
    println!("Window:        {}x{}", s.width, s.height);
    println!("Frame rate:    {}", s.frame_rate);
    println!("Frames:        {}", project.frames.len());
    println!(
        "Globals:       {} values, {} strings",
        s.global_values.len(),
        s.global_strings.len()
    );
    println!(
        "Assets:        {} images, {} sounds, {} music, {} fonts",
        project.images.images.len(),
        project.sounds.len(),
        project.music.len(),
        project.fonts.len()
    );
    println!("Extensions:    {}", s.extensions.len());
    for ext in &s.extensions {
        println!("  {:<28} {}", ext.file, ext.name);
    }
    Ok(())
}

pub fn frames(path: &Path, json: bool) -> CliResult {
    let view = open_mfa_view(path, None)?;
    if json {
        let rows: Vec<_> = view
            .frames()
            .iter()
            .map(|fv| {
                let f = &fv.frame;
                serde_json::json!({
                    "index": f.index, "handle": f.handle, "name": f.name,
                    "width": f.width, "height": f.height, "layers": f.layers.len(),
                    "objects": fv.objects.len(), "instances": f.instances.len(),
                    "events": f.events.events.len(), "qualifiers": f.events.qualifiers.len(),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    println!(
        "{:<4} {:<6} {:<11} {:>6} {:>7} {:>9} {:>7}  NAME",
        "IDX", "HANDLE", "SIZE", "LAYERS", "OBJECTS", "INSTANCES", "EVENTS"
    );
    for fv in view.frames() {
        let f = &fv.frame;
        let (idx, h, w, ht) = (f.index, f.handle, f.width, f.height);
        println!(
            "{idx:<4} {h:<6} {w:>4}x{ht:<6} {:>6} {:>7} {:>9} {:>7}  {}",
            f.layers.len(),
            fv.objects.len(),
            f.instances.len(),
            f.events.events.len(),
            f.name
        );
    }
    Ok(())
}

pub fn objects(path: &Path, filter: Option<&str>, json: bool) -> CliResult {
    let view = open_mfa_view(path, None)?;
    let needle = filter.unwrap_or_default().to_lowercase();
    let matched = || {
        view.frames().iter().flat_map(|fv| {
            fv.objects
                .iter()
                .filter(|o| o.matches_query(&needle))
                .map(move |o| (fv.frame.index, o))
        })
    };
    if json {
        let rows: Vec<_> = matched()
            .map(|(fi, o)| serde_json::json!({"frame_index": fi, "object": o}))
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    println!(
        "{:<5} {:<6} {:<5} {:<24} {:>4} {:>4}  NAME",
        "FRAME", "HANDLE", "TYPE", "TYPE_NAME", "VALS", "STRS"
    );
    for (fi, o) in matched() {
        let (h, ty, tn) = (o.handle, o.object_type, &o.type_name);
        println!(
            "{fi:<5} {h:<6} {ty:<5} {tn:<24} {:>4} {:>4}  {}",
            o.alterable_values.len(),
            o.alterable_strings.len(),
            o.name
        );
    }
    Ok(())
}

fn build(game: &Path, output: &Path, force: bool) -> CliResult {
    if !force && (output.is_symlink() || output.try_exists()?) {
        return Err(format!(
            "{} already exists. Pass --force to replace it",
            output.display()
        )
        .into());
    }
    let project = Project::open(game)?;
    let notes = if force {
        reconstruct_to_file(&project, output)?
    } else {
        reconstruct_to_new_file(&project, output)?
    };
    println!("Saved {}", output.display());
    println!("Notes:");
    for note in notes {
        println!("- {note}.");
    }
    Ok(())
}
