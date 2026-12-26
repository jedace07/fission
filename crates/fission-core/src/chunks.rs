use std::borrow::Cow;
use std::ops::Range;

use serde::Serialize;

use crate::container::Container;
use crate::crypto::{ChunkCipher, decompress_mode1};
use crate::error::{FissionError, Result};
use crate::reader::ByteReader;

/// Well-known Clickteam Fusion CCN chunk identifiers.
pub mod chunk_id {
    pub const APP_HEADER: u16 = 0x2223;
    pub const APP_NAME: u16 = 0x2224;
    pub const AUTHOR: u16 = 0x2225;
    pub const MENU_BAR: u16 = 0x2226;
    pub const EXTENSIONS_PATH: u16 = 0x2227;
    pub const EXTENSIONS_MINI: u16 = 0x2228;
    pub const FRAME_ITEMS: u16 = 0x2229;
    pub const GLOBAL_EVENTS: u16 = 0x222A;
    pub const FRAME_HANDLES: u16 = 0x222B;
    pub const EXTENSION_DATA: u16 = 0x222C;
    pub const EDITOR_FILENAME: u16 = 0x222E;
    pub const TARGET_FILENAME: u16 = 0x222F;
    pub const HELP_FILE: u16 = 0x2230;
    pub const TRANSITION_FILE: u16 = 0x2231;
    pub const GLOBAL_VALUES: u16 = 0x2232;
    pub const GLOBAL_STRINGS: u16 = 0x2233;
    pub const EXTENSIONS: u16 = 0x2234;
    pub const APP_ICON: u16 = 0x2235;
    pub const SERIAL_NUMBER: u16 = 0x2237;
    pub const BINARY_FILES: u16 = 0x2238;
    pub const ABOUT: u16 = 0x223A;
    pub const COPYRIGHT: u16 = 0x223B;
    pub const GLOBAL_VALUE_NAMES: u16 = 0x223C;
    pub const GLOBAL_STRING_NAMES: u16 = 0x223D;
    pub const MOVEMENT_EXTENSIONS: u16 = 0x223E;
    pub const FRAME_ITEMS_2: u16 = 0x223F;
    pub const EXE_ONLY: u16 = 0x2240;
    pub const PROTECTION: u16 = 0x2242;
    pub const SHADER_BANK: u16 = 0x2243;
    pub const EXTENDED_HEADER: u16 = 0x2245;
    pub const APP_CODE_PAGE: u16 = 0x2246;
    pub const ENGINE_VERSION: u16 = 0x224F;
    pub const APP_LANGUAGE: u16 = 0x2251;
    pub const OBJECT_HEADERS: u16 = 0x2253;
    pub const OBJECT_NAMES: u16 = 0x2254;
    pub const OBJECT_SHADERS: u16 = 0x2255;
    pub const OBJECT_PROPERTIES: u16 = 0x2256;
    pub const OBJECT_PROP_OFFSETS: u16 = 0x2257;
    pub const TRUETYPE_FONT_INFO: u16 = 0x2258;
    pub const TRUETYPE_FONT_BANK: u16 = 0x2259;
    pub const DX9_SHADER_BANK: u16 = 0x225A;
    pub const PLAYER_CONTROLS: u16 = 0x225D;

    pub const FRAME: u16 = 0x3333;
    pub const FRAME_HEADER: u16 = 0x3334;
    pub const FRAME_NAME: u16 = 0x3335;
    pub const FRAME_PASSWORD: u16 = 0x3336;
    pub const FRAME_PALETTE: u16 = 0x3337;
    pub const FRAME_INSTANCES: u16 = 0x3338;
    pub const FRAME_TRANSITION_IN: u16 = 0x333B;
    pub const FRAME_TRANSITION_OUT: u16 = 0x333C;
    pub const FRAME_EVENTS: u16 = 0x333D;
    pub const FRAME_LAYERS: u16 = 0x3341;
    pub const FRAME_RECT: u16 = 0x3342;
    pub const FRAME_SEED: u16 = 0x3344;
    pub const FRAME_LAYER_EFFECTS: u16 = 0x3345;
    pub const FRAME_MOVE_TIMER: u16 = 0x3347;
    pub const FRAME_MOSAIC_TABLE: u16 = 0x3348;
    pub const FRAME_EFFECTS: u16 = 0x3349;
    pub const FRAME_HANDLE: u16 = 0x334C;

