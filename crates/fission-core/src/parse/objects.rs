use crate::ast::{
    AlterableString, AlterableValue, ExtensionInfo, ObjectInfo, ScalarValue,
    builtin_object_type_name,
};
use crate::chunks::{ParseContext, chunk_id, decode_chunk_payload, scan_chunks};
use crate::crypto::decompress_mode1;
use crate::error::Result;
use crate::reader::ByteReader;

/// Parses all objects from either Fusion 2.5+ split chunks (`0x2253`..`0x2257`)
/// or classic `FrameItems` (`0x2229` / `0x223F`).
#[allow(clippy::too_many_arguments)]
pub fn parse_objects(
    ctx: &ParseContext,
    extensions: &[ExtensionInfo],
    frame_items: Option<&[u8]>,
    obj_headers: Option<&[u8]>,
    obj_names: Option<&[u8]>,
    obj_shaders: Option<&[u8]>,
    obj_props: Option<&[u8]>,
    obj_prop_offsets: Option<&[u8]>,
) -> Result<Vec<ObjectInfo>> {
    if let Some(headers) = obj_headers {
        parse_objects_plus(
            ctx,
            extensions,
            headers,
            obj_names,
            obj_shaders,
            obj_props,
            obj_prop_offsets,
        )
    } else if let Some(items) = frame_items {
        parse_objects_classic(ctx, extensions, items)
    } else {
        Ok(Vec::new())
    }
}

fn resolve_type_name(object_type: i16, extensions: &[ExtensionInfo]) -> String {
    if object_type >= 32
        && let Some(ext) = extensions.iter().find(|e| e.object_type == object_type)
    {
        return ext.name.clone();
    }
    builtin_object_type_name(object_type).to_string()
}

/// Fusion 2.5+ split object tables (`0x2253` headers, `0x2254` names, `0x2255` shaders,
/// `0x2256` compressed properties, `0x2257` property offsets).
fn parse_objects_plus(
    ctx: &ParseContext,
    extensions: &[ExtensionInfo],
    headers: &[u8],
    names_raw: Option<&[u8]>,
    shaders_raw: Option<&[u8]>,
    props_raw: Option<&[u8]>,
    offsets_raw: Option<&[u8]>,
) -> Result<Vec<ObjectInfo>> {
    let count = headers.len() / 16;
    let mut hr = ByteReader::new(headers);
    let mut nr = names_raw.map(ByteReader::new);
    let mut sr = shaders_raw.map(ByteReader::new);

    let offsets: Vec<usize> = if let Some(raw) = offsets_raw {
        raw.as_chunks::<4>()
            .0
            .iter()
            .map(|&b| u32::from_le_bytes(b) as usize)
            .collect()
    } else {
        Vec::new()
    };

    let mut objects = Vec::with_capacity(count);
    for idx in 0..count {
        let handle = hr.read_u16()?;
        let object_type = hr.read_i16()?;
        let flags = hr.read_u16()?;
        let _reserved = hr.read_u16()?;
        let ink_effect = hr.read_u32()?;
        let ink_effect_param = hr.read_u32()?;

        let name = nr
            .as_mut()
            .and_then(|r| r.read_cstr(ctx.unicode).ok())
            .unwrap_or_else(|| format!("Object_{handle}"));

        let shader_index = sr.as_mut().and_then(|r| {
            let shader = r.read_i32().ok()?;
            // 2.5+ ObjectShaders stores shader_id + param_count + params; simple check when valid
            if shader >= 0 && r.remaining() >= 4 {
                let pcount = r.read_u32().ok()? as usize;
                let _ = r.skip(pcount.saturating_mul(4));
            }
            (shader >= 0).then_some(shader)
        });

        let mut obj = ObjectInfo {
            handle,
            object_type,
            type_name: resolve_type_name(object_type, extensions),
            name,
            flags,
            ink_effect,
            ink_effect_param,
            qualifiers: Vec::new(),
            alterable_values: Vec::new(),
            alterable_strings: Vec::new(),
            initial_flags: 0,
            initial_paragraphs: Vec::new(),
            counter_initial: None,
            shader_index,
            common_size: 0,
        };

        if let (Some(props), Some(&off)) = (props_raw, offsets.get(idx))
            && off + 8 <= props.len()
            && let Ok(common_bytes) = decompress_mode1(&props[off..])
        {
            obj.common_size = common_bytes.len();
            enrich_from_object_common(&mut obj, &common_bytes, ctx);
        }

        objects.push(obj);
    }

    Ok(objects)
}

