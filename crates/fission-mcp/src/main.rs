mod session;

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use fission_core::Project;
use fission_core::format::format_event;
use fission_core::xref::XrefTarget;
use fission_mfa::view::SourceProject;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData as McpError, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use session::Session;

#[derive(Clone)]
struct FissionServer {
    projects: Arc<RwLock<HashMap<String, Arc<Session>>>>,
    next_id: Arc<AtomicU64>,
    #[expect(dead_code, reason = "dispatched via rmcp #[tool_handler] macro")]
    tool_router: ToolRouter<Self>,
}

impl FissionServer {
    fn new() -> Self {
        Self {
            projects: Arc::new(RwLock::new(HashMap::new())),
            next_id: Arc::new(AtomicU64::new(1)),
            tool_router: Self::tool_router(),
        }
    }

    fn get_project(&self, project_id: &str) -> Result<Arc<Project>, McpError> {
        match self.session(project_id)?.as_ref() {
            Session::Game(p) => Ok(Arc::clone(p)),
            Session::Source(..) => Err(McpError::invalid_params(
                "This tool requires a compiled game. For .mfa files use list_frames, get_frame, get_events, search_events or get_project_sheet.",
                None,
            )),
        }
    }

    fn session(&self, project_id: &str) -> Result<Arc<Session>, McpError> {
        let guard = self
            .projects
            .read()
            .map_err(|_| McpError::internal_error("project lock poisoned", None))?;
        guard.get(project_id).cloned().ok_or_else(|| {
            McpError::invalid_params(
                format!("unknown project_id '{project_id}'; call open_project first"),
                None,
            )
        })
    }
}

fn json_ok(value: &Value) -> Result<CallToolResult, McpError> {
    // Indentation would only cost the client tokens.
    let text =
        serde_json::to_string(value).map_err(|e| McpError::internal_error(e.to_string(), None))?;
    Ok(CallToolResult::success(vec![ContentBlock::text(text)]))
}

