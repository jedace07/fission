// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

use rayon::prelude::*;

use crate::ace::AceDatabase;
use crate::assets::{
    DecodedImage, DecodedSound, FontEntry, ImageEntry, SoundEntry, StoredImage, decode_sound,
    index_image_bank, index_sound_bank, parse_font_bank, read_image,
};
use crate::ast::{
    AppHeader, BinaryFileEntry, Event, ExtensionInfo, Frame, GlobalString, GlobalValue, ObjectInfo,
    ShaderEntry,
};
use crate::chunks::{ChunkEncoding, chunk_id};
use crate::error::{FissionError, Result};
use crate::format::format_event;
use crate::parse::{app, frames, objects, shaders};
use crate::xref::{XrefHit, XrefIndex};
use crate::{Package, ProjectSummary};

/// Option in the first field of `ExtendedHeader` that premultiplies images with inline alpha.
const PREMULTIPLIED_ALPHA: u32 = 0x4000_0000;

/// Summary of an extension's packaging and extracted ACE coverage.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ExtensionReport<'a> {
    pub extension: &'a ExtensionInfo,
    pub packed_in_exe: bool,
    pub schema_source: Option<&'a str>,
    pub conditions: usize,
    pub actions: usize,
    pub expressions: usize,
}

/// Fully parsed Clickteam Fusion project (structure, objects, frames, events, ACE DB, xref index)
/// with lazy memory-mapped access to raw chunks and asset banks.
#[derive(Debug)]
pub struct Project {
    package: Package,
    app_header: Option<AppHeader>,
    extended_header: Option<[u32; 3]>,
    global_values: Vec<GlobalValue>,
    global_strings: Vec<GlobalString>,
    extensions: Vec<ExtensionInfo>,
    objects: Vec<ObjectInfo>,
    object_by_handle: HashMap<u16, usize>,
    binary_files: Vec<BinaryFileEntry>,
    shaders: Vec<ShaderEntry>,
    frames: Vec<Frame>,
    frame_by_handle: HashMap<u16, usize>,
    image_bank_range: Option<Range<usize>>,
    image_entries: Vec<ImageEntry>,
    image_by_handle: HashMap<u32, usize>,
    fonts: Vec<FontEntry>,
    sound_bank_range: Option<Range<usize>>,
    sound_entries: Vec<SoundEntry>,
    sound_by_handle: HashMap<u32, usize>,
    ace_db: AceDatabase,
    xrefs: XrefIndex,
}

impl Project {
    /// Opens and parses a Clickteam `.exe`, `.dat`, or `.ccn` into a queryable `Project`.
    /// Asset banks (`ImageBank`, `SoundBank`, `MusicBank`) remain lazy/un-decoded.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let package = Package::open(path)?;
        let ctx = package.context();

        let app_header = package
            .read_chunk_by_id(chunk_id::APP_HEADER)?
            .and_then(|b| app::parse_app_header(&b).ok());

        let extended_header = package
            .read_chunk_by_id(chunk_id::EXTENDED_HEADER)?
            .and_then(|b| {
                let (chunks, _) = b.as_chunks::<4>();
                if chunks.len() >= 3 {
                    Some([
                        u32::from_le_bytes(chunks[0]),
                        u32::from_le_bytes(chunks[1]),
                        u32::from_le_bytes(chunks[2]),
                    ])
                } else {
                    None
                }
            });

        let value_names = package
            .read_chunk_by_id(chunk_id::GLOBAL_VALUE_NAMES)?
            .and_then(|b| app::parse_name_list(&b, ctx).ok())
            .unwrap_or_default();
        let string_names = package
            .read_chunk_by_id(chunk_id::GLOBAL_STRING_NAMES)?
            .and_then(|b| app::parse_name_list(&b, ctx).ok())
            .unwrap_or_default();

        let global_values = package
            .read_chunk_by_id(chunk_id::GLOBAL_VALUES)?
            .and_then(|b| app::parse_global_values(&b, &value_names).ok())
            .unwrap_or_default();
        let global_strings = package
            .read_chunk_by_id(chunk_id::GLOBAL_STRINGS)?
            .and_then(|b| app::parse_global_strings(&b, &string_names, ctx).ok())
            .unwrap_or_default();

        let extensions = package
            .read_chunk_by_id(chunk_id::EXTENSIONS)?
            .and_then(|b| app::parse_extensions(&b, ctx).ok())
            .unwrap_or_default();

        let binary_files = package
            .read_chunk_by_id(chunk_id::BINARY_FILES)?
            .and_then(|b| app::parse_binary_files(&b, ctx).ok())
            .unwrap_or_default();

        let shaders = shaders::parse_shader_banks(
            package.read_chunk_by_id(chunk_id::SHADER_BANK)?.as_deref(),
            package
                .read_chunk_by_id(chunk_id::DX9_SHADER_BANK)?
                .as_deref(),
        )
        .unwrap_or_default();

