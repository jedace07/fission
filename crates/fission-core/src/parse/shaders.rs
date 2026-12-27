// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::collections::HashSet;
use std::fmt::Write;

use sha2::{Digest, Sha256};

use crate::ast::{DxbcInfo, ShaderAlias, ShaderEntry, ShaderParam};
use crate::error::Result;
use crate::reader::ByteReader;

const DXBC_MAGIC: &[u8; 4] = b"DXBC";
/// Upper bound on a believable shader count, to reject misidentified chunks early.
const MAX_SHADERS: usize = 4096;
/// Entry flag: the shader samples the background behind the object.
const USES_BACKGROUND: u32 = 0x01;

/// Parses the shader banks and merges them by index.
///
/// Fusion 2.5+ stores the same shaders twice: compiled `DXBC` for DirectX 11 in `ShaderBank`
/// (`0x2243`) and HLSL source for DirectX 9 in `DX9ShaderBank` (`0x225A`). Classic builds only have
/// `0x2243`, holding HLSL source.
pub fn parse_shader_banks(primary: Option<&[u8]>, dx9: Option<&[u8]>) -> Result<Vec<ShaderEntry>> {
    let mut shaders = primary.map_or_else(|| Ok(Vec::new()), parse_shader_bank)?;
    let fallback = dx9.map_or_else(|| Ok(Vec::new()), parse_shader_bank)?;
    for other in fallback {
        let Some(shader) = shaders.get_mut(other.index) else {
            shaders.push(other);
            continue;
        };
        if shader.name.is_empty()
            && shader.source.is_none()
            && shader.bytecode.is_empty()
            && shader.parameters.is_empty()
        {
            *shader = other;
            continue;
        }
        if shader.name.is_empty() {
            shader.name = other.name;
        }
        if shader.source.is_none() {
            shader.source = other.source;
        }
        if shader.parameters.is_empty() {
            shader.parameters = other.parameters;
        }
    }
    assign_aliases(&mut shaders);
    Ok(shaders)
}

// Fingerprint one complete DXBC container followed by the UTF-8 HLSL source.
// Matching only the compiled code can conflate distinct effects.
const SHADER_NAMES: &str = include_str!("../../data/shader-names.txt");

