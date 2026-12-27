// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::fs;
use std::path::Path;

use fission_core::chunks::chunk_id;
use fission_mfa::frame::Frame;
use fission_mfa::{FrameEntry, Mfa};
use rmcp::ErrorData as McpError;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use serde_json::{Value, json};

use crate::args::{
    AssetKind, EventsFormat, ExportAssetArgs, GetEventsArgs, OpenProjectArgs, ProjectIdArgs,
    ProjectSheetArgs, SearchEventsArgs,
};
use crate::tools::FissionServer;

fn response(result: Result<CallToolResult, McpError>) -> Value {
    serde_json::from_str(&result.unwrap().content[0].as_text().unwrap().text).unwrap()
}

async fn open(server: &FissionServer, path: &Path) -> Value {
    let args = OpenProjectArgs {
        path: path.to_string_lossy().into_owned(),
    };
    response(server.open_project(Parameters(args)).await)
}

fn minimal_ccn_with_sound() -> Vec<u8> {
    let mut ccn = Vec::new();
    ccn.extend_from_slice(b"PAMU");
    ccn.extend_from_slice(&770_u16.to_le_bytes());
    ccn.extend_from_slice(&0_u16.to_le_bytes());
    ccn.extend_from_slice(&3_u32.to_le_bytes());
    ccn.extend_from_slice(&296_u32.to_le_bytes());

    // Raw SoundBank with one uncompressed WAV sound (bank handle 8 -> ref handle 7).
    let mut payload: Vec<u8> = "beep\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
    payload.extend_from_slice(b"RIFF\x04\x00\x00\x00WAVE");
    let plen = payload.len() as u32;

    let mut bank = Vec::new();
    for word in [1_u32, 8, 0, 1, plen, 0, 0, 5, plen] {
        bank.extend_from_slice(&word.to_le_bytes());
    }
    bank.extend_from_slice(&payload);

    for (id, body) in [
        (chunk_id::SOUND_BANK, bank.as_slice()),
        (chunk_id::LAST, &[]),
    ] {
        ccn.extend_from_slice(&id.to_le_bytes());
        ccn.extend_from_slice(&0_u16.to_le_bytes());
        ccn.extend_from_slice(&(body.len() as u32).to_le_bytes());
        ccn.extend_from_slice(body);
    }
    ccn
}

#[tokio::test]
async fn project_sessions_preserve_frame_indices_and_close() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("sample.MFA");
    let project = Mfa {
        frames: vec![
            FrameEntry::Unread {
                bytes: vec![1, 2],
                reason: String::new(),
            },
            FrameEntry::Frame(Box::new(Frame {
                name: "Second".into(),
                ..Frame::default()
            })),
        ],
        ..Mfa::default()
    };
    fs::write(&file, project.to_bytes()).unwrap();
    let server = FissionServer::new();

    // Failed open must not consume a project ID.
    let missing = OpenProjectArgs {
        path: folder.path().join("missing.ccn").to_string_lossy().into(),
    };
    assert!(server.open_project(Parameters(missing)).await.is_err());

    let opened = open(&server, &file).await;
    let id = opened["project_id"].as_str().unwrap();
    assert_eq!(id, "proj-1");
    let args = || {
        Parameters(ProjectIdArgs {
            project_id: id.into(),
        })
    };
    assert_eq!(opened["summary"]["frame_count"], 2);
    assert_eq!(opened["summary"]["readable_frames"], 1);
    assert_eq!(
        response(server.list_frames(args()))["frames"][0]["index"],
        1
    );
    let sheet = |frame_index| {
        server.get_project_sheet(Parameters(ProjectSheetArgs {
            project_id: id.into(),
            frame_index: Some(frame_index),
        }))
    };
    assert!(sheet(0).is_err());
    assert!(
        response(sheet(1))["pseudocode"]
            .as_str()
            .unwrap()
            .contains("Second")
    );
    assert!(server.list_chunks(args()).is_err());
    assert_eq!(response(server.close_project(args()))["closed"], true);
    assert!(server.list_frames(args()).is_err());
}