#[derive(Debug, Deserialize, JsonSchema)]
struct OpenProjectArgs {
    /// Absolute path to a Clickteam Fusion `.exe`, `.dat`, `.ccn`, or `.mfa` file.
    path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ProjectIdArgs {
    /// Session ID returned by `open_project`.
    project_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct FrameArgs {
    project_id: String,
    /// Zero-based frame index.
    frame_index: usize,
    /// Only list instances of objects whose name contains this, ignoring case.
    filter: Option<String>,
    /// First instance to return.
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_limit_100")]
    limit: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListObjectsArgs {
    project_id: String,
    /// Optional case-insensitive substring filter matching object name or type.
    filter: Option<String>,
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_limit_100")]
    limit: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct GetObjectArgs {
    project_id: String,
    /// Object handle (`ObjectInfo` ID).
    handle: u16,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ProjectSheetArgs {
    project_id: String,
    /// Omit to read global events.
    frame_index: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct GetEventsArgs {
    project_id: String,
    frame_index: usize,
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_limit_50")]
    limit: usize,
    /// Output format: `"text"` (default, readable pseudocode) or `"json"` (raw AST).
    #[serde(default = "default_text_format")]
    format: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SearchEventsArgs {
    project_id: String,
    /// Case-insensitive substring to search across formatted event lines.
    query: String,
    /// Optional frame index to restrict search to a single frame.
    frame_index: Option<usize>,
    #[serde(default = "default_limit_50")]
    limit: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct FindXrefsArgs {
    project_id: String,
    /// Target kind: `"global_value"`, `"global_string"`, `"object"`, `"fastloop"`, `"sample"`, `"extension_ace"`, or `"string"`.
    kind: String,
    /// Target identifier (integer index/handle, loop/string text, or `"object_type:num"` for `extension_ace`).
    target: String,
    /// Include formatted event pseudocode for each hit.
    #[serde(default = "default_true")]
    include_events: bool,
    #[serde(default = "default_limit_50")]
    limit: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ExtractBinaryArgs {
    project_id: String,
    /// Case-insensitive filename inside `PackData` (e.g. `mmfs2.dll`, `DRPC.mfx`).
    name: String,
    /// Absolute destination path on disk where the extracted binary should be written.
    output_path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct GetShaderArgs {
    project_id: String,
    /// Zero-based shader index in `ShaderBank`.
    index: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListAssetsArgs {
    project_id: String,
    /// Asset kind: `"images"` or `"sounds"`.
    kind: String,
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_limit_100")]
    limit: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ExportAssetArgs {
    project_id: String,
    /// Asset kind: `"image"` (writes PNG) or `"sound"` (writes WAV/OGG/MP3).
    kind: String,
    /// Zero-based index from `list_assets`. Give either this or `handle`.
    index: Option<usize>,
    /// Handle that objects and events refer to the asset by, such as an animation frame.
    handle: Option<u32>,
    /// Destination file path on disk.
    output_path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct InspectRawChunkArgs {
    project_id: String,
    /// Top-level chunk index from `list_chunks`.
    chunk_index: usize,
    #[serde(default = "default_hex_bytes")]
    max_bytes: usize,
}

const fn default_limit_50() -> usize {
    50
}

const fn default_limit_100() -> usize {
    100
}

const fn default_hex_bytes() -> usize {
    256
}

const fn default_true() -> bool {
    true
}

fn default_text_format() -> String {
    "text".to_string()
}

#[tool_router]
impl FissionServer {
    #[tool(
        description = "Open a Fusion game or .mfa project. Projects support frame layouts, event sheets and event search."
    )]
    fn open_project(
        &self,
        Parameters(args): Parameters<OpenProjectArgs>,
    ) -> Result<CallToolResult, McpError> {
        let id_num = self.next_id.fetch_add(1, Ordering::Relaxed);
        let project_id = format!("proj-{id_num}");

        let path = std::path::Path::new(&args.path);
        let (session, response) = if SourceProject::matches(path) {
            let source = SourceProject::open(path)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            let total: usize = source
                .view
                .frames()
                .iter()
                .map(|f| f.sheet.events.events.len())
                .sum();
            let response = json!({
                "project_id": project_id,
                "format": "mfa",
                "summary": {
                    "app_name": source.name,
                    "source_path": path,
                    "build": source.build,
                    "frame_count": source.frame_count,
                    "readable_frames": source.view.frames().len(),
                },
                "total_event_count": total,
            });
            (Session::Source(args.path, Box::new(source)), response)
        } else {
            let project = Project::open(&args.path).map_err(|e| {
                McpError::invalid_params(format!("failed to open '{}': {e}", args.path), None)
            })?;
            let summary = project.summary();
            let total_events: usize = project.frames().iter().map(|f| f.events.events.len()).sum();

            let response = json!({
                "project_id": project_id,
                "summary": summary,
                "app_header": project.app_header(),
                "object_count": project.objects().len(),
                "extension_count": project.extensions().len(),
                "extracted_ace_schema_count": project.ace_db().extension_schemas().len(),
                "global_value_count": project.global_values().len(),
                "global_string_count": project.global_strings().len(),
                "shader_count": project.shaders().len(),
                "image_count": project.image_entries().len(),
                "sound_count": project.sound_entries().len(),
                "binary_file_count": project.binary_files().len(),
                "total_event_count": total_events,
                "fastloop_count": project.xrefs().fastloop_names().len(),
            });

            (Session::Game(Arc::new(project)), response)
        };
        let mut guard = self
            .projects
            .write()
            .map_err(|_| McpError::internal_error("project lock poisoned", None))?;
        guard.insert(project_id, Arc::new(session));

        json_ok(&response)
    }

    #[tool(description = "List all currently open Clickteam project sessions.")]
    fn list_projects(&self) -> Result<CallToolResult, McpError> {
        let guard = self
            .projects
            .read()
            .map_err(|_| McpError::internal_error("project lock poisoned", None))?;
        let list: Vec<Value> = guard
            .iter()
            .map(|(id, p)| {
                let p = match p.as_ref() {
                    Session::Game(p) => p,
                    Session::Source(path, p) => {
                        return json!({
                            "project_id": id,
                            "source_path": path,
                            "app_name": p.name,
                            "build": p.build,
                            "frames": p.frame_count,
                            "format": "mfa",
                        });
                    }
                };
                let s = p.summary();
                json!({
                    "project_id": id,
                    "source_path": s.source_path,
                    "app_name": s.app_name,
                    "build": s.ccn_header.product_build,
                    "frames": s.frame_count,
                })
            })
            .collect();
        json_ok(&json!({ "projects": list }))
    }

    #[tool(
        description = "Read a complete .mfa frame sheet with object behaviors, or omit frame_index for global events."
    )]
    fn get_project_sheet(
        &self,
        Parameters(args): Parameters<ProjectSheetArgs>,
    ) -> Result<CallToolResult, McpError> {
        let session = self.session(&args.project_id)?;
        let Session::Source(_, source) = session.as_ref() else {
            return Err(McpError::invalid_params(
                "This tool requires an .mfa project",
                None,
            ));
        };
        let text = if let Some(index) = args.frame_index {
            let frame = source
                .view
                .frames()
                .iter()
                .find(|f| f.frame.index == index)
                .ok_or_else(|| McpError::invalid_params("Missing or unreadable frame", None))?;
            Some(source.view.format_events(frame))
        } else {
            source.view.format_global_events()
        };
        json_ok(&json!({"pseudocode":text}))
    }

    #[tool(description = "Close an open Clickteam project session and release its memory mapping.")]
    fn close_project(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        let mut guard = self
            .projects
            .write()
            .map_err(|_| McpError::internal_error("project lock poisoned", None))?;
        let removed = guard.remove(&args.project_id).is_some();
        json_ok(&json!({ "closed": removed, "project_id": args.project_id }))
    }

    #[tool(
        description = "List all frames in an open Clickteam project with dimensions, layer/instance/event counts."
    )]
    fn list_frames(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.session(&args.project_id)?;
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

    #[tool(
        description = "Get a frame's layout: layers, qualifiers, and a page of the placed object instances in drawing order within their layer (with resolved names)."
    )]
    fn get_frame(
        &self,
        Parameters(args): Parameters<FrameArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.session(&args.project_id)?;
        let sheet = proj.frame(args.frame_index)?;
        let frame = sheet.frame();

        let needle = args.filter.unwrap_or_default().to_lowercase();
        let matching: Vec<_> = frame
            .instances
            .iter()
            .map(|inst| {
                let object = sheet.object(inst.object_info);
                (inst, object.map(|o| o.name.as_str()))
            })
            .filter(|(_, name)| {
                needle.is_empty() || name.is_some_and(|n| n.to_lowercase().contains(&needle))
            })
            .collect();
        let instances: Vec<Value> = matching
            .iter()
            .skip(args.offset)
            .take(args.limit.min(1000))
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
        // Stored as 0x00BBGGRR.
        let [red, green, blue, _] = frame.background_color.to_le_bytes();
        json_ok(&json!({
            "index": frame.index,
            "handle": frame.handle,
            "name": frame.name,
            "width": frame.width,
            "height": frame.height,
            "background_color": format!("#{red:02x}{green:02x}{blue:02x}"),
            "layers": frame.layers,
            "instance_total": matching.len(),
            "offset": args.offset,
            "instances": instances,
            "qualifiers": sheet.events().qualifiers,
            "event_count": sheet.events().events.len(),
        }))
    }

    #[tool(
        description = "List objects defined in the project with optional substring filter and pagination."
    )]
    fn list_objects(
        &self,
        Parameters(args): Parameters<ListObjectsArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        let needle = args.filter.as_deref().map(str::to_ascii_lowercase);
        let filtered: Vec<_> = proj
            .objects()
            .iter()
            .filter(|o| {
                needle.as_ref().is_none_or(|n| {
                    o.name.to_ascii_lowercase().contains(n)
                        || o.type_name.to_ascii_lowercase().contains(n)
                })
            })
            .collect();
        let total = filtered.len();
        let page: Vec<Value> = filtered
            .into_iter()
            .skip(args.offset)
            .take(args.limit.min(500))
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
        json_ok(&json!({ "total": total, "offset": args.offset, "objects": page }))
    }

    #[tool(
        description = "Get full metadata for a single object by handle: alterable values/strings, flags, qualifiers, initial text/counter, and appearance. Animation frames are image handles for export_asset."
    )]
    fn get_object(
        &self,
        Parameters(args): Parameters<GetObjectArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        let obj = proj.object_by_handle(args.handle).ok_or_else(|| {
            McpError::invalid_params(format!("object handle {} not found", args.handle), None)
        })?;
        json_ok(
            &serde_json::to_value(obj)
                .map_err(|e| McpError::internal_error(e.to_string(), None))?,
        )
    }

    #[tool(
        description = "List all Global Values and Global Strings with their names and initial values."
    )]
    fn list_globals(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        json_ok(&json!({
            "global_values": proj.global_values(),
            "global_strings": proj.global_strings(),
        }))
    }