    pub const OBJECT_INFO_HEADER: u16 = 0x4444;
    pub const OBJECT_INFO_NAME: u16 = 0x4445;
    pub const OBJECT_COMMON: u16 = 0x4446;
    pub const OBJECT_INFO_SHADER: u16 = 0x4448;
    pub const OBJECT_ANIMATIONS: u16 = 0x4449;
    pub const ANIMATION_OFFSETS: u16 = 0x444A;

    pub const IMAGE_OFFSETS: u16 = 0x5555;
    pub const FONT_OFFSETS: u16 = 0x5556;
    pub const SOUND_OFFSETS: u16 = 0x5557;
    pub const MUSIC_OFFSETS: u16 = 0x5558;

    pub const IMAGE_BANK: u16 = 0x6666;
    pub const FONT_BANK: u16 = 0x6667;
    pub const SOUND_BANK: u16 = 0x6668;
    pub const MUSIC_BANK: u16 = 0x6669;

    pub const LAST: u16 = 0x7F7F;
}

/// Returns a human-readable name for a known chunk ID.
#[must_use]
pub const fn chunk_name(id: u16) -> &'static str {
    match id {
        chunk_id::APP_HEADER => "AppHeader",
        chunk_id::APP_NAME => "AppName",
        chunk_id::AUTHOR => "Author",
        chunk_id::MENU_BAR => "MenuBar",
        chunk_id::EXTENSIONS_PATH => "ExtensionsPath",
        chunk_id::EXTENSIONS_MINI => "ExtensionsMini",
        chunk_id::FRAME_ITEMS => "FrameItems",
        chunk_id::GLOBAL_EVENTS => "GlobalEvents",
        chunk_id::FRAME_HANDLES => "FrameHandles",
        chunk_id::EXTENSION_DATA => "ExtensionData",
        chunk_id::EDITOR_FILENAME => "EditorFilename",
        chunk_id::TARGET_FILENAME => "TargetFilename",
        chunk_id::HELP_FILE => "HelpFile",
        chunk_id::TRANSITION_FILE => "TransitionFile",
        chunk_id::GLOBAL_VALUES => "GlobalValues",
        chunk_id::GLOBAL_STRINGS => "GlobalStrings",
        chunk_id::EXTENSIONS => "Extensions",
        chunk_id::APP_ICON => "AppIcon",
        chunk_id::SERIAL_NUMBER => "SerialNumber",
        chunk_id::BINARY_FILES => "BinaryFiles",
        chunk_id::ABOUT => "About",
        chunk_id::COPYRIGHT => "Copyright",
        chunk_id::GLOBAL_VALUE_NAMES => "GlobalValueNames",
        chunk_id::GLOBAL_STRING_NAMES => "GlobalStringNames",
        chunk_id::MOVEMENT_EXTENSIONS => "MovementExtensions",
        chunk_id::FRAME_ITEMS_2 => "FrameItems2",
        chunk_id::EXE_ONLY => "ExeOnly",
        chunk_id::PROTECTION => "Protection",
        chunk_id::SHADER_BANK => "ShaderBank",
        chunk_id::EXTENDED_HEADER => "ExtendedHeader",
        chunk_id::APP_CODE_PAGE => "AppCodePage",
        chunk_id::ENGINE_VERSION => "EngineVersion",
        chunk_id::APP_LANGUAGE => "AppLanguage",
        chunk_id::OBJECT_HEADERS => "ObjectHeaders",
        chunk_id::OBJECT_NAMES => "ObjectNames",
        chunk_id::OBJECT_SHADERS => "ObjectShaders",
        chunk_id::OBJECT_PROPERTIES => "ObjectProperties",
        chunk_id::OBJECT_PROP_OFFSETS => "ObjectPropOffsets",
        chunk_id::TRUETYPE_FONT_INFO => "TrueTypeFontInfo",
        chunk_id::TRUETYPE_FONT_BANK => "TrueTypeFontBank",
        chunk_id::DX9_SHADER_BANK => "DX9ShaderBank",
        chunk_id::PLAYER_CONTROLS => "PlayerControls",
        chunk_id::FRAME => "Frame",
        chunk_id::FRAME_HEADER => "FrameHeader",
        chunk_id::FRAME_NAME => "FrameName",
        chunk_id::FRAME_PASSWORD => "FramePassword",
        chunk_id::FRAME_PALETTE => "FramePalette",
        chunk_id::FRAME_INSTANCES => "FrameInstances",
        chunk_id::FRAME_TRANSITION_IN => "FrameTransitionIn",
        chunk_id::FRAME_TRANSITION_OUT => "FrameTransitionOut",
        chunk_id::FRAME_EVENTS => "FrameEvents",
        chunk_id::FRAME_LAYERS => "FrameLayers",
        chunk_id::FRAME_RECT => "FrameRect",
        chunk_id::FRAME_SEED => "FrameSeed",
        chunk_id::FRAME_LAYER_EFFECTS => "FrameLayerEffects",
        chunk_id::FRAME_MOVE_TIMER => "FrameMoveTimer",
        chunk_id::FRAME_MOSAIC_TABLE => "FrameMosaicTable",
        chunk_id::FRAME_EFFECTS => "FrameEffects",
        chunk_id::FRAME_HANDLE => "FrameHandle",
        chunk_id::OBJECT_INFO_HEADER => "ObjectInfoHeader",
        chunk_id::OBJECT_INFO_NAME => "ObjectInfoName",
        chunk_id::OBJECT_COMMON => "ObjectCommon",
        chunk_id::OBJECT_INFO_SHADER => "ObjectInfoShader",
        chunk_id::OBJECT_ANIMATIONS => "ObjectAnimations",
        chunk_id::ANIMATION_OFFSETS => "AnimationOffsets",
        chunk_id::IMAGE_OFFSETS => "ImageOffsets",
        chunk_id::FONT_OFFSETS => "FontOffsets",
        chunk_id::SOUND_OFFSETS => "SoundOffsets",
        chunk_id::MUSIC_OFFSETS => "MusicOffsets",
        chunk_id::IMAGE_BANK => "ImageBank",
        chunk_id::FONT_BANK => "FontBank",
        chunk_id::SOUND_BANK => "SoundBank",
        chunk_id::MUSIC_BANK => "MusicBank",
        chunk_id::LAST => "Last",
        _ => "Unknown",
    }
}

