// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use clap::Parser;
use fission_core::xref::XrefTarget;
use fission_mfa::bank::Sound;
use fission_mfa::codec::{Blob, Options};
use fission_mfa::frame::Frame;
use fission_mfa::object::{Object, ObjectBody};
use fission_mfa::{FrameEntry, Header, Mfa};

use crate::cmd::dump::DumpOptions;
use crate::cmd::{dump, events, inspect, mfa, xrefs};
use crate::{Cli, Command};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("fission-cli-test-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_sample_mfa(dir: &Path) -> PathBuf {
    let path = dir.join("sample.mfa");
    let hero = Object {
        object_type: 2,
        handle: 1,
        name: "Hero".into(),
        transparent: 1,
        ink_effect: 0,
        ink_effect_param: 0,
        anti_aliasing: 0,
        flags: 0x20,
        icon: 0,
        options: Options::default(),
        body: ObjectBody::Active(Box::default(), Some(Vec::new())),
    };
    let frame = Frame {
        name: "Level 1".into(),
        width: 640,
        height: 480,
        objects: vec![hero],
        ..Frame::default()
    };
    let mut wav = b"RIFF\x24\x00\x00\x00WAVE".to_vec();
    wav.extend_from_slice(&[0u8; 16]);
    let sound = Sound {
        handle: 7,
        stored_name: "jump".encode_utf16().chain([0]).collect(),
        data: Blob(wav),
        ..Sound::default()
    };
    let mfa = Mfa {
        header: Header {
            build: 296,
            name: "Sample".into(),
            ..Header::default()
        },
        sounds: vec![sound],
        frames: vec![FrameEntry::Frame(Box::new(frame))],
        ..Mfa::default()
    };
    fs::write(&path, mfa.to_bytes()).unwrap();
    path
}

fn write_minimal_ccn(dir: &Path) -> PathBuf {
    let path = dir.join("empty.ccn");
    let mut buf = Vec::new();
    buf.extend_from_slice(b"PAMU");
    buf.extend_from_slice(&770_u16.to_le_bytes());
    buf.extend_from_slice(&0_u16.to_le_bytes());
    buf.extend_from_slice(&3_u32.to_le_bytes());
    buf.extend_from_slice(&296_u32.to_le_bytes());
    // LAST chunk terminator (id=0x7F7F, flag=0, size=0)
    buf.extend_from_slice(&0x7F7F_u16.to_le_bytes());
    buf.extend_from_slice(&0_u16.to_le_bytes());
    buf.extend_from_slice(&0_u32.to_le_bytes());
    fs::write(&path, buf).unwrap();
    path
}

#[test]
fn xrefs_clap_enforces_single_target_and_parses_new_flags() {
    assert!(Cli::try_parse_from(["fission", "xrefs", "game.exe"]).is_err());
    assert!(
        Cli::try_parse_from([
            "fission",
            "xrefs",
            "game.exe",
            "--object",
            "1",
            "--fastloop",
            "x"
        ])
        .is_err()
    );
    assert!(
        Cli::try_parse_from([
            "fission", "xrefs", "game.exe", "--sample", "3", "--string", "hi"
        ])
        .is_err()
    );

    let cli = Cli::try_parse_from(["fission", "xrefs", "game.exe", "--sample", "42"]).unwrap();
    let Command::Xrefs(args) = cli.command else {
        panic!("expected xrefs command");
    };
    assert_eq!(xrefs::resolve_target(&args), Ok(XrefTarget::Sample(42)));

    let cli = Cli::try_parse_from([
        "fission",
        "xrefs",
        "game.exe",
        "--extension-ace",
        "32:7",
        "--show-events",
    ])
    .unwrap();
    let Command::Xrefs(args) = cli.command else {
        panic!("expected xrefs command");
    };
    assert!(args.show_events);
    assert_eq!(
        xrefs::resolve_target(&args),
        Ok(XrefTarget::ExtensionAce {
            object_type: 32,
            num: 7,
        })
    );

    let cli =
        Cli::try_parse_from(["fission", "xrefs", "game.exe", "--extension-ace", "bad"]).unwrap();
    let Command::Xrefs(args) = cli.command else {
        panic!("expected xrefs command");
    };
    assert!(xrefs::resolve_target(&args).is_err());
}

#[test]
fn mfa_subcommands_parse() {
    let cli = Cli::try_parse_from([
        "fission",
        "mfa",
        "events",
        "proj.mfa",
        "--frame",
        "0",
        "--extensions",
        "/tmp/ext",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Command::Mfa(mfa::Command::Events { .. })
    ));

    let cli = Cli::try_parse_from([
        "fission", "mfa", "build", "game.exe", "-o", "out.mfa", "--force",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Command::Mfa(mfa::Command::Build { force: true, .. })
    ));
}

#[test]
fn events_out_of_range_frame_errors_in_json_mode() {
    let dir = TempDir::new();
    let ccn = write_minimal_ccn(dir.path());
    assert!(events::events(&ccn, Some(999), true).is_err());
    assert!(events::events(&ccn, Some(999), false).is_err());

    let mfa_path = write_sample_mfa(dir.path());
    assert!(events::events(&mfa_path, Some(999), true).is_err());
    assert!(events::events(&mfa_path, Some(999), false).is_err());
    assert!(events::events(&mfa_path, Some(0), true).is_ok());
}

#[test]
fn top_level_commands_auto_detect_mfa() {
    let dir = TempDir::new();
    let mfa_path = write_sample_mfa(dir.path());

    inspect::info(&mfa_path, false).unwrap();
    inspect::info(&mfa_path, true).unwrap();
    inspect::frames(&mfa_path, false).unwrap();
    inspect::frames(&mfa_path, true).unwrap();
    inspect::objects(&mfa_path, Some("hero"), false).unwrap();
    inspect::objects(&mfa_path, Some("hero"), true).unwrap();
    events::events(&mfa_path, None, false).unwrap();
    events::events(&mfa_path, Some(0), false).unwrap();
    events::events(&mfa_path, Some(0), true).unwrap();

    let out_dir = dir.path().join("dump");
    dump::dump(&mfa_path, &out_dir, DumpOptions::default()).unwrap();
    assert!(out_dir.join("sounds").join("0007_jump.wav").is_file());

    // `fission mfa` subcommand delegates to the same shared implementations.
    mfa::run(mfa::Command::Frames {
        path: mfa_path.clone(),
        json: false,
    })
    .unwrap();
    mfa::run(mfa::Command::Dump {
        path: mfa_path,
        output: dir.path().join("mfa_dump"),
    })
    .unwrap();
    assert!(
        dir.path()
            .join("mfa_dump")
            .join("sounds")
            .join("0007_jump.wav")
            .is_file()
    );
}