#[tokio::test]
async fn export_asset_rejects_self_overwrite_and_invalid_inputs_without_creating_dirs() {
    let folder = tempfile::tempdir().unwrap();
    let ccn_path = folder.path().join("game.ccn");
    let original_bytes = minimal_ccn_with_sound();
    fs::write(&ccn_path, &original_bytes).unwrap();

    let server = FissionServer::new();
    let id = open(&server, &ccn_path).await["project_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let sound_args = |handle, out: &Path| {
        Parameters(ExportAssetArgs {
            project_id: id.clone(),
            kind: AssetKind::Sounds,
            index: None,
            handle: Some(handle),
            output_path: out.to_string_lossy().into_owned(),
        })
    };

    // Self-overwrite of the opened protected input must fail and leave the file untouched.
    let err = server
        .export_asset(sound_args(7, &ccn_path))
        .await
        .unwrap_err();
    assert!(err.message.contains("replace"), "unexpected error: {err:?}");
    assert_eq!(fs::read(&ccn_path).unwrap(), original_bytes);

    // Invalid asset kind is rejected at deserialization before touching the filesystem.
    let bogus_dir = folder.path().join("never_created_kind");
    assert!(
        serde_json::from_value::<ExportAssetArgs>(json!({
            "project_id": id,
            "kind": "bogus",
            "index": 0,
            "output_path": bogus_dir.join("out.bin").to_string_lossy(),
        }))
        .is_err()
    );
    assert!(!bogus_dir.exists());

    // Invalid handle must fail without creating parent directories.
    let missing_dir = folder.path().join("never_created_handle");
    assert!(
        server
            .export_asset(sound_args(999, &missing_dir.join("out.wav")))
            .await
            .is_err()
    );
    assert!(!missing_dir.exists());

    // Valid export by handle succeeds and writes the decoded audio bytes.
    let out_file = folder.path().join("nested").join("beep.wav");
    let exported = response(server.export_asset(sound_args(7, &out_file)).await);
    assert_eq!(exported["kind"], "sound");
    assert_eq!(exported["handle"], 7);
    assert_eq!(exported["detected_extension"], "wav");
    assert_eq!(fs::read(&out_file).unwrap(), b"RIFF\x04\x00\x00\x00WAVE");
}

#[tokio::test]
async fn search_events_with_zero_limit() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("sample.mfa");
    let project = Mfa {
        frames: vec![FrameEntry::Frame(Box::new(Frame {
            name: "Main".into(),
            ..Frame::default()
        }))],
        ..Mfa::default()
    };
    fs::write(&file, project.to_bytes()).unwrap();

    let server = FissionServer::new();
    let id = open(&server, &file).await["project_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let search = |frame_index| {
        Parameters(SearchEventsArgs {
            project_id: id.clone(),
            query: "anything".into(),
            frame_index: Some(frame_index),
            limit: 0,
        })
    };

    let res = response(server.search_events(search(0)).await);
    assert_eq!(res["match_count"], 0);
    assert_eq!(res["matches"], json!([]));
    // Invalid frame_index must still error even when limit is 0.
    assert!(server.search_events(search(99)).await.is_err());
}

#[test]
fn typed_arg_enums_and_tool_schemas() {
    let parsed = |v| serde_json::from_value::<GetEventsArgs>(v);
    assert_eq!(
        parsed(json!({ "project_id": "p", "frame_index": 0 }))
            .unwrap()
            .format,
        EventsFormat::Text
    );
    assert_eq!(
        parsed(json!({ "project_id": "p", "frame_index": 0, "format": "json" }))
            .unwrap()
            .format,
        EventsFormat::Json
    );
    for bogus in ["xml", "yaml", "TEXT", "JSON", ""] {
        assert!(
            parsed(json!({ "project_id": "p", "frame_index": 0, "format": bogus })).is_err(),
            "expected '{bogus}' to be rejected"
        );
    }

    for (raw, expected) in [
        ("image", AssetKind::Images),
        ("images", AssetKind::Images),
        ("sound", AssetKind::Sounds),
        ("sounds", AssetKind::Sounds),
    ] {
        assert_eq!(
            serde_json::from_value::<AssetKind>(json!(raw)).unwrap(),
            expected
        );
    }
    assert!(serde_json::from_value::<AssetKind>(json!("music")).is_err());

    let tools = FissionServer::tool_router().list_all();
    assert_eq!(tools.len(), 21);
    let get_frame = tools.iter().find(|t| t.name == "get_frame").unwrap();
    let props = get_frame.input_schema["properties"].as_object().unwrap();
    assert!(props.contains_key("offset") && props.contains_key("limit"));
}