/// Chunk encoding mode stored in the 16-bit chunk flag field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ChunkEncoding {
    Raw,
    Compressed,
    Encrypted,
    EncryptedCompressed,
    Other(u16),
}

impl From<u16> for ChunkEncoding {
    fn from(raw: u16) -> Self {
        match raw {
            0 => Self::Raw,
            1 => Self::Compressed,
            2 => Self::Encrypted,
            3 => Self::EncryptedCompressed,
            other => Self::Other(other),
        }
    }
}

/// Indexed metadata for a single chunk inside a byte slice (without decoding its payload).
#[derive(Debug, Clone, Serialize)]
pub struct ChunkEntry {
    pub index: usize,
    pub id: u16,
    pub name: &'static str,
    pub flag: u16,
    pub encoding: ChunkEncoding,
    /// Offset of the 8-byte chunk header relative to the slice that was scanned.
    pub header_offset: usize,
    /// Offset of the raw chunk payload relative to the slice that was scanned.
    pub data_offset: usize,
    /// Raw payload length in bytes.
    pub raw_size: usize,
}

impl ChunkEntry {
    #[must_use]
    pub const fn data_range(&self) -> Range<usize> {
        self.data_offset..self.data_offset + self.raw_size
    }
}

/// Explicit, immutable parsing context passed into chunk decoders (no global state).
#[derive(Debug, Clone)]
pub struct ParseContext {
    pub unicode: bool,
    pub runtime_version: u16,
    pub runtime_subversion: u16,
    pub product_version: u32,
    pub product_build: u32,
    /// True when Fusion 2.5+ optimized object/event chunks (`0x2253`, etc.) are present.
    pub plus: bool,
    pub cipher: Option<ChunkCipher>,
}

