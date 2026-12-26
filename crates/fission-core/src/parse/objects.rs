use crate::ast::{
    AlterableString, AlterableValue, Animation, AnimationDirection, BackdropFill, BackdropShape,
    CounterDisplay, ExtensionInfo, ObjectInfo, ObjectVisual, ScalarValue, builtin_object_type_name,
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
            visible_at_start: true,
            visual: None,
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
            visible_at_start: true,
            visual: None,
            common_size: common_payload.as_ref().map_or(0, Vec::len),
        };

        if let Some(ref common) = common_payload {
            enrich_from_object_common(&mut obj, common, ctx);
        }
        objects.push(obj);
    }

    Ok(objects)
}

/// Set in the second flags word of `ObjectCommon` when the object is shown at frame start.
const VISIBLE_AT_START: u16 = 0x08;

/// Offsets of the blocks inside an `ObjectCommon` payload. Zero means absent.
struct CommonOffsets {
    animations: usize,
    counter: usize,
    /// Text, or the way a counter is displayed.
    display: usize,
    values: usize,
    strings: usize,
}

impl CommonOffsets {
    /// The movement block directly follows the fixed-size header, so it identifies the field order:
    /// builds up to 283 store its offset first, later ones store the animations offset there.
    fn read(data: &[u8]) -> Result<Self> {
        const MOVEMENTS_START: usize = 70;
        let word = |at: usize| -> Result<usize> {
            let mut r = ByteReader::new(data);
            r.seek(at)?;
            Ok(usize::from(r.read_u16()?))
        };
        let (animations, counter, display) = if word(0x04)? == MOVEMENTS_START {
            (word(0x06)?, word(0x0A)?, word(0x0C)?)
        } else {
            (word(0x04)?, word(0x0E)?, word(0x24)?)
        };
        Ok(Self {
            animations,
            counter,
            display,
            values: word(0x26)?,
            strings: word(0x28)?,
        })
    }
}

/// Fills in properties, initial values, and appearance from an `ObjectCommon` payload.
fn enrich_from_object_common(obj: &mut ObjectInfo, data: &[u8], ctx: &ParseContext) {
    match obj.object_type {
        0 => obj.visual = parse_quick_backdrop(data).ok(),
        1 => obj.visual = parse_backdrop(data).ok(),
        2.. if data.len() >= 64 => {
            // A damaged block must not hide the ones that parsed.
            let _ = enrich_frame_object(obj, data, ctx);
        }
        _ => {}
    }
}

fn enrich_frame_object(obj: &mut ObjectInfo, data: &[u8], ctx: &ParseContext) -> Result<()> {
    let offsets = CommonOffsets::read(data)?;
    let block = |offset: usize| data.get(offset..).filter(|b| offset > 0 && !b.is_empty());

    let mut r = ByteReader::new(data);
    r.seek(0x14)?;
    for _ in 0..8 {
        let qualifier = r.read_u16()?;
        if qualifier == 0xFFFF {
            break;
        }
        obj.qualifiers.push(qualifier);
    }
    r.seek(0x2A)?;
    obj.visible_at_start = (r.read_u16()? & VISIBLE_AT_START) != 0;

    if let Some(values) = block(offsets.values) {
        let _ = parse_alterable_values(obj, values);
    }
    if let Some(strings) = block(offsets.strings) {
        let _ = parse_alterable_strings(obj, strings, ctx);
    }
    match obj.object_type {
        2 => {
            if let Some(animations) = block(offsets.animations) {
                obj.visual = parse_animations(animations)
                    .ok()
                    .map(|animations| ObjectVisual::Active { animations });
            }
        }
        3 => {
            if let Some(text) = block(offsets.display) {
                let _ = parse_text(obj, text, ctx);
            }
        }
        // Score, Lives, and Counter share the display block.
        5..=7 => {
            if let Some(display) = block(offsets.display) {
                obj.visual = parse_counter_display(display).ok();
            }
            if let Some(mut counter) = block(offsets.counter).map(ByteReader::new)
                && obj.object_type == 7
                && counter.skip(2).is_ok()
            {
                obj.counter_initial = counter.read_i32().ok();
            }
        }
        _ => {}
    }
    Ok(())
}

