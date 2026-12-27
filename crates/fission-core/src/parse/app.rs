// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::ast::{
    AppHeader, BinaryFileEntry, ExtensionInfo, GlobalString, GlobalValue, PlayerControl,
    ScalarValue,
};
use crate::chunks::ParseContext;
use crate::error::Result;
use crate::reader::ByteReader;

/// Parses `AppHeader` (`0x2223`).
pub fn parse_app_header(data: &[u8]) -> Result<AppHeader> {
    let mut r = ByteReader::new(data);
    let _header_size = r.read_u32()?;
    let flags = r.read_u16()?;
    let new_flags = r.read_u16()?;
    let graphic_mode = r.read_u16()?;
    let other_flags = r.read_u16()?;
    let window_width = r.read_u16()?;
    let window_height = r.read_u16()?;
    // Both are stored with every bit inverted.
    let initial_score = !r.read_i32()?;
    let initial_lives = !r.read_i32()?;

    // 4 player control types (8 bytes) + 4*8 control keys (64 bytes) = 72 bytes
    let control_types = [r.read_u16()?, r.read_u16()?, r.read_u16()?, r.read_u16()?];
    let mut player_controls = [PlayerControl::default(); 4];
    for (slot, control_type) in player_controls.iter_mut().zip(control_types) {
        let mut keys = [0u16; 8];
        for key in &mut keys {
            *key = r.read_u16()?;
        }
        *slot = PlayerControl { control_type, keys };
    }

    let border_color = r.read_u32()?;
    let frame_count = r.read_i32()?;
    let frame_rate = r.read_i32()?;

    // Direct3D flags in `other_flags`: bit 14 = D3D9/11, bit 15 = D3D8/11
    let d3d9_or_11 = (other_flags & (1 << 14)) != 0;
    let d3d8_or_11 = (other_flags & (1 << 15)) != 0;
    let d3d_version = match (d3d9_or_11, d3d8_or_11) {
        (true, true) => 11,
        (true, false) => 9,
        (false, true) => 8,
        (false, false) => 0,
    };

    Ok(AppHeader {
        flags,
        new_flags,
        graphic_mode,
        other_flags,
        window_width,
        window_height,
        initial_score,
        initial_lives,
        player_controls,
        border_color,
        frame_count,
        frame_rate,
        d3d_version,
    })
}

/// Parses `GlobalValueNames` (`0x223C`) or `GlobalStringNames` (`0x223D`).
pub fn parse_name_list(data: &[u8], ctx: &ParseContext) -> Result<Vec<String>> {
    let mut r = ByteReader::new(data);
    let count = r.read_u32()? as usize;
    let mut names = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        if r.remaining() == 0 {
            break;
        }
        names.push(r.read_cstr(ctx.unicode)?);
    }
    Ok(names)
}

/// Parses `GlobalValues` (`0x2232`) and attaches optional names from `GlobalValueNames`.
pub fn parse_global_values(data: &[u8], names: &[String]) -> Result<Vec<GlobalValue>> {
    if data.len() < 2 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(data);
    let count = usize::from(r.read_u16()?);
    if count == 0 {
        return Ok(Vec::new());
    }

    // Trailing `count` bytes are type tags (0 = i32, 2 = f64).
    let type_tags = if data.len() >= 2 + count {
        &data[data.len() - count..]
    } else {
        &[][..]
    };

    let mut values = Vec::with_capacity(count);
    for idx in 0..count {
        let tag = type_tags.get(idx).copied().unwrap_or(0);
        let value = match tag {
            2 if r.remaining() >= 8 => ScalarValue::Double(r.read_f64()?),
            _ if r.remaining() >= 4 => ScalarValue::Int(r.read_i32()?),
            _ => break,
        };
        let name = names.get(idx).filter(|s| !s.is_empty()).cloned();
        values.push(GlobalValue {
            index: idx,
            name,
            value,
        });
    }
    Ok(values)
}

/// Parses `GlobalStrings` (`0x2233`) and attaches optional names from `GlobalStringNames`.
pub fn parse_global_strings(
    data: &[u8],
    names: &[String],
    ctx: &ParseContext,
) -> Result<Vec<GlobalString>> {
    if data.len() < 4 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(data);
    let count = r.read_u32()? as usize;
    let mut out = Vec::with_capacity(count.min(4096));
    for idx in 0..count {
        if r.remaining() == 0 {
            break;
        }
        let value = r.read_cstr(ctx.unicode)?;
        let name = names.get(idx).filter(|s| !s.is_empty()).cloned();
        out.push(GlobalString {
            index: idx,
            name,
            value,
        });
    }
    Ok(out)
}

/// Parses `Extensions` (`0x2234`).
pub fn parse_extensions(data: &[u8], ctx: &ParseContext) -> Result<Vec<ExtensionInfo>> {
    if data.len() < 4 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(data);
    let count = usize::from(r.read_u16()?);
    let _preload_count = r.read_u16()?;

    let mut exts = Vec::with_capacity(count);
    for _ in 0..count {
        if r.remaining() < 2 {
            break;
        }
        let start = r.position();
        let size = usize::from(r.read_i16()?.unsigned_abs());
        if size < 16 || start + size > r.len() {
            break;
        }
        let handle = r.read_i16()?;
        let magic_number = r.read_i32()?;
        let ver_low = r.read_u32()?;
        let ver_high = r.read_u32()?;
        let name = r.read_cstr(ctx.unicode)?;
        let sub_type = if r.position() < start + size {
            r.read_cstr(ctx.unicode)?
        } else {
            String::new()
        };
        r.seek(start + size)?;

        exts.push(ExtensionInfo {
            handle,
            object_type: 32 + handle,
            magic_number,
            version_ls: ver_low,
            version_ms: ver_high,
            name,
            sub_type,
        });
    }

    Ok(exts)
}

/// Parses `BinaryFiles` (`0x2238`).
pub fn parse_binary_files(data: &[u8], ctx: &ParseContext) -> Result<Vec<BinaryFileEntry>> {
    if data.len() < 4 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(data);
    let count = r.read_u32()? as usize;
    let mut entries = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        if r.remaining() < 2 {
            break;
        }
        let name_len = usize::from(r.read_u16()?);
        let name = if ctx.unicode {
            r.read_utf16le_units(name_len)?
        } else {
            r.read_ansi_fixed(name_len)?
        };
        let data_size = r.read_u32()? as usize;
        if data_size > r.remaining() {
            break;
        }
        r.skip(data_size)?;
        entries.push(BinaryFileEntry { name, data_size });
    }
    Ok(entries)
}
