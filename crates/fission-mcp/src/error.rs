// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::borrow::Cow;

use fission_core::error::FissionError;
use rmcp::ErrorData as McpError;
use rmcp::model::{CallToolResult, ContentBlock};
use serde::Serialize;

pub fn invalid(msg: impl Into<Cow<'static, str>>) -> McpError {
    McpError::invalid_params(msg, None)
}

pub fn internal(msg: impl Into<Cow<'static, str>>) -> McpError {
    McpError::internal_error(msg, None)
}

pub fn export_err(err: FissionError) -> McpError {
    match err {
        FissionError::Unsupported(msg) => invalid(msg),
        other => internal(other.to_string()),
    }
}

pub fn json_ok(value: &impl Serialize) -> Result<CallToolResult, McpError> {
    // Indentation would only cost the client tokens.
    let text = serde_json::to_string(value).map_err(|e| internal(e.to_string()))?;
    Ok(CallToolResult::success(vec![ContentBlock::text(text)]))
}

pub async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, McpError> + Send + 'static,
) -> Result<T, McpError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| internal(format!("blocking task failed: {e}")))?
}
