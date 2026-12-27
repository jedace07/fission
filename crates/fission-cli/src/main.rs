// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Like the standard macro, but a closed pipe (`fission events … | head`) ends the program quietly.
macro_rules! println {
    ($($arg:tt)*) => {
        $crate::print_line(format_args!($($arg)*))
    };
}

mod cmd;
#[cfg(test)]
mod tests;

pub(crate) fn print_line(line: std::fmt::Arguments<'_>) {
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
    Xrefs(cmd::xrefs::XrefArgs),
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
    Mfa(cmd::mfa::Command),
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

fn run(cli: Cli) -> cmd::CliResult {
    match cli.command {
        Command::Mfa(command) => cmd::mfa::run(command),
        Command::Info { path, json } => cmd::inspect::info(&path, json),
        Command::Chunks {
            path,
            json,
            id,
            dump,
        } => cmd::inspect::chunks(&path, json, id.as_deref(), dump.as_deref()),
        Command::Unpack { path, output } => cmd::inspect::unpack(&path, &output),
        Command::Frames { path, json } => cmd::inspect::frames(&path, json),
        Command::Objects { path, filter, json } => {
            cmd::inspect::objects(&path, filter.as_deref(), json)
        }
        Command::Globals { path, json } => cmd::inspect::globals(&path, json),
        Command::Extensions { path, json } => cmd::inspect::extensions(&path, json),
        Command::Events { path, frame, json } => cmd::events::events(&path, frame, json),
        Command::Xrefs(args) => cmd::xrefs::xrefs(&args),
        Command::Dump {
            path,
            output,
            images,
            sounds,
            shaders,
            limit,
        } => cmd::dump::dump(
            &path,
            &output,
            cmd::dump::DumpOptions {
                images,
                sounds,
                shaders,
                limit,
            },
        ),
    }
}
