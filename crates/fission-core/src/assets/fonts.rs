// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! `FontBank` (`0x6667`) parser.

use serde::Serialize;

use crate::chunks::ParseContext;
use crate::crypto::zlib_decompress;
use crate::error::Result;
use crate::reader::ByteReader;

use super::reference_handle;

/// A font that text objects and counters refer to by handle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FontEntry {
    pub handle: u32,
    pub face: String,
    /// Character height in pixels.
    pub height: u32,
    /// Weight from 100 to 900, where 400 is regular and 700 is bold.
    pub weight: u32,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
}

/// Reads `FontBank` (`0x6667`), whose entries wrap a Windows `LOGFONT`.
pub fn parse_font_bank(bank_bytes: &[u8], ctx: &ParseContext) -> Result<Vec<FontEntry>> {
    let mut r = ByteReader::new(bank_bytes);
    let count = r.read_u32()? as usize;
    let mut fonts = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let handle = reference_handle(r.read_u32()?, ctx);
        let size = r.read_u32()? as usize;
        let compressed = r.read_u32()? as usize;
        let data = zlib_decompress(r.read_bytes(compressed)?, Some(size))?;
        fonts.push(parse_log_font(&data, handle, ctx)?);
    }
    Ok(fonts)
}

fn parse_log_font(data: &[u8], handle: u32, ctx: &ParseContext) -> Result<FontEntry> {
    const FACE_CHARS: usize = 32;
    let mut r = ByteReader::new(data);
    r.skip(12)?; // checksum, reference count, size
    let height = r.read_i32()?.unsigned_abs();
    r.skip(12)?; // width, escapement, orientation
    let weight = r.read_u32()?;
    let italic = r.read_u8()? != 0;
    let underline = r.read_u8()? != 0;
    let strikeout = r.read_u8()? != 0;
    r.skip(5)?; // charset, precision, quality, pitch
    let face = r.read_fixed_str(FACE_CHARS, ctx.unicode)?;
    Ok(FontEntry {
        handle,
        face,
        height,
        weight,
        italic,
        underline,
        strikeout,
    })
}
