//! Commands for `.mfa` project files.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use fission_core::Project;
use fission_core::assets::detect_audio_extension;
use fission_mfa::reconstruct::{Reconstruction, reconstruct};
use fission_mfa::view::ProjectView;
use fission_mfa::{FrameEntry, Mfa};

use crate::sound_file_name;

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Display the application settings, extensions, and a summary of the contents
    Info { path: PathBuf },
    /// List frames with dimensions, layers, instances, and event counts
    Frames { path: PathBuf },
    /// List the objects of each frame
    Objects {
        path: PathBuf,
        /// Only objects whose name or type contains this text
        #[arg(long)]
        filter: Option<String>,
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

pub fn run(command: Command) -> Result<(), Box<dyn Error>> {
    match command {
        Command::Info { path } => info(&open(&path)?),
        Command::Frames { path } => frames(&ProjectView::new(&open(&path)?, None)?),
        Command::Objects { path, filter } => {
            objects(&ProjectView::new(&open(&path)?, None)?, filter.as_deref());
        }
        Command::Events {
            path,
            frame,
            extensions,
        } => events(
            &ProjectView::new(&open(&path)?, extensions.as_deref())?,
            frame,
        )?,
        Command::Build {
            game,
            output,
            force,
        } => build(&game, &output, force)?,
        Command::Dump { path, output } => dump(&open(&path)?, &output)?,
    }
    Ok(())
}

/// Opens a project and warns about the parts that are kept but not understood.
fn open(path: &Path) -> Result<Mfa, Box<dyn Error>> {
    let project = Mfa::open(path)?;
    for (index, frame) in project.frames.iter().enumerate() {
        if let FrameEntry::Unread { reason, .. } = frame {
            eprintln!("warning: frame {index} is left out: {reason}");
        }
    }
    Ok(project)
}

fn build(game: &Path, output: &Path, force: bool) -> Result<(), Box<dyn Error>> {
    if output.exists() {
        if !force {
            return Err(format!(
                "{} already exists. Pass --force to replace it",
                output.display()
            )
            .into());
        }
        if fs::canonicalize(output)? == fs::canonicalize(game)? {
            return Err("the output can't replace the game".into());
        }
    }
    let Reconstruction { mfa, notes } = reconstruct(&Project::open(game)?)?;
    let bytes = mfa.to_bytes();
    if u32::try_from(bytes.len()).is_err() {
        return Err("the project would be larger than 4 GiB, which the format can't store".into());
    }
    fs::write(output, bytes)?;
    println!("Saved {}", output.display());
    println!("Notes:");
    for note in notes {
        println!("- {note}.");
    }
    Ok(())
}

fn info(project: &Mfa) {
    let settings = &project.settings;
    println!("Name:          {}", project.header.name);
    println!("Saved as:      {}", project.header.path);
    println!(
        "Format:        {} (build {}, product_ver {})",
        project.header.format_version, project.header.build, project.header.product_version
    );
    for (label, text) in [
        ("Author:", &settings.author),
        ("Copyright:", &settings.copyright),
        ("Company:", &settings.company),
        ("Version:", &settings.version),
        ("Builds:", &settings.build_file),
    ] {
        if let Some(text) = text.to_option() {
            println!("{label:<14} {text}");
        }
    }
    println!("Window:        {}x{}", settings.width, settings.height);
    println!("Frame rate:    {}", settings.frame_rate);
    println!("Frames:        {}", project.frames.len());
    println!(
        "Globals:       {} values, {} strings",
        settings.global_values.len(),
        settings.global_strings.len()
    );
    println!(
        "Assets:        {} images, {} sounds, {} music, {} fonts",
        project.images.images.len(),
        project.sounds.len(),
        project.music.len(),
        project.fonts.len()
    );
    println!("Extensions:    {}", settings.extensions.len());
    for extension in &settings.extensions {
        println!("  {:<28} {}", extension.file.to_string(), extension.name);
    }
}

fn frames(project: &ProjectView) {
    println!(
        "{:<4} {:<6} {:<11} {:>6} {:>7} {:>9} {:>7}  NAME",
        "IDX", "HANDLE", "SIZE", "LAYERS", "OBJECTS", "INSTANCES", "EVENTS"
    );
    for view in project.frames() {
        let f = &view.frame;
        println!(
            "{:<4} {:<6} {:>4}x{:<6} {:>6} {:>7} {:>9} {:>7}  {}",
            f.index,
            f.handle,
            f.width,
            f.height,
            f.layers.len(),
            view.objects.len(),
            f.instances.len(),
            view.sheet.events.events.len(),
            f.name
        );
    }
}

fn objects(project: &ProjectView, filter: Option<&str>) {
    let needle = filter.unwrap_or_default().to_lowercase();
    println!(
        "{:<5} {:<6} {:<5} {:<24} {:>4} {:>4}  NAME",
        "FRAME", "HANDLE", "TYPE", "TYPE_NAME", "VALS", "STRS"
    );
    for view in project.frames() {
        for o in &view.objects {
            if [&o.name, &o.type_name]
                .iter()
                .any(|text| text.to_lowercase().contains(&needle))
            {
                println!(
                    "{:<5} {:<6} {:<5} {:<24} {:>4} {:>4}  {}",
                    view.frame.index,
                    o.handle,
                    o.object_type,
                    o.type_name,
                    o.alterable_values.len(),
                    o.alterable_strings.len(),
                    o.name
                );
            }
        }
    }
}

fn events(project: &ProjectView, index: Option<usize>) -> Result<(), Box<dyn Error>> {
    if let Some(index) = index {
        let mut frames = project.frames().iter();
        let frame = frames
            .find(|f| f.frame.index == index)
            .ok_or_else(|| format!("there is no readable frame {index}"))?;
        println!("{}", project.format_events(frame));
        return Ok(());
    }
    if let Some(text) = project.format_global_events() {
        println!("{text}");
    }
    for frame in project.frames() {
        println!("{}", project.format_events(frame));
    }
    Ok(())
}

fn dump(project: &Mfa, output: &Path) -> Result<(), Box<dyn Error>> {
    for (folder, bank) in [("icons", &project.icons), ("images", &project.images)] {
        let folder = output.join(folder);
        fs::create_dir_all(&folder)?;
        for image in &bank.images {
            let png = image.decode()?.to_png_bytes()?;
            fs::write(folder.join(format!("{:05}.png", image.handle)), png)?;
        }
        println!(
            "Dumped {} images to {}",
            bank.images.len(),
            folder.display()
        );
    }

    let folder = output.join("sounds");
    fs::create_dir_all(&folder)?;
    let sounds = || project.sounds.iter().chain(&project.music);
    for sound in sounds() {
        let data = &sound.data.0;
        let name = sound_file_name(sound.handle, &sound.name(), detect_audio_extension(data));
        fs::write(folder.join(name), data)?;
    }
    println!("Dumped {} sounds to {}", sounds().count(), folder.display());
    Ok(())
}