fn parse_alterable_values(obj: &mut ObjectInfo, block: &[u8]) -> Result<()> {
    let mut r = ByteReader::new(block);
    let count = usize::from(r.read_u16()?).min(260);
    for index in 0..count {
        obj.alterable_values.push(AlterableValue {
            index,
            name: None,
            initial: ScalarValue::Int(r.read_i32()?),
        });
    }
    obj.initial_flags = r.read_u32()?;
    Ok(())
}

fn parse_alterable_strings(obj: &mut ObjectInfo, block: &[u8], ctx: &ParseContext) -> Result<()> {
    let mut r = ByteReader::new(block);
    let count = usize::from(r.read_u16()?).min(260);
    for index in 0..count {
        obj.alterable_strings.push(AlterableString {
            index,
            name: None,
            initial: r.read_cstr(ctx.unicode)?,
        });
    }
    Ok(())
}

/// Text: `size`, `width`, `height`, paragraph count, then offsets to `font: u16`, `flags: u16`,
/// `color: u32`, and the string.
fn parse_text(obj: &mut ObjectInfo, block: &[u8], ctx: &ParseContext) -> Result<()> {
    let mut r = ByteReader::new(block);
    let _size = r.read_u32()?;
    let width = r.read_u32()?;
    let height = r.read_u32()?;
    let count = (r.read_u32()? as usize).min(4096);
    for _ in 0..count {
        let offset = r.read_u32()? as usize;
        let mut paragraph = ByteReader::new(block.get(offset..).unwrap_or_default());
        let font = paragraph.read_u16()?;
        let _flags = paragraph.read_u16()?;
        let color = paragraph.read_u32()?;
        obj.initial_paragraphs
            .push(paragraph.read_cstr(ctx.unicode)?);
        obj.visual.get_or_insert(ObjectVisual::Text {
            width,
            height,
            font,
            color,
        });
    }
    Ok(())
}

fn parse_counter_display(block: &[u8]) -> Result<ObjectVisual> {
    let mut r = ByteReader::new(block);
    let _size = r.read_u32()?;
    let width = r.read_u32()?;
    let height = r.read_u32()?;
    let _player = r.read_u16()?;
    let display = match r.read_u16()? {
        1 => CounterDisplay::Numbers,
        2 => CounterDisplay::VerticalBar,
        3 => CounterDisplay::HorizontalBar,
        4 => CounterDisplay::Animation,
        5 => CounterDisplay::Text,
        _ => CounterDisplay::Hidden,
    };
    let _flags = r.read_u16()?;
    let _font = r.read_u16()?;
    let images = if matches!(display, CounterDisplay::Numbers | CounterDisplay::Animation) {
        read_handles(&mut r)?
    } else {
        Vec::new()
    };
    Ok(ObjectVisual::Counter {
        width,
        height,
        display,
        images,
    })
}

fn read_handles(r: &mut ByteReader<'_>) -> Result<Vec<u16>> {
    let count = usize::from(r.read_u16()?);
    (0..count).map(|_| r.read_u16()).collect()
}

/// Animations: `size: u16`, `count: u16`, then one offset per sequence. A sequence holds 32
/// direction offsets relative to itself. Zero offsets are unused slots.
fn parse_animations(block: &[u8]) -> Result<Vec<Animation>> {
    let mut r = ByteReader::new(block);
    let _size = r.read_u16()?;
    let count = r.read_u16()?;
    let mut animations = Vec::new();
    for index in 0..count {
        let offset = usize::from(r.read_u16()?);
        let Some(sequence) = block.get(offset..).filter(|_| offset != 0) else {
            continue;
        };
        let mut offsets = ByteReader::new(sequence);
        let mut directions = Vec::new();
        for direction in 0..32 {
            let offset = usize::from(offsets.read_u16()?);
            let Some(data) = sequence.get(offset..).filter(|_| offset != 0) else {
                continue;
            };
            let mut d = ByteReader::new(data);
            directions.push(AnimationDirection {
                direction,
                min_speed: d.read_u8()?,
                max_speed: d.read_u8()?,
                repeat: d.read_u16()?,
                back_to: d.read_u16()?,
                frames: read_handles(&mut d)?,
            });
        }
        animations.push(Animation { index, directions });
    }
    Ok(animations)
}