        let objects = objects::parse_objects(&objects::read_objects(&package)?, &extensions, ctx);

        let object_by_handle: HashMap<u16, usize> = objects
            .iter()
            .enumerate()
            .map(|(i, o)| (o.handle, i))
            .collect();

        // Parse frames in parallel across CPU cores!
        let frame_entries: Vec<_> = package
            .chunks()
            .iter()
            .filter(|c| c.id == chunk_id::FRAME)
            .collect();

        let parsed_frames: Result<Vec<Frame>> = frame_entries
            .par_iter()
            .enumerate()
            .map(|(idx, entry)| {
                let data = package.read_chunk(entry)?;
                frames::parse_frame(idx, &data, ctx)
            })
            .collect();
        let frames = parsed_frames?;
        let frame_by_handle = frames
            .iter()
            .enumerate()
            .map(|(i, f)| (f.handle, i))
            .collect();

        let ace_db = AceDatabase::from_container(package.container(), &extensions);
        let xrefs = XrefIndex::build(&frames);

        // Lazily index ImageBank and SoundBank offsets directly inside the mmap (zero pixel/audio decoding).
        let image_bank_chunk = package
            .chunks()
            .iter()
            .find(|c| c.id == chunk_id::IMAGE_BANK && c.encoding == ChunkEncoding::Raw);
        let (image_bank_range, image_entries) = if let Some(ch) = image_bank_chunk {
            let range = ch.data_range();
            let options = extended_header.map_or(0, |[options, ..]| options);
            let entries = index_image_bank(
                &package.container().bytes()[range.clone()],
                ctx,
                options & PREMULTIPLIED_ALPHA != 0,
            )
            .unwrap_or_default();
            (Some(range), entries)
        } else {
            (None, Vec::new())
        };

        let image_by_handle = image_entries.iter().map(|e| (e.handle, e.index)).collect();

        let fonts = package
            .read_chunk_by_id(chunk_id::FONT_BANK)?
            .and_then(|b| parse_font_bank(&b, ctx).ok())
            .unwrap_or_default();

        let sound_bank_chunk = package
            .chunks()
            .iter()
            .find(|c| c.id == chunk_id::SOUND_BANK && c.encoding == ChunkEncoding::Raw);
        let (sound_bank_range, sound_entries) = if let Some(ch) = sound_bank_chunk {
            let range = ch.data_range();
            let entries = index_sound_bank(&package.container().bytes()[range.clone()], ctx)
                .unwrap_or_default();
            (Some(range), entries)
        } else {
            (None, Vec::new())
        };
        let sound_by_handle = sound_entries.iter().map(|e| (e.handle, e.index)).collect();