/// Classic Fusion 2.5 `FrameItems` (`0x2229` / `0x223F`) with nested `0x4444..0x7F7F` chunks.
fn parse_objects_classic(
    ctx: &ParseContext,
    extensions: &[ExtensionInfo],
    data: &[u8],
) -> Result<Vec<ObjectInfo>> {
    if data.len() < 4 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(data);
    let count = r.read_u32()? as usize;
    let mut objects = Vec::with_capacity(count.min(4096));

    for _ in 0..count {
        if r.remaining() < 8 {
            break;
        }
        let sub_start = r.position();
        let sub_chunks = scan_chunks(data, sub_start)?;
        if let Some(last) = sub_chunks.last() {
            r.seek(last.data_offset + last.raw_size)?;
        } else {
            break;
        }

        let mut handle = 0u16;
        let mut object_type = 0i16;
        let mut flags = 0u16;
        let mut ink_effect = 0u32;
        let mut ink_effect_param = 0u32;
        let mut name = String::new();
        let mut common_payload: Option<Vec<u8>> = None;

        for sc in &sub_chunks {
            match sc.id {
                chunk_id::OBJECT_INFO_HEADER => {
                    if let Ok(payload) = decode_chunk_payload(data, sc, ctx)
                        && payload.len() >= 16
                    {
                        let mut pr = ByteReader::new(&payload);
                        handle = pr.read_u16().unwrap_or(0);
                        object_type = pr.read_i16().unwrap_or(0);
                        flags = pr.read_u16().unwrap_or(0);
                        let _ = pr.read_u16();
                        ink_effect = pr.read_u32().unwrap_or(0);
                        ink_effect_param = pr.read_u32().unwrap_or(0);
                    }
                }
                chunk_id::OBJECT_INFO_NAME => {
                    if let Ok(payload) = decode_chunk_payload(data, sc, ctx) {
                        name = ByteReader::new(&payload)
                            .read_cstr(ctx.unicode)
                            .unwrap_or_default();
                    }
                }
                chunk_id::OBJECT_COMMON => {
                    if let Ok(payload) = decode_chunk_payload(data, sc, ctx) {
                        common_payload = Some(payload.into_owned());
                    }
                }
                _ => {}
            }
        }

        let mut obj = ObjectInfo {
            handle,
            object_type,
            type_name: resolve_type_name(object_type, extensions),
            name: if name.is_empty() {
                format!("Object_{handle}")
            } else {
                name
            },
            flags,
            ink_effect,
            ink_effect_param,
            qualifiers: Vec::new(),
            alterable_values: Vec::new(),
            alterable_strings: Vec::new(),
            initial_flags: 0,
            initial_paragraphs: Vec::new(),
            counter_initial: None,
            shader_index: None,
            common_size: common_payload.as_ref().map_or(0, Vec::len),
        };

        if let Some(ref common) = common_payload {
            enrich_from_object_common(&mut obj, common, ctx);
        }
        objects.push(obj);
    }

    Ok(objects)
}

