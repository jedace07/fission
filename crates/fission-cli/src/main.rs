use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fission_core::format::{format_event, format_frame_events};
use fission_core::xref::XrefTarget;
use fission_core::{Package, Project};

/// Like the standard macro, but a closed pipe (`fission events … | head`) ends the program quietly.
macro_rules! println {
    ($($arg:tt)*) => {
        $crate::print_line(format_args!($($arg)*))
    };
}

mod mfa;

fn print_line(line: std::fmt::Arguments<'_>) {
    match writeln!(std::io::stdout(), "{line}") {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => std::process::exit(0),
        result => result.expect("standard output is writable"),
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "fission",
    version,
    about = "Clickteam Fusion 2.5 / 2.5+ inspector and decompiler"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Display package metadata, build version, packed files, and chunk summary
    Info {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// List or dump top-level CCN chunks
    Chunks {
        path: PathBuf,
        #[arg(long)]
        json: bool,
        /// Optional hex chunk ID filter (e.g. 0x2223 or 2223)
        #[arg(long)]
        id: Option<String>,
        /// Dump decoded chunk payloads into this directory
        #[arg(short, long)]
        dump: Option<PathBuf>,
    },
    /// Unpack embedded `PackData` binaries (`mmfs2.dll`, `*.mfx`, etc.)
    Unpack {
        path: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// List frames with dimensions, layers, instances, and event counts
    Frames {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// List objects defined in the project
    Objects {
        path: PathBuf,
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// List Global Values and Global Strings
    Globals {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// List referenced `.mfx` extensions and extracted ACE schema counts
    Extensions {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Decompile a frame's event sheet to readable pseudocode or JSON
    Events {
        path: PathBuf,
        /// Zero-based frame index (omitting dumps all frames)
        #[arg(short, long)]
        frame: Option<usize>,
        #[arg(long)]
        json: bool,
    },
    /// Query cross-references across all frames
    Xrefs {
        path: PathBuf,
        #[arg(long)]
        global_value: Option<usize>,
        #[arg(long)]
        global_string: Option<usize>,
        #[arg(long)]
        object: Option<u16>,
        #[arg(long)]
        fastloop: Option<String>,
        #[arg(long)]
        string: Option<String>,
        /// Also print matching event text
        #[arg(long)]
        show_events: bool,
        #[arg(long)]
        json: bool,
    },
    /// Extract images (PNG), sounds (WAV/OGG/MP3), and shaders from a Clickteam game
    Dump {
        path: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        images: bool,
        #[arg(long)]
        sounds: bool,
        #[arg(long)]
        shaders: bool,
        /// Limit count per asset kind (useful for quick inspection)
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Inspect a `.mfa` project file, the source that the editor saves
    #[command(subcommand)]
    Mfa(mfa::Command),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Command::Mfa(command) => mfa::run(command)?,
        Command::Info { path, json } => {
            let pkg = Package::open(&path)?;
            let summary = pkg.summary();
            if json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            } else {
                println!("Source:          {}", summary.source_path);
                if summary.data_path != summary.source_path {
                    println!("Data file:       {}", summary.data_path);
                }
                println!("Container:       {:?}", summary.container_kind);
                println!(
                    "CCN Header:      {} (build {}, product_ver {}, runtime {}.{}, unicode={}, 2.5+={})",
                    summary.ccn_header.magic,
                    summary.ccn_header.product_build,
                    summary.ccn_header.product_version,
                    summary.ccn_header.runtime_version,
                    summary.ccn_header.runtime_subversion,
                    summary.ccn_header.unicode,
                    summary.plus,
                );
                if let Some(ref v) = summary.app_name {
                    println!("App Name:        {v}");
                }
                if let Some(ref v) = summary.author {
                    println!("Author:          {v}");
                }
                if let Some(ref v) = summary.copyright {
                    println!("Copyright:       {v}");
                }
                if let Some(ref v) = summary.editor_filename {
                    println!("Editor Filename: {v}");
                }
                if let Some(ref v) = summary.target_filename {
                    println!("Target Filename: {v}");
                }
                println!("Packed files:    {}", summary.packed_file_count);
                println!(
                    "Top chunks:      {} ({} encrypted)",
                    summary.top_level_chunk_count, summary.encrypted_chunk_count
                );
                println!("Frames:          {}", summary.frame_count);
            }
        }
        Command::Chunks {
            path,
            json,
            id,
            dump,
        } => {
            let pkg = Package::open(&path)?;
            let filter_id = id
                .as_deref()
                .map(|s| {
                    u16::from_str_radix(s.trim_start_matches("0x").trim_start_matches("0X"), 16)
                })
                .transpose()?;

            let chunks: Vec<_> = pkg
                .chunks()
                .iter()
                .filter(|c| filter_id.is_none_or(|f| c.id == f))
                .collect();

            if let Some(out_dir) = dump {
                fs::create_dir_all(&out_dir)?;
                for ch in &chunks {
                    let data = pkg.read_chunk(ch)?;
                    let filename = format!("{:04}_{:#06x}_{}.bin", ch.index, ch.id, ch.name);
                    fs::write(out_dir.join(filename), &*data)?;
                }
                println!("Dumped {} chunk(s) to {}", chunks.len(), out_dir.display());
            } else if json {
                println!("{}", serde_json::to_string_pretty(&chunks)?);
            } else {
                println!(
                    "{:<5} {:<8} {:<22} {:<5} {:<12} {:>12}",
                    "IDX", "ID", "NAME", "FLAG", "OFFSET", "RAW_SIZE"
                );
                for ch in chunks {
                    println!(
                        "{:<5} {:#06x}   {:<22} {:<5} {:#010x}   {:>12}",
                        ch.index, ch.id, ch.name, ch.flag, ch.header_offset, ch.raw_size
                    );
                }
            }
        }
        Command::Unpack { path, output } => {
            let pkg = Package::open(&path)?;
            fs::create_dir_all(&output)?;
            for entry in pkg.packed_files() {
                let data = pkg.container().extract_packed_file(entry)?;
                let safe_name = entry.name.replace(['\\', '/'], "_");
                fs::write(output.join(&safe_name), &*data)?;
                println!(
                    "  {} ({} bytes, compressed={})",
                    safe_name,
                    data.len(),
                    entry.compressed
                );
            }
            println!(
                "Unpacked {} file(s) to {}",
                pkg.packed_files().len(),
                output.display()
            );
        }
        Command::Frames { path, json } => {
            let proj = Project::open(&path)?;
            if json {
                let rows: Vec<_> = proj
                    .frames()
                    .iter()
                    .map(|f| {
                        serde_json::json!({
                            "index": f.index,
                            "handle": f.handle,
                            "name": f.name,
                            "width": f.width,
                            "height": f.height,
                            "layers": f.layers.len(),
                            "instances": f.instances.len(),
                            "events": f.events.events.len(),
                            "qualifiers": f.events.qualifiers.len(),
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else {
                println!(
                    "{:<4} {:<6} {:<11} {:>6} {:>9} {:>7}  NAME",
                    "IDX", "HANDLE", "SIZE", "LAYERS", "INSTANCES", "EVENTS"
                );
                for f in proj.frames() {
                    println!(
                        "{:<4} {:<6} {:>4}x{:<6} {:>6} {:>9} {:>7}  {}",
                        f.index,
                        f.handle,
                        f.width,
                        f.height,
                        f.layers.len(),
                        f.instances.len(),
                        f.events.events.len(),
                        f.name
                    );
                }
            }
        }
        Command::Objects { path, filter, json } => {
            let proj = Project::open(&path)?;
            let needle = filter.as_deref().map(str::to_ascii_lowercase);
            let objs: Vec<_> = proj
                .objects()
                .iter()
                .filter(|o| {
                    needle.as_ref().is_none_or(|n| {
                        o.name.to_ascii_lowercase().contains(n)
                            || o.type_name.to_ascii_lowercase().contains(n)
                    })
                })
                .collect();
            if json {
                println!("{}", serde_json::to_string_pretty(&objs)?);
            } else {
                println!(
                    "{:<6} {:<5} {:<24} {:>4} {:>4}  NAME",
                    "HANDLE", "TYPE", "TYPE_NAME", "VALS", "STRS"
                );
                for o in objs {
                    println!(
                        "{:<6} {:<5} {:<24} {:>4} {:>4}  {}",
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
        Command::Globals { path, json } => {
            let proj = Project::open(&path)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "global_values": proj.global_values(),
                        "global_strings": proj.global_strings(),
                    }))?
                );
            } else {
                println!("=== Global Values ({}) ===", proj.global_values().len());
                for gv in proj.global_values() {
                    println!(
                        "  [{:>3}] {:<28} = {:?}",
                        gv.index,
                        gv.name.as_deref().unwrap_or("<unnamed>"),
                        gv.value
                    );
                }
                println!("\n=== Global Strings ({}) ===", proj.global_strings().len());
                for gs in proj.global_strings() {
                    println!(
                        "  [{:>3}] {:<28} = {:?}",
                        gs.index,
                        gs.name.as_deref().unwrap_or("<unnamed>"),
                        gs.value
                    );
                }
            }
        }
        Command::Extensions { path, json } => {
            let proj = Project::open(&path)?;
            let schemas = proj.ace_db().extension_schemas();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "extensions": proj.extensions(),
                        "extracted_schemas": schemas,
                    }))?
                );
            } else {
                println!(
                    "{:<6} {:<6} {:<28} {:<10} ACE_EXTRACTED",
                    "HANDLE", "OTYPE", "NAME", "PACKED"
                );
                for ext in proj.extensions() {
                    let mfx = ext.module_name();
                    let packed = proj.package().container().find_packed_file(&mfx).is_some();
                    let ace_info = schemas.get(&ext.object_type).map_or_else(
                        || "-".to_string(),
                        |s| {
                            format!(
                                "{} (C:{} A:{} E:{})",
                                s.source,
                                s.conditions.len(),
                                s.actions.len(),
                                s.expressions.len()
                            )
                        },
                    );
                    println!(
                        "{:<6} {:<6} {:<28} {:<10} {}",
                        ext.handle, ext.object_type, ext.name, packed, ace_info
                    );
                }
            }
        }
        Command::Events { path, frame, json } => {
            let proj = Project::open(&path)?;
            let indices: Vec<usize> = match frame {
                Some(idx) => vec![idx],
                None => (0..proj.frames().len()).collect(),
            };
            if json {
                let selected: Vec<_> = indices
                    .iter()
                    .filter_map(|&i| proj.frames().get(i))
                    .map(|f| {
                        serde_json::json!({
                            "frame_index": f.index,
                            "frame_name": f.name,
                            "events": f.events.events,
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&selected)?);
            } else {
                for idx in indices {
                    if let Some(text) = format_frame_events(&proj, idx) {
                        println!("{text}");
                    } else {
                        return Err(format!("frame index {idx} out of range").into());
                    }
                }
            }
        }
        Command::Xrefs {
            path,
            global_value,
            global_string,
            object,
            fastloop,
            string,
            show_events,
            json,
        } => {
            let proj = Project::open(&path)?;
            let target = if let Some(i) = global_value {
                XrefTarget::GlobalValue(i)
            } else if let Some(i) = global_string {
                XrefTarget::GlobalString(i)
            } else if let Some(oi) = object {
                XrefTarget::Object(oi)
            } else if let Some(fl) = fastloop {
                XrefTarget::Fastloop(fl)
            } else if let Some(s) = string {
                XrefTarget::StringContains(s)
            } else {
                return Err(
                    "specify one of --global-value, --global-string, --object, --fastloop, or --string"
                        .into(),
                );
            };

            let hits = proj.xrefs().find(&target);
            if json {
                println!("{}", serde_json::to_string_pretty(&hits)?);
            } else {
                println!("Found {} cross-reference(s):", hits.len());
                for h in &hits {
                    println!(
                        "  [Frame {:>2} {:?}] Event #{:<4} ({:?}) {}",
                        h.frame_index, h.frame_name, h.event_index, h.role, h.detail
                    );
                    if show_events
                        && let Some(ev) = proj
                            .frames()
                            .get(h.frame_index)
                            .and_then(|f| f.events.events.get(h.event_index))
                    {
                        for line in format_event(&proj, ev).lines() {
                            println!("      {line}");
                        }
                    }
                }
            }
        }
        Command::Dump {
            path,
            output,
            images,
            sounds,
            shaders,
            limit,
        } => {
            let proj = Project::open(&path)?;
            let dump_all = !images && !sounds && !shaders;
            if dump_all || images {
                let dir = output.join("images");
                fs::create_dir_all(&dir)?;
                let max_n = limit
                    .unwrap_or(proj.image_entries().len())
                    .min(proj.image_entries().len());
                let mut ok = 0usize;
                for i in 0..max_n {
                    if let Ok(img) = proj.decode_image_by_index(i)
                        && let Ok(png) = img.to_png_bytes()
                    {
                        fs::write(dir.join(format!("{:05}.png", img.handle)), png)?;
                        ok += 1;
                    }
                }
                println!("Dumped {ok}/{max_n} images to {}", dir.display());
            }
            if dump_all || sounds {
                let dir = output.join("sounds");
                fs::create_dir_all(&dir)?;
                let max_n = limit
                    .unwrap_or(proj.sound_entries().len())
                    .min(proj.sound_entries().len());
                let mut ok = 0usize;
                for i in 0..max_n {
                    if let Ok(snd) = proj.decode_sound_by_index(i) {
                        let fname = sound_file_name(snd.handle, &snd.name, snd.extension);
                        fs::write(dir.join(fname), snd.data)?;
                        ok += 1;
                    }
                }
                println!("Dumped {ok}/{max_n} sounds to {}", dir.display());
            }
            if dump_all || shaders {
                let dir = output.join("shaders");
                fs::create_dir_all(&dir)?;
                for sh in proj.shaders() {
                    let label = sh.label();
                    let stem: String = label
                        .strip_suffix(".fx")
                        .unwrap_or(&label)
                        .chars()
                        .map(|c| {
                            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                                c
                            } else {
                                '_'
                            }
                        })
                        .collect();
                    // Replacement names are unique and match the project references.
                    let stem = if sh.alias.is_some() {
                        stem
                    } else {
                        format!("{:03}_{stem}", sh.index)
                    };
                    if let Some(source) = &sh.source {
                        fs::write(dir.join(format!("{stem}.fx")), source)?;
                    }
                    for (variant, code) in sh.bytecode.iter().enumerate() {
                        fs::write(dir.join(format!("{stem}.{variant}.dxbc")), code)?;
                    }
                }
                println!(
                    "Dumped {} shaders to {}",
                    proj.shaders().len(),
                    dir.display()
                );
            }
        }
    }
    Ok(())
}

fn sound_file_name(handle: u32, name: &str, extension: &str) -> String {
    let safe = name.replace(
        |c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_' | ' '),
        "_",
    );
    format!("{handle:04}_{}.{extension}", safe.trim())
}