        Ok(Self {
            package,
            app_header,
            extended_header,
            global_values,
            global_strings,
            extensions,
            objects,
            object_by_handle,
            binary_files,
            shaders,
            frames,
            frame_by_handle,
            image_bank_range,
            image_entries,
            image_by_handle,
            fonts,
            sound_bank_range,
            sound_entries,
            sound_by_handle,
            ace_db,
            xrefs,
        })
    }

    #[must_use]
    pub const fn package(&self) -> &Package {
        &self.package
    }

    #[must_use]
    pub fn summary(&self) -> ProjectSummary {
        self.package.summary()
    }

    #[must_use]
    pub const fn app_header(&self) -> Option<&AppHeader> {
        self.app_header.as_ref()
    }

    #[must_use]
    pub const fn extended_header(&self) -> Option<[u32; 3]> {
        self.extended_header
    }

    /// Source and data paths backed by this project's memory mapping, which must not be overwritten.
    #[must_use]
    pub fn protected_paths(&self) -> [&Path; 2] {
        let container = self.package.container();
        [container.source_path(), container.data_path()]
    }

    #[must_use]
    pub fn global_values(&self) -> &[GlobalValue] {
        &self.global_values
    }

    #[must_use]
    pub fn global_strings(&self) -> &[GlobalString] {
        &self.global_strings
    }

    #[must_use]
    pub fn extensions(&self) -> &[ExtensionInfo] {
        &self.extensions
    }

    #[must_use]
    pub fn objects(&self) -> &[ObjectInfo] {
        &self.objects
    }

    #[must_use]
    pub fn object_by_handle(&self, handle: u16) -> Option<&ObjectInfo> {
        let &idx = self.object_by_handle.get(&handle)?;
        self.objects.get(idx)
    }

    #[must_use]
    pub fn binary_files(&self) -> &[BinaryFileEntry] {
        &self.binary_files
    }

    #[must_use]
    pub fn shaders(&self) -> &[ShaderEntry] {
        &self.shaders
    }

    #[must_use]
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    #[must_use]
    pub fn frame_by_handle(&self, handle: u16) -> Option<&Frame> {
        let &idx = self.frame_by_handle.get(&handle)?;
        self.frames.get(idx)
    }

    #[must_use]
    pub fn event(&self, frame_index: usize, event_index: usize) -> Option<&Event> {
        self.frames.get(frame_index)?.events.events.get(event_index)
    }

    #[must_use]
    pub fn format_xref_hit(&self, hit: &XrefHit) -> Option<String> {
        self.event(hit.frame_index, hit.event_index)
            .map(|ev| format_event(self, ev))
    }

    #[must_use]
    pub fn extension_reports(&self) -> Vec<ExtensionReport<'_>> {
        let schemas = self.ace_db.extension_schemas();
        self.extensions
            .iter()
            .map(|ext| {
                let mfx = ext.module_name();
                let packed_in_exe = self.package.container().find_packed_file(&mfx).is_some();
                let schema = schemas.get(&ext.object_type);
                ExtensionReport {
                    extension: ext,
                    packed_in_exe,
                    schema_source: schema.map(|s| s.source.as_str()),
                    conditions: schema.map_or(0, |s| s.conditions.len()),
                    actions: schema.map_or(0, |s| s.actions.len()),
                    expressions: schema.map_or(0, |s| s.expressions.len()),
                }
            })
            .collect()
    }

    #[must_use]
    pub const fn ace_db(&self) -> &AceDatabase {
        &self.ace_db
    }

    #[must_use]
    pub const fn xrefs(&self) -> &XrefIndex {
        &self.xrefs
    }

    #[must_use]
    pub fn image_entries(&self) -> &[ImageEntry] {
        &self.image_entries
    }

    #[must_use]
    pub fn sound_entries(&self) -> &[SoundEntry] {
        &self.sound_entries
    }

    /// Decodes a single image entry by index on demand from the memory-mapped `ImageBank`.
    pub fn decode_image_by_index(&self, index: usize) -> Result<DecodedImage> {
        self.read_image(index)?.decode()
    }

    /// Reads an image entry by index without changing its pixel format.
    pub fn read_image(&self, index: usize) -> Result<StoredImage> {
        let range = self
            .image_bank_range
            .as_ref()
            .ok_or_else(|| FissionError::NotFound("project has no ImageBank".into()))?;
        let entry = self
            .image_entries
            .get(index)
            .ok_or_else(|| FissionError::NotFound(format!("image index {index} out of range")))?;
        read_image(&self.package.container().bytes()[range.clone()], entry)
    }

    /// Position in [`image_entries`](Self::image_entries) of the image that objects refer to by
    /// `handle`.
    #[must_use]
    pub fn image_index(&self, handle: u32) -> Option<usize> {
        self.image_by_handle.get(&handle).copied()
    }

    #[must_use]
    pub fn fonts(&self) -> &[FontEntry] {
        &self.fonts
    }

    #[must_use]
    pub fn font_by_handle(&self, handle: u16) -> Option<&FontEntry> {
        self.fonts.iter().find(|f| f.handle == u32::from(handle))
    }

    /// Decodes a single image entry by Clickteam handle on demand.
    pub fn decode_image_by_handle(&self, handle: u32) -> Result<DecodedImage> {
        let idx = self
            .image_index(handle)
            .ok_or_else(|| FissionError::NotFound(format!("image handle {handle} not found")))?;
        self.decode_image_by_index(idx)
    }

    #[must_use]
    pub fn sound_index(&self, handle: u32) -> Option<usize> {
        self.sound_by_handle.get(&handle).copied()
    }

    #[must_use]
    pub fn sound_by_handle(&self, handle: u32) -> Option<&SoundEntry> {
        let &idx = self.sound_by_handle.get(&handle)?;
        self.sound_entries.get(idx)
    }

    /// Decodes a single sound entry by Clickteam handle on demand.
    pub fn decode_sound_by_handle(&self, handle: u32) -> Result<DecodedSound> {
        let idx = self
            .sound_index(handle)
            .ok_or_else(|| FissionError::NotFound(format!("sound handle {handle} not found")))?;
        self.decode_sound_by_index(idx)
    }

    /// Decodes a single sound entry by index on demand from the memory-mapped `SoundBank`.
    pub fn decode_sound_by_index(&self, index: usize) -> Result<DecodedSound> {
        let range = self
            .sound_bank_range
            .as_ref()
            .ok_or_else(|| FissionError::NotFound("project has no SoundBank".into()))?;
        let entry = self
            .sound_entries
            .get(index)
            .ok_or_else(|| FissionError::NotFound(format!("sound index {index} out of range")))?;
        decode_sound(
            &self.package.container().bytes()[range.clone()],
            entry,
            self.package.context(),
        )
    }
}