fn matched_name(shader: &ShaderEntry, catalog: &'static str) -> Option<&'static str> {
    let [code] = shader.bytecode.as_slice() else {
        return None;
    };
    let source = shader.source.as_deref()?;
    let digest = Sha256::new()
        .chain_update(code)
        .chain_update(source)
        .finalize();
    let mut key = String::with_capacity(64);
    for byte in digest {
        write!(key, "{byte:02x}").unwrap();
    }
    catalog.lines().find_map(|line| {
        let (id, name) = line.split_once(' ')?;
        (id == key).then_some(name)
    })
}

fn assign_aliases(shaders: &mut [ShaderEntry]) {
    let mut used: HashSet<_> = shaders
        .iter()
        .filter(|s| !s.name.is_empty())
        .map(|s| s.name.to_lowercase())
        .collect();
    for shader in shaders {
        if !shader.name.is_empty() || (shader.bytecode.is_empty() && shader.source.is_none()) {
            continue;
        }
        let alias = if let Some(name) = matched_name(shader, SHADER_NAMES)
            && used.insert(name.to_lowercase())
        {
            ShaderAlias::Matched(name)
        } else {
            let index = shader.index;
            let mut stem = format!("{index:03}_Shader_{index}");
            while !used.insert(format!("{stem}.fx").to_lowercase()) {
                stem.push('_');
            }
            ShaderAlias::Generated(format!("{stem}.fx"))
        };
        shader.alias = Some(alias);
    }
}

/// Parses one bank: `count: u32`, `count` entry offsets, then entries addressed from their own start.
fn parse_shader_bank(data: &[u8]) -> Result<Vec<ShaderEntry>> {
    if data.len() < 4 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(data);
    let count = r.read_u32()? as usize;
    if count > MAX_SHADERS || r.remaining() < count * 4 {
        return Ok(Vec::new());
    }
    let mut offsets = Vec::with_capacity(count);
    for _ in 0..count {
        offsets.push(r.read_u32()? as usize);
    }

    let mut shaders = Vec::with_capacity(count);
    for (index, &start) in offsets.iter().enumerate() {
        // A missing slot has offset zero. Keep its index for the other bank.
        if start < r.position() {
            shaders.push(empty_entry(index));
            continue;
        }
        let end = offsets[index + 1..]
            .iter()
            .copied()
            .find(|&next| next > start)
            .unwrap_or(data.len());
        let entry = data.get(start..end.min(data.len())).unwrap_or_default();
        shaders.push(parse_entry(index, entry).unwrap_or_else(|_| empty_entry(index)));
    }
    Ok(shaders)
}

fn empty_entry(index: usize) -> ShaderEntry {
    ShaderEntry {
        index,
        name: String::new(),
        alias: None,
        source: None,
        bytecode: Vec::new(),
        reflection: None,
        uses_background: false,
        parameters: Vec::new(),
    }
}

fn parse_entry(index: usize, entry: &[u8]) -> Result<ShaderEntry> {
    let mut r = ByteReader::new(entry);
    let name_off = r.read_u32()? as usize;
    let code_off = r.read_u32()? as usize;
    let params_off = r.read_u32()? as usize;
    let options = r.read_u32()?;

    let mut shader = empty_entry(index);
    shader.uses_background = (options & USES_BACKGROUND) != 0;
    shader.name = cstr_at(entry, name_off);
    shader.parameters = parse_parameters(entry, params_off).unwrap_or_default();

    let code = entry.get(code_off..).unwrap_or_default();
    if code.starts_with(DXBC_MAGIC) {
        shader.bytecode = split_dxbc(code);
        shader.reflection = shader.bytecode.first().and_then(|b| inspect_dxbc(b));
    } else if code_off != 0 {
        let text = cstr_at(entry, code_off);
        shader.source = (!text.trim().is_empty()).then_some(text);
    }
    Ok(shader)
}

fn cstr_at(data: &[u8], offset: usize) -> String {
    data.get(offset..)
        .and_then(|tail| ByteReader::new(tail).read_ansi_nul().ok())
        .unwrap_or_default()
}

/// `count: u32`, `types_offset: u32`, `names_offset: u32` (from the block start), one type byte per
/// parameter, then NUL-terminated names.
fn parse_parameters(entry: &[u8], offset: usize) -> Result<Vec<ShaderParam>> {
    let Some(block) = entry.get(offset..).filter(|_| offset != 0) else {
        return Ok(Vec::new());
    };
    let mut r = ByteReader::new(block);
    let count = r.read_u32()? as usize;
    let types_off = r.read_u32()? as usize;
    let names_off = r.read_u32()? as usize;
    let mut types = ByteReader::new(block.get(types_off..).unwrap_or_default());
    let mut names = ByteReader::new(block.get(names_off..).unwrap_or_default());
    (0..count.min(256))
        .map(|_| {
            Ok(ShaderParam {
                param_type: types.read_u8()?,
                name: names.read_ansi_nul()?,
            })
        })
        .collect()
}

/// Splits back-to-back `DXBC` containers using the total size each one declares at offset 24.
fn split_dxbc(mut code: &[u8]) -> Vec<Vec<u8>> {
    let mut parts = Vec::new();
    while let Some(start) = code.windows(4).position(|w| w == DXBC_MAGIC) {
        let container = &code[start..];
        let Some(size) = u32_at(container, 24).map(|s| s as usize) else {
            break;
        };
        if size < 32 || size > container.len() {
            break;
        }
        parts.push(container[..size].to_vec());
        code = &container[size..];
    }
    parts
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// Reads shader model, part list, instruction count, and bound names from a `DXBC` container.
fn inspect_dxbc(blob: &[u8]) -> Option<DxbcInfo> {
    let mut info = DxbcInfo::default();
    let count = u32_at(blob, 28)?.min(32) as usize;
    for i in 0..count {
        let offset = u32_at(blob, 32 + i * 4)? as usize;
        let tag = blob.get(offset..offset + 4)?;
        let size = u32_at(blob, offset + 4)? as usize;
        let body = blob.get(offset + 8..(offset + 8).checked_add(size)?)?;
        info.parts.push(String::from_utf8_lossy(tag).into_owned());
        match tag {
            b"SHDR" | b"SHEX" => {
                let version = u32_at(body, 0)?;
                let stage = match version >> 16 {
                    0 => "ps",
                    1 => "vs",
                    2 => "gs",
                    5 => "cs",
                    _ => "unknown",
                };
                info.shader_model = Some(format!(
                    "{stage}_{}_{}",
                    (version >> 4) & 0xF,
                    version & 0xF
                ));
            }
            b"STAT" => info.instruction_count = u32_at(body, 0),
            b"RDEF" => read_resource_definitions(body, &mut info),
            _ => {}
        }
    }
    Some(info)
}

/// Collects names from an `RDEF` part. Records are 40-byte variables, 32-byte resource bindings, and
/// 24-byte constant buffers, each starting with a name offset relative to the part body.
fn read_resource_definitions(body: &[u8], info: &mut DxbcInfo) {
    let field = |offset: usize| u32_at(body, offset).map(|v| v as usize);
    let (Some(buffers), Some(buffers_off), Some(bindings), Some(bindings_off)) =
        (field(0), field(4), field(8), field(12))
    else {
        return;
    };
    let name_at = |offset: usize| field(offset).map(|o| cstr_at(body, o));
    for i in 0..bindings.min(128) {
        if let Some(name) = name_at(bindings_off + i * 32) {
            info.resources.push(name);
        }
    }
    // Shader model 5 enlarges each variable record to 40 bytes; earlier models use 24.
    let variable_size = match field(16).map(|v| (v >> 8) & 0xFF) {
        Some(major) if major >= 5 => 40,
        _ => 24,
    };
    for i in 0..buffers.min(32) {
        let base = buffers_off + i * 24;
        let (Some(count), Some(offset)) = (field(base + 4), field(base + 8)) else {
            break;
        };
        for v in 0..count.min(256) {
            if let Some(name) = name_at(offset + v * variable_size) {
                info.constants.push(name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bank(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut out = (entries.len() as u32).to_le_bytes().to_vec();
        let mut offset = 4 + entries.len() * 4;
        for e in entries {
            out.extend((offset as u32).to_le_bytes());
            offset += e.len();
        }
        out.extend(entries.concat());
        out
    }

    fn entry(name: &str, code: &[u8], params: &[(u8, &str)]) -> Vec<u8> {
        let name_off = 24u32;
        let code_off = name_off + name.len() as u32 + 1;
        let params_off = code_off + code.len() as u32 + 1;
        let mut out = Vec::new();
        for v in [name_off, code_off, params_off, 0x201, code.len() as u32, 0] {
            out.extend(v.to_le_bytes());
        }
        out.extend(name.as_bytes());
        out.push(0);
        out.extend(code);
        out.push(0);
        out.extend((params.len() as u32).to_le_bytes());
        out.extend(12u32.to_le_bytes());
        out.extend((12 + params.len() as u32).to_le_bytes());
        out.extend(params.iter().map(|p| p.0));
        for (_, n) in params {
            out.extend(n.as_bytes());
            out.push(0);
        }
        out
    }

    fn dxbc() -> Vec<u8> {
        let mut body = b"SHDR".to_vec();
        body.extend(8u32.to_le_bytes());
        body.extend(0x40u32.to_le_bytes());
        body.extend(2u32.to_le_bytes());
        let total = 36 + body.len() as u32;
        let mut out = DXBC_MAGIC.to_vec();
        out.extend([0; 16]);
        for v in [1u32, total, 1, 36] {
            out.extend(v.to_le_bytes());
        }
        out.extend(body);
        out
    }

    #[test]
    fn merges_compiled_and_source_banks() {
        let code = [dxbc(), dxbc()].concat();
        let primary = bank(&[entry("", &code, &[(1, "zoom"), (0, "dir")])]);
        let dx9 = bank(&[entry("Lens.fx", b"sampler2D img;", &[])]);

        let shaders = parse_shader_banks(Some(&primary), Some(&dx9)).unwrap();

        let shader = &shaders[0];
        assert_eq!(shader.name, "Lens.fx");
        assert_eq!(shader.source.as_deref(), Some("sampler2D img;"));
        assert_eq!(shader.bytecode.len(), 2);
        assert!(shader.uses_background);
        assert_eq!(
            shader.reflection.as_ref().unwrap().shader_model.as_deref(),
            Some("ps_4_0")
        );
        let names: Vec<_> = shader
            .parameters
            .iter()
            .map(|p| (p.param_type, p.name.as_str()))
            .collect();
        assert_eq!(names, [(1, "zoom"), (0, "dir")]);
    }

    #[test]
    fn a_missing_slot_does_not_extend_the_previous_shader() {
        let primary = &mut bank(&[entry("", &dxbc(), &[]), vec![], entry("", &dxbc(), &[])]);
        primary[8..12].fill(0);
        let source = bank(&[
            entry("First.fx", b"first", &[]),
            entry("Second.fx", b"second", &[]),
            entry("Third.fx", b"third", &[]),
            entry("Last.fx", b"last", &[]),
        ]);
        let shaders = parse_shader_banks(Some(primary), Some(&source)).unwrap();
        assert_eq!(shaders.len(), 4);
        assert_eq!(shaders[0].bytecode, [dxbc()]);
        assert_eq!(shaders[1].bytecode, Vec::<Vec<u8>>::new());
        assert_eq!(shaders[1].source.as_deref(), Some("second"));
        assert!(shaders[1].uses_background);
        assert_eq!(shaders[2].bytecode, [dxbc()]);
        assert_eq!(shaders[3].file_name(), Some("Last.fx"));
    }

    #[test]
    fn stripped_names_do_not_collide_with_existing_names_or_fill_empty_slots() {
        let source = bank(&[
            entry("", b"first", &[]),
            entry("000_shader_0.fx", b"second", &[]),
            entry("", b"", &[]),
            entry("", b"first", &[]),
        ]);
        let shaders = parse_shader_banks(None, Some(&source)).unwrap();
        assert_eq!(shaders[0].name, "");
        assert_eq!(shaders[0].file_name(), Some("000_Shader_0_.fx"));
        assert_eq!(shaders[1].file_name(), Some("000_shader_0.fx"));
        assert!(shaders[1].alias.is_none());
        assert_eq!(shaders[2].file_name(), None);
        assert_eq!(shaders[3].file_name(), Some("003_Shader_3.fx"));
    }

    #[test]
    fn inferring_a_name_requires_both_source_and_bytecode() {
        // SHA-256 of "compiledsource".
        const CATALOG: &str =
            "72fb9670d82fa865266a1a57cb6e4dfb9cbca2a98262605e5c9f19f9dfd8e897 Test.fx";
        let mut shader = empty_entry(0);
        shader.bytecode.push(b"compiled".to_vec());
        assert_eq!(matched_name(&shader, CATALOG), None);
        shader.source = Some("source".into());
        assert_eq!(matched_name(&shader, CATALOG), Some("Test.fx"));
        shader.source = Some("changed".into());
        assert_eq!(matched_name(&shader, CATALOG), None);
        shader.source = Some("source".into());
        shader.bytecode[0].push(1);
        assert_eq!(matched_name(&shader, CATALOG), None);
    }

    #[test]
    fn shader_catalog_has_unique_fingerprints_and_plain_filenames() {
        let mut ids = HashSet::new();
        for line in SHADER_NAMES.lines() {
            let (id, name) = line.split_once(' ').unwrap();
            assert_eq!(id.len(), 64);
            assert!(
                id.bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            );
            assert!(ids.insert(id));
            let stem = name.strip_suffix(".fx").unwrap();
            assert_ne!(stem, "");
            assert!(
                stem.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            );
        }
    }

    #[test]
    fn rejects_truncated_banks() {
        assert!(
            parse_shader_banks(Some(&[9, 0, 0, 0, 1]), None)
                .unwrap()
                .is_empty()
        );
        let mut broken = bank(&[entry("a", b"DXBC", &[(1, "x")])]);
        broken.truncate(30);
        assert!(parse_shader_banks(Some(&broken), None).is_ok());
    }
}