/// Extracts qualifiers, alterable values/strings, initial flags, and counter/paragraph data
/// from an `ObjectCommon` payload (object types >= 2).
fn enrich_from_object_common(obj: &mut ObjectInfo, data: &[u8], ctx: &ParseContext) {
    // Only Active / String / Counter / Extension / etc. (type >= 2) use ObjectCommon.
    if obj.object_type < 2 || data.len() < 64 {
        return;
    }

    let mut r = ByteReader::new(data);
    let Ok(_size) = r.read_u32() else { return };
    // Offset fields differ slightly between 2.5 and earlier builds; in Fusion 2.5 (build >= 280):
    // 0x04: movements_offset (u16), 0x06: animations_offset (u16), 0x08: version (u16),
    // 0x0A: counter_offset (u16), 0x0C: data_offset (u16), 0x0E: free (u16),
    // 0x10: flags (u32), 0x14: qualifiers [u16; 8] (16 bytes),
    // 0x24: extension_offset (u16), 0x26: values_offset (u16), 0x28: strings_offset (u16)
    let _movements_off = r.read_u16().unwrap_or(0) as usize;
    let _animations_off = r.read_u16().unwrap_or(0) as usize;
    let _version = r.read_u16().unwrap_or(0);
    let _counter_off = r.read_u16().unwrap_or(0) as usize;
    let data_off = r.read_u16().unwrap_or(0) as usize;
    let _free = r.read_u16().unwrap_or(0);
    let _oc_flags = r.read_u32().unwrap_or(0);

    for _ in 0..8 {
        if let Ok(q) = r.read_u16() {
            if q == 0xFFFF {
                break;
            }
            obj.qualifiers.push(q);
        }
    }
    let _ = r.seek(0x24);
    let _ext_off = r.read_u16().unwrap_or(0) as usize;
    let values_off = r.read_u16().unwrap_or(0) as usize;
    let strings_off = r.read_u16().unwrap_or(0) as usize;

    // Parse initial Alterable Values if present.
    if values_off > 0 && values_off + 2 <= data.len() {
        let mut vr = ByteReader::new(&data[values_off..]);
        if let Ok(vcount) = vr.read_u16() {
            let vcount = usize::from(vcount).min(260);
            for i in 0..vcount {
                if let Ok(val) = vr.read_i32() {
                    obj.alterable_values.push(AlterableValue {
                        index: i,
                        name: None,
                        initial: ScalarValue::Int(val),
                    });
                }
            }
            if let Ok(init_flags) = vr.read_u32() {
                obj.initial_flags = init_flags;
            }
        }
    }

    // Parse initial Alterable Strings if present.
    if strings_off > 0 && strings_off + 2 <= data.len() {
        let mut sr = ByteReader::new(&data[strings_off..]);
        if let Ok(scount) = sr.read_u16() {
            let scount = usize::from(scount).min(260);
            for i in 0..scount {
                if let Ok(val) = sr.read_cstr(ctx.unicode) {
                    obj.alterable_strings.push(AlterableString {
                        index: i,
                        name: None,
                        initial: val,
                    });
                }
            }
        }
    }

    // Counter initial value (ObjectType == 7)
    if obj.object_type == 7 && data_off > 0 && data_off + 6 <= data.len() {
        let mut cr = ByteReader::new(&data[data_off..]);
        if let Ok(_csize) = cr.read_u16()
            && let Ok(init_val) = cr.read_i32()
        {
            obj.counter_initial = Some(init_val);
        }
    }

    // String object initial paragraphs (ObjectType == 3)
    if obj.object_type == 3 && data_off > 0 && data_off + 12 <= data.len() {
        let mut pr = ByteReader::new(&data[data_off..]);
        if pr.skip(12).is_ok()
            && let Ok(pcount) = pr.read_u32()
        {
            let pcount = (pcount as usize).min(512);
            let mut poffs = Vec::with_capacity(pcount);
            for _ in 0..pcount {
                if let Ok(o) = pr.read_u32() {
                    poffs.push(o as usize);
                }
            }
            for poff in poffs {
                if data_off + poff + 6 <= data.len() {
                    let mut tr = ByteReader::new(&data[data_off + poff..]);
                    // font_handle(u16) + flags(u16) + color(u32) -> wait: 6 or 8 bytes; skip to string
                    if tr.skip(6).is_ok()
                        && let Ok(text) = tr.read_cstr(ctx.unicode)
                    {
                        obj.initial_paragraphs.push(text);
                    }
                }
            }
        }
    }
}
