use crate::ast::{
    AppHeader, BinaryFileEntry, ExtensionInfo, GlobalString, GlobalValue, ScalarValue, ShaderEntry,
    ShaderParam,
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
    let initial_score = r.read_i32()?;
    let initial_lives = r.read_i32()?;

    // 4 player control types (8 bytes) + 4*8 control keys (64 bytes) = 72 bytes
    r.skip(72)?;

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

/// Parses `ShaderBank` (`0x2243` or `0x225A`).
pub fn parse_shader_bank(data: &[u8]) -> Result<Vec<ShaderEntry>> {
    if data.len() < 4 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(data);
    let count = r.read_u32()? as usize;
    if count == 0 || count > 4096 || r.remaining() < count * 4 {
        return Ok(Vec::new());
    }
    let mut offsets = Vec::with_capacity(count);
    for _ in 0..count {
        offsets.push(r.read_u32()? as usize);
    }

    let mut shaders = Vec::with_capacity(count);
    for (index, &off) in offsets.iter().enumerate() {
        if off + 16 > data.len() {
            continue;
        }
        let mut sr = ByteReader::new(&data[off..]);
        let name_off = sr.read_u32()? as usize;
        let data_off = sr.read_u32()? as usize;
        let params_off = sr.read_u32()? as usize;
        let _bg_tex = sr.read_u32()?;

        let name = if name_off < data.len().saturating_sub(off) {
            ByteReader::new(&data[off + name_off..])
                .read_ansi_nul()
                .unwrap_or_default()
        } else {
            String::new()
        };

        let code = if data_off < data.len().saturating_sub(off) {
            ByteReader::new(&data[off + data_off..])
                .read_ansi_nul()
                .unwrap_or_default()
        } else {
            String::new()
        };

        let mut parameters = Vec::new();
        if params_off != 0 && off + params_off + 4 <= data.len() {
            let pbase = off + params_off;
            let mut pr = ByteReader::new(&data[pbase..]);
            if let Ok(pcount) = pr.read_u32() {
                let pcount = (pcount as usize).min(256);
                let mut ptypes = Vec::with_capacity(pcount);
                for _ in 0..pcount {
                    if let Ok(t) = pr.read_u8() {
                        ptypes.push(t);
                    }
                }
                for ptype in ptypes {
                    let pname = pr.read_ansi_nul().unwrap_or_default();
                    parameters.push(ShaderParam {
                        name: pname,
                        param_type: ptype,
                    });
                }
            }
        }

        shaders.push(ShaderEntry {
            index,
            name,
            code,
            parameters,
        });
    }

    Ok(shaders)
}