/// Backdrop: `size: u32`, obstacle and collision modes, `width: u32`, `height: u32`, image handle.
fn parse_backdrop(data: &[u8]) -> Result<ObjectVisual> {
    let mut r = ByteReader::new(data);
    r.skip(8)?;
    Ok(ObjectVisual::Backdrop {
        width: r.read_u32()?,
        height: r.read_u32()?,
        image: r.read_u16()?,
    })
}

/// Quick Backdrop: the backdrop header, then border, shape, and fill instead of an image.
fn parse_quick_backdrop(data: &[u8]) -> Result<ObjectVisual> {
    let mut r = ByteReader::new(data);
    r.skip(8)?;
    let width = r.read_u32()?;
    let height = r.read_u32()?;
    let border_size = r.read_u16()?;
    let border_color = r.read_u32()?;
    let shape = match r.read_u16()? {
        1 => BackdropShape::Line,
        3 => BackdropShape::Ellipse,
        _ => BackdropShape::Rectangle,
    };
    let fill = match r.read_u16()? {
        1 => BackdropFill::Solid {
            color: r.read_u32()?,
        },
        2 => BackdropFill::Gradient {
            from: r.read_u32()?,
            to: r.read_u32()?,
            vertical: r.read_u16()? != 0,
        },
        3 => BackdropFill::Image {
            image: r.read_u16()?,
        },
        _ => BackdropFill::None,
    };
    Ok(ObjectVisual::QuickBackdrop {
        width,
        height,
        border_size,
        border_color,
        shape,
        fill,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(words: &[u16]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn reads_animation_directions() {
        // One used slot out of two, holding direction 0 and direction 8.
        let mut words = vec![0, 2, 0, 8];
        let mut offsets = [0u16; 32];
        offsets[0] = 64;
        offsets[8] = 76;
        words.extend(offsets);
        words.extend([0x3232, 1, 0, 2, 10, 11]);
        words.extend([0x6401, 0, 1, 1, 12]);

        let animations = parse_animations(&bytes(&words)).unwrap();

        assert_eq!(animations.len(), 1);
        assert_eq!(animations[0].index, 1);
        let [right, up] = animations[0].directions.as_slice() else {
            panic!("expected two directions");
        };
        assert_eq!((right.max_speed, &right.frames), (50, &vec![10, 11]));
        assert_eq!((up.direction, up.min_speed, up.repeat), (8, 1, 0));
    }

    #[test]
    fn reads_quick_backdrop_fill() {
        let words = [
            38, 0, 0, 1, 1024, 0, 768, 0, 2, 0xFFFF, 0xFF, 2, 3, 3067, 0, 0, 0,
        ];
        assert_eq!(
            parse_quick_backdrop(&bytes(&words)).unwrap(),
            ObjectVisual::QuickBackdrop {
                width: 1024,
                height: 768,
                border_size: 2,
                border_color: 0x00FF_FFFF,
                shape: BackdropShape::Rectangle,
                fill: BackdropFill::Image { image: 3067 },
            }
        );
    }

    #[test]
    fn detects_both_field_orders() {
        let mut old = vec![0u16; 40];
        old[2] = 70;
        old[3] = 116;
        let mut new = vec![0u16; 40];
        new[2] = 116;
        new[3] = 70;
        new[7] = 130;
        assert_eq!(CommonOffsets::read(&bytes(&old)).unwrap().animations, 116);
        let offsets = CommonOffsets::read(&bytes(&new)).unwrap();
        assert_eq!((offsets.animations, offsets.counter), (116, 130));
    }
}
