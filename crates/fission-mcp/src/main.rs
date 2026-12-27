// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

mod args;
mod error;
mod handlers;
mod session;
#[cfg(test)]
mod tests;
mod tools;

use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, ServiceExt, tool_handler};

use crate::tools::FissionServer;

#[allow(clippy::unused_async_trait_impl)]
#[tool_handler]
impl ServerHandler for FissionServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("fission-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Clickteam Fusion 2.5 / 2.5+ reverse-engineering MCP server. \
                 Call open_project(path) first. For .mfa files use list_frames, get_frame, get_events, search_events or get_project_sheet. Games also support objects, globals, extensions, \
                 paginated event sheets, and cross-references. Use extract_packed_binary to hand off \
                 bundled mmfs2.dll or .mfx extension DLLs to Ghidra MCP.",
            )
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let service = FissionServer::new()
        .serve(rmcp::transport::stdio_pipes())
        .await?;
    service.waiting().await?;
    Ok(())
}
