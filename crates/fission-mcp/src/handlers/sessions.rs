// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use rmcp::ErrorData as McpError;
use rmcp::model::CallToolResult;
use serde_json::json;

use crate::args::{OpenProjectArgs, ProjectIdArgs, ProjectSheetArgs};
use crate::error::{blocking, invalid, json_ok};
use crate::session::{Session, SessionStore};

pub async fn open_project(
    store: &SessionStore,
    args: OpenProjectArgs,
) -> Result<CallToolResult, McpError> {
    let path = args.path;
    let session = blocking(move || Session::open(&path)).await?;
    let (project_id, session) = store.insert(session)?;
    json_ok(&session.open_summary(&project_id))
}

pub fn list_projects(store: &SessionStore) -> Result<CallToolResult, McpError> {
    json_ok(&json!({ "projects": store.list_summaries()? }))
}

pub fn get_project_sheet(
    store: &SessionStore,
    args: &ProjectSheetArgs,
) -> Result<CallToolResult, McpError> {
    let session = store.get(&args.project_id)?;
    let source = session.source()?;
    let text = if let Some(index) = args.frame_index {
        let frame = source
            .frame(index)
            .ok_or_else(|| invalid("Missing or unreadable frame"))?;
        Some(source.format_events(frame))
    } else {
        source.format_global_events()
    };
    json_ok(&json!({ "pseudocode": text }))
}

pub fn close_project(
    store: &SessionStore,
    args: &ProjectIdArgs,
) -> Result<CallToolResult, McpError> {
    let removed = store.remove(&args.project_id)?;
    json_ok(&json!({ "closed": removed, "project_id": args.project_id }))
}
