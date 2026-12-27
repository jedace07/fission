// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use fission_core::format::format_color;
use rmcp::ErrorData as McpError;
use rmcp::model::CallToolResult;
use serde_json::{Value, json};

use crate::args::{FrameArgs, GetObjectArgs, GetShaderArgs, ListObjectsArgs, ProjectIdArgs};
use crate::error::{invalid, json_ok};
use crate::session::SessionStore;

pub fn list_frames(store: &SessionStore, args: &ProjectIdArgs) -> Result<CallToolResult, McpError> {
    let proj = store.get(&args.project_id)?;
    let frames: Vec<Value> = proj
        .frames()
        .map(|sheet| {
            let f = sheet.frame();
            json!({
                "index": f.index,
                "handle": f.handle,
                "name": f.name,
                "width": f.width,
                "height": f.height,
                "layer_count": f.layers.len(),
                "instance_count": f.instances.len(),
                "event_count": sheet.events().events.len(),
                "qualifier_count": sheet.events().qualifiers.len(),
            })
        })
        .collect();
    json_ok(&json!({ "frames": frames }))
}

pub fn get_frame(store: &SessionStore, args: &FrameArgs) -> Result<CallToolResult, McpError> {
    let proj = store.get(&args.project_id)?;
    let sheet = proj.frame(args.frame_index)?;
    let frame = sheet.frame();

    let needle = args.filter.as_deref().unwrap_or_default().to_lowercase();
    let matching: Vec<_> = frame
        .instances
        .iter()
        .map(|inst| {
            (
                inst,
                sheet.object(inst.object_info).map(|o| o.name.as_str()),
            )
        })
        .filter(|(_, name)| {
            needle.is_empty() || name.is_some_and(|n| n.to_lowercase().contains(&needle))
        })
        .collect();
    let instances: Vec<Value> = args
        .page
        .slice(&matching, 100, 1000)
        .iter()
        .map(|(inst, name)| {
            json!({
                "handle": inst.handle,
                "object_info": inst.object_info,
                "object_name": name,
                "x": inst.x,
                "y": inst.y,
                "layer": inst.layer,
            })
        })
        .collect();

    json_ok(&json!({
        "index": frame.index,
        "handle": frame.handle,
        "name": frame.name,
        "width": frame.width,
        "height": frame.height,
        "background_color": format_color(frame.background_color),
        "layers": frame.layers,
        "instance_total": matching.len(),
        "offset": args.page.offset,
        "instances": instances,
        "qualifiers": sheet.events().qualifiers,
        "event_count": sheet.events().events.len(),
    }))
}

pub fn list_objects(
    store: &SessionStore,
    args: &ListObjectsArgs,
) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    let needle = args.filter.as_deref().unwrap_or_default().to_lowercase();
    let filtered: Vec<_> = proj
        .objects()
        .iter()
        .filter(|o| o.matches_query(&needle))
        .collect();
    let total = filtered.len();
    let page: Vec<Value> = args
        .page
        .slice(&filtered, 100, 500)
        .iter()
        .map(|o| {
            json!({
                "handle": o.handle,
                "object_type": o.object_type,
                "type_name": o.type_name,
                "name": o.name,
                "alterable_value_count": o.alterable_values.len(),
                "alterable_string_count": o.alterable_strings.len(),
                "counter_initial": o.counter_initial,
            })
        })
        .collect();
    json_ok(&json!({ "total": total, "offset": args.page.offset, "objects": page }))
}

pub fn get_object(store: &SessionStore, args: &GetObjectArgs) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    let obj = proj
        .object_by_handle(args.handle)
        .ok_or_else(|| invalid(format!("object handle {} not found", args.handle)))?;
    json_ok(obj)
}

pub fn list_globals(
    store: &SessionStore,
    args: &ProjectIdArgs,
) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    json_ok(&json!({
        "global_values": proj.global_values(),
        "global_strings": proj.global_strings(),
    }))
}

pub fn list_extensions(
    store: &SessionStore,
    args: &ProjectIdArgs,
) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    let rows: Vec<Value> = proj
        .extension_reports()
        .into_iter()
        .map(|r| {
            let schema = r.schema_source.map(|source| {
                json!({
                    "source": source,
                    "conditions": r.conditions,
                    "actions": r.actions,
                    "expressions": r.expressions,
                })
            });
            json!({
                "handle": r.extension.handle,
                "object_type": r.extension.object_type,
                "name": r.extension.name,
                "sub_type": r.extension.sub_type,
                "packed_in_exe": r.packed_in_exe,
                "ace_schema": schema,
            })
        })
        .collect();
    json_ok(&json!({ "extensions": rows }))
}

pub fn list_fastloops(
    store: &SessionStore,
    args: &ProjectIdArgs,
) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    json_ok(&json!({ "fastloops": proj.xrefs().fastloop_names() }))
}

pub fn list_packed_files(
    store: &SessionStore,
    args: &ProjectIdArgs,
) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    let shaders: Vec<Value> = proj
        .shaders()
        .iter()
        .map(|s| {
            json!({
                "index": s.index,
                "name": s.name,
                "source_len": s.source.as_ref().map(String::len),
                "bytecode_variants": s.bytecode.len(),
                "uses_background": s.uses_background,
                "reflection": s.reflection,
                "parameter_count": s.parameters.len(),
            })
        })
        .collect();
    json_ok(&json!({
        "packed_files": proj.package().packed_files(),
        "binary_files": proj.binary_files(),
        "shaders": shaders,
    }))
}

pub fn list_chunks(store: &SessionStore, args: &ProjectIdArgs) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    json_ok(&json!({ "chunks": proj.package().chunks() }))
}

pub fn get_shader(store: &SessionStore, args: &GetShaderArgs) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    let shader = proj
        .shaders()
        .get(args.index)
        .ok_or_else(|| invalid(format!("shader index {} out of range", args.index)))?;
    json_ok(shader)
}
