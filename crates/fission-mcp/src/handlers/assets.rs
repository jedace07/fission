// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::fmt::Write;
use std::path::PathBuf;

use fission_core::export::write_file_atomic;
use rmcp::ErrorData as McpError;
use rmcp::model::CallToolResult;
use serde_json::json;

use crate::args::{
    AssetKind, ExportAssetArgs, ExtractBinaryArgs, InspectRawChunkArgs, ListAssetsArgs,
};
use crate::error::{blocking, export_err, internal, invalid, json_ok};
use crate::session::SessionStore;

pub fn list_assets(
    store: &SessionStore,
    args: &ListAssetsArgs,
) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    match args.kind {
        AssetKind::Images => {
            let all = proj.image_entries();
            let page = args.page.slice(all, 100, 500);
            json_ok(&json!({
                "kind": "images",
                "total": all.len(),
                "offset": args.page.offset,
                "items": page,
            }))
        }
        AssetKind::Sounds => {
            let all = proj.sound_entries();
            let page = args.page.slice(all, 100, 500);
            json_ok(&json!({
                "kind": "sounds",
                "total": all.len(),
                "offset": args.page.offset,
                "items": page,
            }))
        }
    }
}

pub async fn export_asset(
    store: &SessionStore,
    args: ExportAssetArgs,
) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    blocking(move || {
        let index = match (args.index, args.handle) {
            (Some(index), None) => index,
            (None, Some(handle)) => match args.kind {
                AssetKind::Images => proj.image_index(handle),
                AssetKind::Sounds => proj.sound_index(handle),
            }
            .ok_or_else(|| invalid(format!("no {} has handle {handle}", args.kind.singular())))?,
            _ => return Err(invalid("give either index or handle, but not both")),
        };

        let dest = PathBuf::from(&args.output_path);
        match args.kind {
            AssetKind::Images => {
                let img = proj
                    .decode_image_by_index(index)
                    .map_err(|e| invalid(e.to_string()))?;
                let png = img.to_png_bytes().map_err(|e| internal(e.to_string()))?;
                write_file_atomic(&dest, &png, &proj.protected_paths(), true)
                    .map_err(export_err)?;
                json_ok(&json!({
                    "kind": "image",
                    "handle": img.handle,
                    "width": img.width,
                    "height": img.height,
                    "bytes_written": png.len(),
                    "output_path": dest.display().to_string(),
                }))
            }
            AssetKind::Sounds => {
                let snd = proj
                    .decode_sound_by_index(index)
                    .map_err(|e| invalid(e.to_string()))?;
                write_file_atomic(&dest, &snd.data, &proj.protected_paths(), true)
                    .map_err(export_err)?;
                json_ok(&json!({
                    "kind": "sound",
                    "handle": snd.handle,
                    "name": snd.name,
                    "detected_extension": snd.extension,
                    "bytes_written": snd.data.len(),
                    "output_path": dest.display().to_string(),
                }))
            }
        }
    })
    .await
}

pub async fn extract_packed_binary(
    store: &SessionStore,
    args: ExtractBinaryArgs,
) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    blocking(move || {
        let entry = proj
            .package()
            .container()
            .find_packed_file(&args.name)
            .ok_or_else(|| {
                invalid(format!(
                    "packed binary '{}' not found in PackData",
                    args.name
                ))
            })?;
        let data = proj
            .package()
            .container()
            .extract_packed_file(entry)
            .map_err(|e| internal(e.to_string()))?;
        let dest = PathBuf::from(&args.output_path);
        write_file_atomic(&dest, &data, &proj.protected_paths(), true).map_err(export_err)?;
        json_ok(&json!({
            "extracted": entry.name,
            "output_path": dest.display().to_string(),
            "bytes_written": data.len(),
            "was_compressed": entry.compressed,
        }))
    })
    .await
}

pub async fn inspect_raw_chunk(
    store: &SessionStore,
    args: InspectRawChunkArgs,
) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    blocking(move || {
        let entry = proj
            .package()
            .chunks()
            .get(args.chunk_index)
            .ok_or_else(|| invalid(format!("chunk_index {} out of range", args.chunk_index)))?;
        let data = proj
            .package()
            .read_chunk(entry)
            .map_err(|e| internal(e.to_string()))?;
        let preview_len = data.len().min(args.max_bytes.min(4096));
        let slice = &data[..preview_len];
        let mut hex = String::with_capacity(slice.len() * 2);
        for &b in slice {
            let _ = write!(hex, "{b:02x}");
        }
        let ascii: String = slice
            .iter()
            .map(|&b| {
                if b.is_ascii_graphic() || b == b' ' {
                    b as char
                } else {
                    '.'
                }
            })
            .collect();
        json_ok(&json!({
            "chunk": entry,
            "decoded_size": data.len(),
            "preview_bytes": preview_len,
            "hex": hex,
            "ascii": ascii,
        }))
    })
    .await
}