impl ParseContext {
    #[must_use]
    pub fn from_container(container: &Container, chunks: &[ChunkEntry]) -> Self {
        let hdr = container.ccn_header();
        let plus = chunks.iter().any(|c| {
            matches!(
                c.id,
                chunk_id::OBJECT_HEADERS
                    | chunk_id::OBJECT_NAMES
                    | chunk_id::OBJECT_PROPERTIES
                    | chunk_id::OBJECT_SHADERS
            )
        });
        Self {
            unicode: hdr.unicode,
            runtime_version: hdr.runtime_version,
            runtime_subversion: hdr.runtime_subversion,
            product_version: hdr.product_version,
            product_build: hdr.product_build,
            plus,
            cipher: None,
        }
    }

    /// Context for data inside `.mfa` project files, which every editor build writes the way games
    /// were compiled before build 284.
    #[must_use]
    pub const fn for_project_files() -> Self {
        Self {
            unicode: true,
            runtime_version: 0,
            runtime_subversion: 0,
            product_version: 0,
            product_build: 0,
            plus: false,
            cipher: None,
        }
    }

    /// True if this binary is Fusion 2.5 (build >= 280).
    #[must_use]
    pub const fn is_fusion_2_5(&self) -> bool {
        self.product_build >= 280
    }

    /// True if this binary uses Fusion 2.5 build 296+ event/chunk encoding.
    #[must_use]
    pub const fn is_build_296_plus(&self) -> bool {
        self.product_build >= 296
    }
}

/// Scans a sequential CCN chunk stream (either top-level or nested inside a Frame/Object chunk)
/// without decompressing or decrypting any payloads.
pub fn scan_chunks(stream: &[u8], start_offset: usize) -> Result<Vec<ChunkEntry>> {
    let mut reader = ByteReader::new(stream);
    reader.seek(start_offset)?;

    let mut entries = Vec::new();
    let mut past_last = false;

    while reader.remaining() >= 8 {
        if past_last {
            // Stop cleanly on trailing zero padding after 0x7F7F.
            if let Ok(peek) = reader.peek_bytes(8)
                && peek == [0u8; 8]
            {
                break;
            }
            break;
        }

        let header_offset = reader.position();
        let id = reader.read_u16()?;
        let flag = reader.read_u16()?;
        let size = reader.read_u32()? as usize;
        let data_offset = reader.position();

        if size > reader.remaining() {
            return Err(FissionError::ChunkError {
                id,
                message: format!(
                    "chunk at {header_offset:#x} declares size {size} exceeding remaining {} bytes",
                    reader.remaining()
                ),
            });
        }
        reader.skip(size)?;

        entries.push(ChunkEntry {
            index: entries.len(),
            id,
            name: chunk_name(id),
            flag,
            encoding: ChunkEncoding::from(flag),
            header_offset,
            data_offset,
            raw_size: size,
        });

        if id == chunk_id::LAST {
            past_last = true;
        }
    }

    Ok(entries)
}

