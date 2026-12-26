use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

use rayon::prelude::*;

use crate::ace::AceDatabase;
use crate::assets::{
    DecodedImage, DecodedSound, FontEntry, ImageEntry, SoundEntry, decode_image, decode_sound,
    index_image_bank, index_sound_bank, parse_font_bank,
};
use crate::ast::{
    AppHeader, BinaryFileEntry, ExtensionInfo, Frame, GlobalString, GlobalValue, ObjectInfo,
    ShaderEntry,
};
use crate::chunks::{ChunkEncoding, chunk_id};
use crate::error::{FissionError, Result};
use crate::parse::{app, frames, objects, shaders};
use crate::xref::XrefIndex;
use crate::{Package, ProjectSummary};

/// Option in the first field of `ExtendedHeader` that premultiplies images with inline alpha.
const PREMULTIPLIED_ALPHA: u32 = 0x4000_0000;

/// Fully parsed Clickteam Fusion project (structure, objects, frames, events, ACE DB, xref index)
/// with lazy memory-mapped access to raw chunks and asset banks.
#[derive(Debug)]
pub struct Project {
    package: Package,
    app_header: Option<AppHeader>,
    global_values: Vec<GlobalValue>,
    global_strings: Vec<GlobalString>,
    extensions: Vec<ExtensionInfo>,
    objects: Vec<ObjectInfo>,
    object_by_handle: HashMap<u16, usize>,
    binary_files: Vec<BinaryFileEntry>,
    shaders: Vec<ShaderEntry>,
    frames: Vec<Frame>,
    image_bank_range: Option<Range<usize>>,
    image_entries: Vec<ImageEntry>,
    image_by_handle: HashMap<u32, usize>,
    fonts: Vec<FontEntry>,
    sound_bank_range: Option<Range<usize>>,
    sound_entries: Vec<SoundEntry>,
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

        let frame_items = package
            .read_chunk_by_id(chunk_id::FRAME_ITEMS)?
            .or(package.read_chunk_by_id(chunk_id::FRAME_ITEMS_2)?);
        let obj_headers = package.read_chunk_by_id(chunk_id::OBJECT_HEADERS)?;
        let obj_names = package.read_chunk_by_id(chunk_id::OBJECT_NAMES)?;
        let obj_shaders = package.read_chunk_by_id(chunk_id::OBJECT_SHADERS)?;
        let obj_props = package.read_chunk_by_id(chunk_id::OBJECT_PROPERTIES)?;
        let obj_prop_offsets = package.read_chunk_by_id(chunk_id::OBJECT_PROP_OFFSETS)?;

        let objects = objects::parse_objects(
            ctx,
            &extensions,
            frame_items.as_deref(),
            obj_headers.as_deref(),
            obj_names.as_deref(),
            obj_shaders.as_deref(),
            obj_props.as_deref(),
            obj_prop_offsets.as_deref(),
        )?;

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

        let ace_db = AceDatabase::from_container(package.container(), &extensions);
        let xrefs = XrefIndex::build(&frames);

        // Lazily index ImageBank and SoundBank offsets directly inside the mmap (zero pixel/audio decoding).
        let image_bank_chunk = package
            .chunks()
            .iter()
            .find(|c| c.id == chunk_id::IMAGE_BANK && c.encoding == ChunkEncoding::Raw);
        let (image_bank_range, image_entries) = if let Some(ch) = image_bank_chunk {
            let range = ch.data_range();
            let options = package
                .read_chunk_by_id(chunk_id::EXTENDED_HEADER)?
                .and_then(|b| Some(u32::from_le_bytes(*b.first_chunk()?)))
                .unwrap_or_default();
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

        Ok(Self {
            package,
            app_header,
            global_values,
            global_strings,
            extensions,
            objects,
            object_by_handle,
            binary_files,
            shaders,
            frames,
            image_bank_range,
            image_entries,
            image_by_handle,
            fonts,
            sound_bank_range,
            sound_entries,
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
        let range = self
            .image_bank_range
            .as_ref()
            .ok_or_else(|| FissionError::NotFound("project has no ImageBank".into()))?;
        let entry = self
            .image_entries
            .get(index)
            .ok_or_else(|| FissionError::NotFound(format!("image index {index} out of range")))?;
        decode_image(&self.package.container().bytes()[range.clone()], entry)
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
    pub fn sound_by_handle(&self, handle: u32) -> Option<&SoundEntry> {
        self.sound_entries.iter().find(|e| e.handle == handle)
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
