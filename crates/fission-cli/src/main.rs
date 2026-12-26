use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fission_core::Package;

#[derive(Debug, Parser)]
#[command(name = "fission", version, about = "Clean-room Clickteam Fusion 2.5 / 2.5+ inspector and decompiler")]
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
                println!("Top chunks:      {} ({} encrypted)", summary.top_level_chunk_count, summary.encrypted_chunk_count);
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
                .map(|s| u16::from_str_radix(s.trim_start_matches("0x").trim_start_matches("0X"), 16))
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
                println!("{:<5} {:<8} {:<22} {:<5} {:<12} {:>12}", "IDX", "ID", "NAME", "FLAG", "OFFSET", "RAW_SIZE");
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
    }
    Ok(())
}