/// Decodes a single chunk's payload according to its encoding flag and `ParseContext`.
pub fn decode_chunk_payload<'a>(
    stream: &'a [u8],
    entry: &ChunkEntry,
    ctx: &ParseContext,
) -> Result<Cow<'a, [u8]>> {
    let raw = stream
        .get(entry.data_range())
        .ok_or_else(|| FissionError::ChunkError {
            id: entry.id,
            message: "chunk range out of bounds".into(),
        })?;

    if raw.is_empty() {
        return Ok(Cow::Borrowed(raw));
    }

    match entry.encoding {
        ChunkEncoding::Raw | ChunkEncoding::Other(_) => Ok(Cow::Borrowed(raw)),
        ChunkEncoding::Compressed => Ok(Cow::Owned(decompress_mode1(raw).map_err(|e| {
            FissionError::ChunkError {
                id: entry.id,
                message: e.to_string(),
            }
        })?)),
        ChunkEncoding::Encrypted => {
            let cipher = ctx
                .cipher
                .as_ref()
                .ok_or_else(|| FissionError::ChunkError {
                    id: entry.id,
                    message: "encrypted chunk encountered before decryption key was derived".into(),
                })?;
            let mut out = raw.to_vec();
            cipher.transform_in_place(&mut out);
            Ok(Cow::Owned(out))
        }
        ChunkEncoding::EncryptedCompressed => {
            let cipher = ctx
                .cipher
                .as_ref()
                .ok_or_else(|| FissionError::ChunkError {
                    id: entry.id,
                    message:
                        "encrypted+compressed chunk encountered before decryption key was derived"
                            .into(),
                })?;
            let decoded = cipher
                .decode_mode3(raw, entry.id, ctx.product_build)
                .map_err(|e| FissionError::ChunkError {
                    id: entry.id,
                    message: e.to_string(),
                })?;
            Ok(Cow::Owned(decoded))
        }
    }
}

/// Metadata strings extracted during key derivation alongside the verified cipher.
#[derive(Debug, Clone)]
pub struct DerivedKeyInfo {
    pub app_name: Option<String>,
    pub copyright: Option<String>,
    pub editor_filename: Option<String>,
    pub cipher: Option<ChunkCipher>,
}

/// Derives the `ChunkCipher` for a container from `AppName`, `Copyright`, and `EditorFilename`.
///
/// Automatically tests the two Clickteam key orders (`[AppName, Copyright, EditorFilename]` for
/// build >= 285 and `[EditorFilename, AppName, Copyright]` for older builds) against the first
/// flag-3 chunk in the stream when present, so key derivation is self-verifying.
pub fn derive_cipher(
    stream: &[u8],
    chunks: &[ChunkEntry],
    ctx: &ParseContext,
) -> Result<DerivedKeyInfo> {
    let read_str_chunk = |target_id: u16| -> Option<String> {
        let entry = chunks.iter().find(|c| c.id == target_id)?;
        let payload = decode_chunk_payload(stream, entry, ctx).ok()?;
        let mut r = ByteReader::new(&payload);
        r.read_cstr(ctx.unicode).ok()
    };

    let app_name = read_str_chunk(chunk_id::APP_NAME);
    let copyright = read_str_chunk(chunk_id::COPYRIGHT);
    let editor_filename = read_str_chunk(chunk_id::EDITOR_FILENAME);

    let a = app_name.as_deref().unwrap_or("");
    let c = copyright.as_deref().unwrap_or("");
    let e = editor_filename.as_deref().unwrap_or("");

    let primary = if ctx.product_build >= 285 {
        ChunkCipher::from_metadata_strings(&[a, c, e])
    } else {
        ChunkCipher::from_metadata_strings(&[e, a, c])
    };
    let secondary = if ctx.product_build >= 285 {
        ChunkCipher::from_metadata_strings(&[e, a, c])
    } else {
        ChunkCipher::from_metadata_strings(&[a, c, e])
    };

    // Verify against the first encrypted+compressed chunk if one exists.
    if let Some(sample) = chunks
        .iter()
        .find(|ch| ch.encoding == ChunkEncoding::EncryptedCompressed && ch.raw_size >= 8)
    {
        let raw = &stream[sample.data_range()];
        if primary
            .decode_mode3(raw, sample.id, ctx.product_build)
            .is_ok()
        {
            return Ok(DerivedKeyInfo {
                app_name,
                copyright,
                editor_filename,
                cipher: Some(primary),
            });
        }
        if secondary
            .decode_mode3(raw, sample.id, ctx.product_build)
            .is_ok()
        {
            return Ok(DerivedKeyInfo {
                app_name,
                copyright,
                editor_filename,
                cipher: Some(secondary),
            });
        }
        return Err(FissionError::Decryption(format!(
            "failed to verify derived key against chunk {:#06x} (build {})",
            sample.id, ctx.product_build
        )));
    }

    Ok(DerivedKeyInfo {
        app_name,
        copyright,
        editor_filename,
        cipher: Some(primary),
    })
}
