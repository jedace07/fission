// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Lazy indexing and on-demand decoding for `SoundBank` (`0x6668`).

use std::io::Read;
use std::ops::Range;

use flate2::read::ZlibDecoder;
use serde::Serialize;

use crate::chunks::ParseContext;
use crate::crypto::{looks_like_zlib, zlib_decompress};
use crate::error::{FissionError, Result};
use crate::reader::ByteReader;

use super::reference_handle;

/// Lightweight offset-indexed entry in `SoundBank` (`0x6668`).
#[derive(Debug, Clone, Serialize)]
pub struct SoundEntry {
    pub index: usize,
    /// Handle that events refer to this sample by.
    pub handle: u32,
    pub name: String,
    #[serde(skip)]
    pub checksum: u32,
    #[serde(skip)]
    pub references: u32,
    pub flags: u32,
    pub name_len: u32,
    pub decompressed_size: usize,
    pub offset: usize,
    pub raw_size: usize,
}

impl SoundEntry {
    #[must_use]
    pub const fn range(&self) -> Range<usize> {
        self.offset..self.offset + self.raw_size
    }
}

/// Decoded sound sample with name, detected audio extension, and raw audio bytes.
#[derive(Debug, Clone)]
pub struct DecodedSound {
    pub handle: u32,
    pub name: String,
    pub extension: &'static str,
    pub data: Vec<u8>,
}

/// Scans `SoundBank` (`0x6668`) lazily into offset-indexed entries. Only the name at the start of
/// each payload is decompressed.
pub fn index_sound_bank(bank_bytes: &[u8], ctx: &ParseContext) -> Result<Vec<SoundEntry>> {
    if bank_bytes.len() < 4 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(bank_bytes);
    let count = r.read_u32()? as usize;
    let mut entries = Vec::with_capacity(count.min(16384));

    for index in 0..count {
        let entry_start = r.position();
        if r.remaining() < 32 {
            break;
        }
        let handle = reference_handle(r.read_u32()?, ctx);
        let checksum = r.read_u32()?;
        let references = r.read_u32()?;
        let decompressed_size = r.read_u32()? as usize;
        let flags = r.read_u32()?;
        let _reserved = r.read_u32()?;
        let name_len = r.read_u32()?;
        let comp_size = r.read_u32()? as usize;
        if comp_size > r.remaining() {
            break;
        }
        let payload = r.read_bytes(comp_size)?;
        let name = read_sound_name(payload, name_len as usize, ctx)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("sound_{handle}"));

        entries.push(SoundEntry {
            index,
            handle,
            name,
            checksum,
            references,
            flags,
            name_len,
            decompressed_size,
            offset: entry_start,
            raw_size: 32 + comp_size,
        });
    }

    Ok(entries)
}

fn read_sound_name(payload: &[u8], name_len: usize, ctx: &ParseContext) -> Option<String> {
    const MAX_NAME: usize = 1024;
    if name_len > MAX_NAME {
        return None;
    }
    let len = name_len * if ctx.unicode { 2 } else { 1 };
    let mut bytes = vec![0; len];
    if looks_like_zlib(payload) {
        ZlibDecoder::new(payload).read_exact(&mut bytes).ok()?;
    } else {
        bytes.copy_from_slice(payload.get(..len)?);
    }
    ByteReader::new(&bytes)
        .read_fixed_str(name_len, ctx.unicode)
        .ok()
}

/// Decodes a single indexed sound entry from `SoundBank` into its name + audio payload.
pub fn decode_sound(
    bank_bytes: &[u8],
    entry: &SoundEntry,
    ctx: &ParseContext,
) -> Result<DecodedSound> {
    let slice = bank_bytes
        .get(entry.range())
        .ok_or_else(|| FissionError::NotFound(format!("sound #{} out of bounds", entry.handle)))?;
    let payload = &slice[32..];
    let decoded = if looks_like_zlib(payload) {
        zlib_decompress(payload, Some(entry.decompressed_size))?
    } else {
        payload.to_vec()
    };

    let name_bytes = entry.name_len as usize * if ctx.unicode { 2 } else { 1 };
    let audio_data = decoded.get(name_bytes..).unwrap_or(&decoded).to_vec();

    let extension = detect_audio_extension(&audio_data);
    Ok(DecodedSound {
        handle: entry.handle,
        name: entry.name.clone(),
        extension,
        data: audio_data,
    })
}

/// Some encoders pad the first MPEG frame with a few zero bytes.
fn starts_with_mpeg_frame(data: &[u8]) -> bool {
    const MAX_PADDING: usize = 64;
    let padding = data
        .iter()
        .take(MAX_PADDING)
        .take_while(|b| **b == 0)
        .count();
    matches!(data.get(padding..padding + 2), Some([0xFF, b]) if b & 0xE0 == 0xE0)
}

/// File extension for audio data, or `bin` when the format is not recognized.
#[must_use]
pub fn detect_audio_extension(data: &[u8]) -> &'static str {
    if data.starts_with(b"RIFF") {
        "wav"
    } else if data.starts_with(b"OggS") {
        "ogg"
    } else if data.starts_with(b"ID3") || starts_with_mpeg_frame(data) {
        "mp3"
    } else if data.starts_with(b"fLaC") {
        "flac"
    } else if data.starts_with(b"MThd") {
        "mid"
    } else {
        "bin"
    }
}

#[cfg(test)]
mod tests {
    use super::detect_audio_extension;

    #[test]
    fn padded_mpeg_frames_are_mp3() {
        assert_eq!(detect_audio_extension(&[0xFF, 0xFB, 0xB0]), "mp3");
        assert_eq!(detect_audio_extension(&[0, 0, 0, 0xFF, 0xFB, 0xB0]), "mp3");
        assert_eq!(detect_audio_extension(&[0; 80]), "bin");
        assert_eq!(detect_audio_extension(&[]), "bin");
    }
}
