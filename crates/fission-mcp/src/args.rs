// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
pub struct Page {
    /// First item to return.
    #[serde(default)]
    pub offset: usize,
    /// Maximum number of items to return.
    pub limit: Option<usize>,
}

impl Page {
    pub fn limit(self, default: usize, max: usize) -> usize {
        self.limit.unwrap_or(default).min(max)
    }

    pub fn slice<T>(self, items: &[T], default: usize, max: usize) -> &[T] {
        let start = self.offset.min(items.len());
        let end = start
            .saturating_add(self.limit(default, max))
            .min(items.len());
        &items[start..end]
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventsFormat {
    /// Readable pseudocode.
    #[default]
    Text,
    /// Structured AST JSON.
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    #[serde(alias = "image")]
    Images,
    #[serde(alias = "sound")]
    Sounds,
}

impl AssetKind {
    pub const fn singular(self) -> &'static str {
        match self {
            Self::Images => "image",
            Self::Sounds => "sound",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum XrefKind {
    GlobalValue,
    GlobalString,
    Object,
    Fastloop,
    Sample,
    ExtensionAce,
    String,
}

impl XrefKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GlobalValue => "global_value",
            Self::GlobalString => "global_string",
            Self::Object => "object",
            Self::Fastloop => "fastloop",
            Self::Sample => "sample",
            Self::ExtensionAce => "extension_ace",
            Self::String => "string",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenProjectArgs {
    /// Absolute path to a Clickteam Fusion `.exe`, `.dat`, `.ccn`, or `.mfa` file.
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProjectIdArgs {
    /// Session ID returned by `open_project`.
    pub project_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FrameArgs {
    pub project_id: String,
    /// Zero-based frame index.
    pub frame_index: usize,
    /// Only list instances of objects whose name contains this, ignoring case.
    pub filter: Option<String>,
    #[serde(flatten)]
    pub page: Page,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListObjectsArgs {
    pub project_id: String,
    /// Optional case-insensitive substring filter matching object name or type.
    pub filter: Option<String>,
    #[serde(flatten)]
    pub page: Page,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetObjectArgs {
    pub project_id: String,
    /// Object handle (`ObjectInfo` ID).
    pub handle: u16,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProjectSheetArgs {
    pub project_id: String,
    /// Omit to read global events.
    pub frame_index: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetEventsArgs {
    pub project_id: String,
    pub frame_index: usize,
    #[serde(flatten)]
    pub page: Page,
    /// Output format: `"text"` (default, readable pseudocode) or `"json"` (raw AST).
    #[serde(default)]
    pub format: EventsFormat,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchEventsArgs {
    pub project_id: String,
    /// Case-insensitive substring to search across formatted event lines.
    pub query: String,
    /// Optional frame index to restrict search to a single frame.
    pub frame_index: Option<usize>,
    #[serde(default = "default_limit_50")]
    pub limit: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FindXrefsArgs {
    pub project_id: String,
    /// Target kind: `"global_value"`, `"global_string"`, `"object"`, `"fastloop"`, `"sample"`, `"extension_ace"`, or `"string"`.
    pub kind: XrefKind,
    /// Target identifier (integer index/handle, loop/string text, or `"object_type:num"` for `extension_ace`).
    pub target: String,
    /// Include formatted event pseudocode for each hit.
    #[serde(default = "default_true")]
    pub include_events: bool,
    #[serde(default = "default_limit_50")]
    pub limit: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExtractBinaryArgs {
    pub project_id: String,
    /// Case-insensitive filename inside `PackData` (e.g. `mmfs2.dll`, `DRPC.mfx`).
    pub name: String,
    /// Absolute destination path on disk where the extracted binary should be written.
    pub output_path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetShaderArgs {
    pub project_id: String,
    /// Zero-based shader index in `ShaderBank`.
    pub index: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListAssetsArgs {
    pub project_id: String,
    /// Asset kind: `"images"` or `"sounds"`.
    pub kind: AssetKind,
    #[serde(flatten)]
    pub page: Page,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExportAssetArgs {
    pub project_id: String,
    /// Asset kind: `"image"` (writes PNG) or `"sound"` (writes WAV/OGG/MP3).
    pub kind: AssetKind,
    /// Zero-based index from `list_assets`. Give either this or `handle`.
    pub index: Option<usize>,
    /// Handle that objects and events refer to the asset by, such as an animation frame.
    pub handle: Option<u32>,
    /// Destination file path on disk.
    pub output_path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct InspectRawChunkArgs {
    pub project_id: String,
    /// Top-level chunk index from `list_chunks`.
    pub chunk_index: usize,
    #[serde(default = "default_hex_bytes")]
    pub max_bytes: usize,
}

const fn default_limit_50() -> usize {
    50
}

const fn default_hex_bytes() -> usize {
    256
}

const fn default_true() -> bool {
    true
}