    #[tool(
        description = "List all Clickteam .mfx extensions referenced by the project, PackData availability, and any auto-extracted ACE schemas."
    )]
    fn list_extensions(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        let schemas = proj.ace_db().extension_schemas();
        let rows: Vec<Value> = proj
            .extensions()
            .iter()
            .map(|ext| {
                let mfx = ext.module_name();
                let packed = proj.package().container().find_packed_file(&mfx).is_some();
                let schema = schemas.get(&ext.object_type).map(|s| {
                    json!({
                        "source": s.source,
                        "conditions": s.conditions.len(),
                        "actions": s.actions.len(),
                        "expressions": s.expressions.len(),
                    })
                });
                json!({
                    "handle": ext.handle,
                    "object_type": ext.object_type,
                    "name": ext.name,
                    "sub_type": ext.sub_type,
                    "packed_in_exe": packed,
                    "ace_schema": schema,
                })
            })
            .collect();
        json_ok(&json!({ "extensions": rows }))
    }

    #[tool(
        description = "Read paginated events from a frame's Event Sheet as readable pseudocode (format='text') or structured AST (format='json')."
    )]
    fn get_events(
        &self,
        Parameters(args): Parameters<GetEventsArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.session(&args.project_id)?;
        let sheet = proj.frame(args.frame_index)?;
        let frame = sheet.frame();

        let total = sheet.events().events.len();
        let limit = args.limit.min(200);
        let slice = sheet.events().events.iter().skip(args.offset).take(limit);

        if args.format.eq_ignore_ascii_case("json") {
            let items: Vec<_> = slice.collect();
            json_ok(&json!({
                "frame_index": frame.index,
                "frame_name": frame.name,
                "total_events": total,
                "offset": args.offset,
                "events": items,
            }))
        } else {
            let mut text = String::new();
            for ev in slice {
                text.push_str(&sheet.render(ev));
            }
            json_ok(&json!({
                "frame_index": frame.index,
                "frame_name": frame.name,
                "total_events": total,
                "offset": args.offset,
                "returned": total.saturating_sub(args.offset).min(limit),
                "pseudocode": text,
            }))
        }
    }

    #[tool(
        description = "Search across formatted event sheets (one frame or all frames) for a case-insensitive substring."
    )]
    fn search_events(
        &self,
        Parameters(args): Parameters<SearchEventsArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.session(&args.project_id)?;
        let needle = args.query.to_ascii_lowercase();
        let limit = args.limit.min(200);
        let mut matches = Vec::new();

        if let Some(index) = args.frame_index {
            proj.frame(index)?;
        }
        if limit == 0 {
            return json_ok(&json!({"query": args.query, "match_count": 0, "matches": []}));
        }
        'outer: for sheet in proj
            .frames()
            .filter(|s| args.frame_index.is_none_or(|i| i == s.frame().index))
        {
            let frame = sheet.frame();
            for ev in &sheet.events().events {
                let rendered = sheet.render(ev);
                if rendered.to_ascii_lowercase().contains(&needle) {
                    matches.push(json!({
                        "frame_index": frame.index,
                        "frame_name": frame.name,
                        "event_index": ev.index,
                        "pseudocode": rendered,
                    }));
                    if matches.len() >= limit {
                        break 'outer;
                    }
                }
            }
        }

        json_ok(&json!({
            "query": args.query,
            "match_count": matches.len(),
            "matches": matches,
        }))
    }

    #[tool(
        description = "Find cross-references across all frames for a global_value, global_string, object, fastloop, sample, extension_ace ('otype:num'), or string."
    )]
    fn find_xrefs(
        &self,
        Parameters(args): Parameters<FindXrefsArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        let target = match args.kind.to_ascii_lowercase().as_str() {
            "global_value" => XrefTarget::GlobalValue(args.target.parse().map_err(|_| {
                McpError::invalid_params("global_value target must be a non-negative integer", None)
            })?),
            "global_string" => XrefTarget::GlobalString(args.target.parse().map_err(|_| {
                McpError::invalid_params(
                    "global_string target must be a non-negative integer",
                    None,
                )
            })?),
            "object" => XrefTarget::Object(args.target.parse().map_err(|_| {
                McpError::invalid_params("object target must be a u16 handle", None)
            })?),
            "fastloop" => XrefTarget::Fastloop(args.target.clone()),
            "sample" => XrefTarget::Sample(args.target.parse().map_err(|_| {
                McpError::invalid_params("sample target must be a u16 handle", None)
            })?),
            "extension_ace" => {
                let (ot, num) = args.target.split_once(':').ok_or_else(|| {
                    McpError::invalid_params("extension_ace target must be 'object_type:num'", None)
                })?;
                XrefTarget::ExtensionAce {
                    object_type: ot.parse().map_err(|_| {
                        McpError::invalid_params("invalid object_type integer", None)
                    })?,
                    num: num
                        .parse()
                        .map_err(|_| McpError::invalid_params("invalid num integer", None))?,
                }
            }
            "string" => XrefTarget::StringContains(args.target.clone()),
            other => {
                return Err(McpError::invalid_params(
                    format!("unsupported kind '{other}'"),
                    None,
                ));
            }
        };

        let hits = proj.xrefs().find(&target);
        let total = hits.len();
        let rows: Vec<Value> = hits
            .into_iter()
            .take(args.limit.min(200))
            .map(|h| {
                let event_text = if args.include_events {
                    proj.frames()
                        .get(h.frame_index)
                        .and_then(|f| f.events.events.get(h.event_index))
                        .map(|ev| format_event(proj.as_ref(), ev))
                } else {
                    None
                };
                json!({
                    "frame_index": h.frame_index,
                    "frame_name": h.frame_name,
                    "event_index": h.event_index,
                    "role": h.role,
                    "detail": h.detail,
                    "pseudocode": event_text,
                })
            })
            .collect();

        json_ok(&json!({ "total_hits": total, "hits": rows }))
    }

    #[tool(
        description = "List all fastloop names referenced in Start Loop / On Loop events across the project."
    )]
    fn list_fastloops(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        json_ok(&json!({ "fastloops": proj.xrefs().fastloop_names() }))
    }

    #[tool(
        description = "List packed native binaries (mmfs2.dll, *.mfx), embedded binary files, and shaders."
    )]
    fn list_packed_files(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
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

    #[tool(
        description = "List the project's top-level CCN chunks, for low-level format inspection with inspect_raw_chunk."
    )]
    fn list_chunks(
        &self,
        Parameters(args): Parameters<ProjectIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        json_ok(&json!({ "chunks": proj.package().chunks() }))
    }

    #[tool(
        description = "Extract a bundled native binary (mmfs2.dll or *.mfx extension DLL) from PackData to disk for Ghidra MCP analysis."
    )]
    fn extract_packed_binary(
        &self,
        Parameters(args): Parameters<ExtractBinaryArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        let entry = proj
            .package()
            .container()
            .find_packed_file(&args.name)
            .ok_or_else(|| {
                McpError::invalid_params(
                    format!("packed binary '{}' not found in PackData", args.name),
                    None,
                )
            })?;
        let data = proj
            .package()
            .container()
            .extract_packed_file(entry)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        let dest = PathBuf::from(&args.output_path);
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        }
        fs::write(&dest, &*data).map_err(|e| McpError::internal_error(e.to_string(), None))?;
        json_ok(&json!({
            "extracted": entry.name,
            "output_path": dest.display().to_string(),
            "bytes_written": data.len(),
            "was_compressed": entry.compressed,
        }))
    }

    #[tool(description = "Read a shader's HLSL source code and parameter list from ShaderBank.")]
    fn get_shader(
        &self,
        Parameters(args): Parameters<GetShaderArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        let shader = proj.shaders().get(args.index).ok_or_else(|| {
            McpError::invalid_params(format!("shader index {} out of range", args.index), None)
        })?;
        json_ok(
            &serde_json::to_value(shader)
                .map_err(|e| McpError::internal_error(e.to_string(), None))?,
        )
    }

    #[tool(
        description = "List indexed images or sounds in the project lazily (paginated) without decoding pixel/audio payloads."
    )]
    fn list_assets(
        &self,
        Parameters(args): Parameters<ListAssetsArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        let limit = args.limit.min(500);
        match args.kind.to_ascii_lowercase().as_str() {
            "images" | "image" => {
                let all = proj.image_entries();
                let page: Vec<_> = all.iter().skip(args.offset).take(limit).collect();
                json_ok(
                    &json!({ "kind": "images", "total": all.len(), "offset": args.offset, "items": page }),
                )
            }
            "sounds" | "sound" => {
                let all = proj.sound_entries();
                let page: Vec<_> = all.iter().skip(args.offset).take(limit).collect();
                json_ok(
                    &json!({ "kind": "sounds", "total": all.len(), "offset": args.offset, "items": page }),
                )
            }
            other => Err(McpError::invalid_params(
                format!("unsupported asset kind '{other}'; expected 'images' or 'sounds'"),
                None,
            )),
        }
    }

    #[tool(
        description = "Decode and export a single image (as PNG) or sound (as WAV/OGG/MP3) on demand to disk."
    )]
    fn export_asset(
        &self,
        Parameters(args): Parameters<ExportAssetArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        let kind = args.kind.to_ascii_lowercase();
        let index = match (args.index, args.handle) {
            (Some(index), None) => index,
            (None, Some(handle)) => if kind.starts_with("image") {
                proj.image_index(handle)
            } else {
                let mut sounds = proj.sound_entries().iter();
                sounds.position(|s| s.handle == handle)
            }
            .ok_or_else(|| {
                McpError::invalid_params(format!("no {kind} has handle {handle}"), None)
            })?,
            _ => {
                return Err(McpError::invalid_params(
                    "give either index or handle, but not both",
                    None,
                ));
            }
        };
        let dest = PathBuf::from(&args.output_path);
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        }

        match kind.as_str() {
            "image" | "images" => {
                let img = proj
                    .decode_image_by_index(index)
                    .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
                let png = img
                    .to_png_bytes()
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                fs::write(&dest, &png)
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                json_ok(&json!({
                    "kind": "image",
                    "handle": img.handle,
                    "width": img.width,
                    "height": img.height,
                    "bytes_written": png.len(),
                    "output_path": dest.display().to_string(),
                }))
            }
            "sound" | "sounds" => {
                let snd = proj
                    .decode_sound_by_index(index)
                    .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
                fs::write(&dest, &snd.data)
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                json_ok(&json!({
                    "kind": "sound",
                    "handle": snd.handle,
                    "name": snd.name,
                    "detected_extension": snd.extension,
                    "bytes_written": snd.data.len(),
                    "output_path": dest.display().to_string(),
                }))
            }
            other => Err(McpError::invalid_params(
                format!("unsupported asset kind '{other}'; expected 'image' or 'sound'"),
                None,
            )),
        }
    }

    #[tool(
        description = "Decode a top-level CCN chunk and return its size and hex/ASCII preview for low-level format inspection."
    )]
    fn inspect_raw_chunk(
        &self,
        Parameters(args): Parameters<InspectRawChunkArgs>,
    ) -> Result<CallToolResult, McpError> {
        let proj = self.get_project(&args.project_id)?;
        let entry = proj
            .package()
            .chunks()
            .get(args.chunk_index)
            .ok_or_else(|| {
                McpError::invalid_params(
                    format!("chunk_index {} out of range", args.chunk_index),
                    None,
                )
            })?;
        let data = proj
            .package()
            .read_chunk(entry)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        let preview_len = data.len().min(args.max_bytes.min(4096));
        let slice = &data[..preview_len];
        let mut hex = String::with_capacity(slice.len() * 2);
        for &b in slice {
            use std::fmt::Write;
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
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use fission_mfa::{FrameEntry, Mfa, frame::Frame};

    fn response(result: Result<CallToolResult, McpError>) -> Value {
        serde_json::from_str(&result.unwrap().content[0].as_text().unwrap().text).unwrap()
    }

    #[test]
    fn project_sessions_preserve_frame_indices_and_close() {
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
        let opened = response(server.open_project(Parameters(OpenProjectArgs {
            path: file.to_string_lossy().into_owned(),
        })));
        let id = opened["project_id"].as_str().unwrap();
        let args = || {
            Parameters(ProjectIdArgs {
                project_id: id.into(),
            })
        };
        assert_eq!(opened["summary"]["frame_count"], 2);
        assert_eq!(opened["summary"]["readable_frames"], 1);
        let frames = response(server.list_frames(args()));
        assert_eq!(frames["frames"][0]["index"], 1);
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
}
