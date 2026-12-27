// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{ErrorData as McpError, tool, tool_router};

use crate::args::{
    ExportAssetArgs, ExtractBinaryArgs, FindXrefsArgs, FrameArgs, GetEventsArgs, GetObjectArgs,
    GetShaderArgs, InspectRawChunkArgs, ListAssetsArgs, ListObjectsArgs, OpenProjectArgs,
    ProjectIdArgs, ProjectSheetArgs, SearchEventsArgs,
};
use crate::handlers::{assets, events, inspect, sessions};
use crate::session::SessionStore;

#[derive(Clone)]
pub struct FissionServer {
    pub(crate) sessions: SessionStore,
    #[expect(dead_code, reason = "dispatched via rmcp #[tool_handler] macro")]
    pub(crate) tool_router: ToolRouter<Self>,
}

impl FissionServer {
    pub fn new() -> Self {
        Self {
            sessions: SessionStore::new(),
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router(vis = "pub(crate)")]
impl FissionServer {
    #[tool(
        description = "Open a Fusion game or .mfa project. Projects support frame layouts, event sheets and event search."
    )]
    pub(crate) async fn open_project(
        &self,
        Parameters(args): Parameters<OpenProjectArgs>,
    ) -> Result<CallToolResult, McpError> {
        sessions::open_project(&self.sessions, args).await
    }

    #[tool(description = "List all currently open Clickteam project sessions.")]
    pub(crate) fn list_projects(&self) -> Result<CallToolResult, McpError> {
        sessions::list_projects(&self.sessions)
    }

    #[tool(
        description = "Read a complete .mfa frame sheet with object behaviors, or omit frame_index for global events."
    )]
    pub(crate) fn get_project_sheet(
        &self,
        Parameters(args): Parameters<ProjectSheetArgs>,
    ) -> Result<CallToolResult, McpError> {
        sessions::get_project_sheet(&self.sessions, &args)
    }

    #[tool(description = "Close an open Clickteam project session and release its memory mapping.")]
    pub(crate) fn close_project(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        sessions::close_project(&self.sessions, &args)
    }

    #[tool(
        description = "List all frames in an open Clickteam project with dimensions, layer/instance/event counts."
    )]
    pub(crate) fn list_frames(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        inspect::list_frames(&self.sessions, &args)
    }

    #[tool(
        description = "Get a frame's layout: layers, qualifiers, and a page of the placed object instances in drawing order within their layer (with resolved names)."
    )]
    pub(crate) fn get_frame(
        &self,
        Parameters(args): Parameters<FrameArgs>,
    ) -> Result<CallToolResult, McpError> {
        inspect::get_frame(&self.sessions, &args)
    }

    #[tool(
        description = "List objects defined in the project with optional substring filter and pagination."
    )]
    pub(crate) fn list_objects(
        &self,
        Parameters(args): Parameters<ListObjectsArgs>,
    ) -> Result<CallToolResult, McpError> {
        inspect::list_objects(&self.sessions, &args)
    }

    #[tool(
        description = "Get full metadata for a single object by handle: alterable values/strings, flags, qualifiers, initial text/counter, and appearance. Animation frames are image handles for export_asset."
    )]
    pub(crate) fn get_object(
        &self,
        Parameters(args): Parameters<GetObjectArgs>,
    ) -> Result<CallToolResult, McpError> {
        inspect::get_object(&self.sessions, &args)
    }

    #[tool(
        description = "List all Global Values and Global Strings with their names and initial values."
    )]
    pub(crate) fn list_globals(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        inspect::list_globals(&self.sessions, &args)
    }

    #[tool(
        description = "List all Clickteam .mfx extensions referenced by the project, PackData availability, and any auto-extracted ACE schemas."
    )]
    pub(crate) fn list_extensions(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        inspect::list_extensions(&self.sessions, &args)
    }

    #[tool(
        description = "Read paginated events from a frame's Event Sheet as readable pseudocode (format='text') or structured AST (format='json')."
    )]
    pub(crate) fn get_events(
        &self,
        Parameters(args): Parameters<GetEventsArgs>,
    ) -> Result<CallToolResult, McpError> {
        events::get_events(&self.sessions, &args)
    }

    #[tool(
        description = "Search across formatted event sheets (one frame or all frames) for a case-insensitive substring."
    )]
    pub(crate) async fn search_events(
        &self,
        Parameters(args): Parameters<SearchEventsArgs>,
    ) -> Result<CallToolResult, McpError> {
        events::search_events(&self.sessions, args).await
    }

    #[tool(
        description = "Find cross-references across all frames for a global_value, global_string, object, fastloop, sample, extension_ace ('otype:num'), or string."
    )]
    pub(crate) fn find_xrefs(
        &self,
        Parameters(args): Parameters<FindXrefsArgs>,
    ) -> Result<CallToolResult, McpError> {
        events::find_xrefs(&self.sessions, &args)
    }

    #[tool(
        description = "List all fastloop names referenced in Start Loop / On Loop events across the project."
    )]
    pub(crate) fn list_fastloops(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        inspect::list_fastloops(&self.sessions, &args)
    }

    #[tool(
        description = "List packed native binaries (mmfs2.dll, *.mfx), embedded binary files, and shaders."
    )]
    pub(crate) fn list_packed_files(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        inspect::list_packed_files(&self.sessions, &args)
    }

    #[tool(
        description = "List the project's top-level CCN chunks, for low-level format inspection with inspect_raw_chunk."
    )]
    pub(crate) fn list_chunks(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        inspect::list_chunks(&self.sessions, &args)
    }

    #[tool(
        description = "Extract a bundled native binary (mmfs2.dll or *.mfx extension DLL) from PackData to disk for Ghidra MCP analysis."
    )]
    pub(crate) async fn extract_packed_binary(
        &self,
        Parameters(args): Parameters<ExtractBinaryArgs>,
    ) -> Result<CallToolResult, McpError> {
        assets::extract_packed_binary(&self.sessions, args).await
    }

    #[tool(description = "Read a shader's HLSL source code and parameter list from ShaderBank.")]
    pub(crate) fn get_shader(
        &self,
        Parameters(args): Parameters<GetShaderArgs>,
    ) -> Result<CallToolResult, McpError> {
        inspect::get_shader(&self.sessions, &args)
    }

    #[tool(
        description = "List indexed images or sounds in the project lazily (paginated) without decoding pixel/audio payloads."
    )]
    pub(crate) fn list_assets(
        &self,
        Parameters(args): Parameters<ListAssetsArgs>,
    ) -> Result<CallToolResult, McpError> {
        assets::list_assets(&self.sessions, &args)
    }

    #[tool(
        description = "Decode and export a single image (as PNG) or sound (as WAV/OGG/MP3) on demand to disk."
    )]
    pub(crate) async fn export_asset(
        &self,
        Parameters(args): Parameters<ExportAssetArgs>,
    ) -> Result<CallToolResult, McpError> {
        assets::export_asset(&self.sessions, args).await
    }

    #[tool(
        description = "Decode a top-level CCN chunk and return its size and hex/ASCII preview for low-level format inspection."
    )]
    pub(crate) async fn inspect_raw_chunk(
        &self,
        Parameters(args): Parameters<InspectRawChunkArgs>,
    ) -> Result<CallToolResult, McpError> {
        assets::inspect_raw_chunk(&self.sessions, args).await
    }
}
