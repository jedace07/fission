// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::Package;
use crate::ast::{
    AlterableString, AlterableValue, Animation, AnimationDirection, BackdropFill, BackdropShape,
    CounterDisplay, ExtensionInfo, ObjectInfo, ObjectVisual, ScalarValue, builtin_object_type_name,
};
use crate::chunks::{ParseContext, chunk_id, decode_chunk_payload, scan_chunks};
use crate::crypto::decompress_mode1;
use crate::error::Result;
use crate::reader::ByteReader;

/// An object as the game stores it, before its properties are interpreted.
#[derive(Debug, Clone, Default)]
pub struct RawObject {
    pub handle: u16,
    pub object_type: i16,
    pub flags: u16,
    pub ink_effect: u32,
    pub ink_effect_param: u32,
    /// `None` when the game does not store names.
    pub name: Option<String>,
    pub shader: Option<ObjectShader>,
    /// `ObjectCommon` payload, or empty.
    pub common: Vec<u8>,
}

/// The shader that draws an object, with the initial values of its parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectShader {
    pub index: i32,
    /// An `i32` or `f32` each, as the shader's parameter types say.
    pub parameters: Vec<[u8; 4]>,
}

impl RawObject {
    #[must_use]
    pub fn display_name(&self) -> String {
        let name = self.name.clone().filter(|n| !n.is_empty());
        name.unwrap_or_else(|| format!("Object_{}", self.handle))
    }
}

/// Reads the stored objects from either the split chunks of Fusion 2.5+ (`0x2253`..`0x2257`) or
/// classic `FrameItems` (`0x2229` / `0x223F`).
pub fn read_objects(package: &Package) -> Result<Vec<RawObject>> {
    if let Some(headers) = package.read_chunk_by_id(chunk_id::OBJECT_HEADERS)? {
        return read_objects_plus(package, &headers);
    }
    let items = package
        .read_chunk_by_id(chunk_id::FRAME_ITEMS)?
        .or(package.read_chunk_by_id(chunk_id::FRAME_ITEMS_2)?);
    items.map_or_else(
        || Ok(Vec::new()),
        |items| read_objects_classic(&items, package.context()),
    )
}

/// Interprets stored objects.
#[must_use]
pub fn parse_objects(
    objects: &[RawObject],
    extensions: &[ExtensionInfo],
    ctx: &ParseContext,
) -> Vec<ObjectInfo> {
    objects
        .iter()
        .map(|raw| {
            let mut object = ObjectInfo {
                handle: raw.handle,
                object_type: raw.object_type,
                type_name: resolve_type_name(raw.object_type, extensions),
                name: raw.display_name(),
                flags: raw.flags,
                ink_effect: raw.ink_effect,
                ink_effect_param: raw.ink_effect_param,
                shader_index: raw.shader.as_ref().map(|s| s.index),
                visible_at_start: true,
                common_size: raw.common.len(),
                ..ObjectInfo::default()
            };
            enrich_from_object_common(&mut object, &raw.common, ctx);
            object
        })
        .collect()
}

fn resolve_type_name(object_type: i16, extensions: &[ExtensionInfo]) -> String {
    if object_type >= 32
        && let Some(ext) = extensions.iter().find(|e| e.object_type == object_type)
    {
        return ext.name.clone();
    }
    builtin_object_type_name(object_type).to_string()
}

impl RawObject {
    /// Reads the 16-byte `ObjectInfoHeader`.
    fn from_header(r: &mut ByteReader<'_>) -> Result<Self> {
        Ok(Self {
            handle: r.read_u16()?,
            object_type: r.read_i16()?,
            flags: r.read_u16()?,
            ink_effect: {
                r.skip(2)?;
                r.read_u32()?
            },
            ink_effect_param: r.read_u32()?,
            ..Self::default()
        })
    }
}

impl ObjectShader {
    /// Reads a record of `ObjectShaders`: its size, or 0 for none, then the shader.
    fn read_sized(r: &mut ByteReader<'_>) -> Result<Option<Self>> {
        let size = r.read_u32()? as usize;
        if size == 0 {
            return Ok(None);
        }
        Self::read(&mut ByteReader::new(r.read_bytes(size)?))
    }

    /// Reads a shader index, then the parameter count and the parameters.
    fn read(r: &mut ByteReader<'_>) -> Result<Option<Self>> {
        let index = r.read_i32()?;
        if index < 0 {
            return Ok(None);
        }
        let count = r.read_u32()? as usize;
        let (parameters, _) = r.read_bytes(count.saturating_mul(4))?.as_chunks::<4>();
        Ok(Some(Self {
            index,
            parameters: parameters.to_vec(),
        }))
    }
}

/// Fusion 2.5+ split object tables: headers, names, shaders, compressed properties, and the offsets
/// of the properties.
fn read_objects_plus(package: &Package, headers: &[u8]) -> Result<Vec<RawObject>> {
    let ctx = package.context();
    let names = package.read_chunk_by_id(chunk_id::OBJECT_NAMES)?;
    let shaders = package.read_chunk_by_id(chunk_id::OBJECT_SHADERS)?;
    let properties = package.read_chunk_by_id(chunk_id::OBJECT_PROPERTIES)?;
    let offsets = package.read_chunk_by_id(chunk_id::OBJECT_PROP_OFFSETS)?;

    let mut headers = ByteReader::new(headers);
    let mut names = names.as_deref().map(ByteReader::new);
    let mut shaders = shaders.as_deref().map(ByteReader::new);
    let (offsets, _) = offsets.as_deref().unwrap_or_default().as_chunks::<4>();

    let mut objects = Vec::new();
    while headers.remaining() >= 16 {
        let mut object = RawObject::from_header(&mut headers)?;
        object.name = names.as_mut().and_then(|r| r.read_cstr(ctx.unicode).ok());
        object.shader = shaders
            .as_mut()
            .and_then(|r| ObjectShader::read_sized(r).ok().flatten());
        let offset = offsets.get(objects.len());
        let stored = offset.and_then(|&offset| {
            properties
                .as_deref()?
                .get(u32::from_le_bytes(offset) as usize..)
        });
        if let Some(common) = stored.and_then(|bytes| decompress_mode1(bytes).ok()) {
            object.common = common;
        }
        objects.push(object);
    }
    Ok(objects)
}

/// Classic `FrameItems`: a count, then a nested chunk stream (`0x4444..0x7F7F`) per object.
fn read_objects_classic(data: &[u8], ctx: &ParseContext) -> Result<Vec<RawObject>> {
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
        let chunks = scan_chunks(data, r.position())?;
        let Some(last) = chunks.last() else {
            break;
        };
        r.seek(last.data_offset + last.raw_size)?;

        let mut object = RawObject::default();
        for chunk in &chunks {
            let Ok(payload) = decode_chunk_payload(data, chunk, ctx) else {
                continue;
            };
            let mut payload_reader = ByteReader::new(&payload);
            match chunk.id {
                chunk_id::OBJECT_INFO_HEADER if payload.len() >= 16 => {
                    object = RawObject {
                        name: object.name,
                        shader: object.shader,
                        common: object.common,
                        ..RawObject::from_header(&mut payload_reader)?
                    };
                }
                chunk_id::OBJECT_INFO_NAME => {
                    object.name = payload_reader.read_cstr(ctx.unicode).ok();
                }
                chunk_id::OBJECT_INFO_SHADER => {
                    object.shader = ObjectShader::read(&mut payload_reader).ok().flatten();
                }
                chunk_id::OBJECT_COMMON => object.common = payload.into_owned(),
                _ => {}
            }
        }
        objects.push(object);
    }
    Ok(objects)
}

/// Set in the second flags word of `ObjectCommon` when the object is shown at frame start.
const VISIBLE_AT_START: u16 = 0x08;

/// Offsets of the blocks inside an `ObjectCommon` payload. Zero means absent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommonOffsets {
    pub movements: usize,
    pub animations: usize,
    pub counter: usize,
    /// Text, or the way a counter is displayed.
    pub display: usize,
    /// Settings of an extension object.
    pub extension: usize,
    pub values: usize,
    pub strings: usize,
}

impl CommonOffsets {
    /// The movement block directly follows the fixed-size header, so it identifies the field order:
    /// builds up to 283 store its offset first, later ones store the animations offset there.
    pub fn read(data: &[u8]) -> Result<Self> {
        const MOVEMENTS_START: usize = 70;
        let word = |at: usize| -> Result<usize> {
            let mut r = ByteReader::new(data);
            r.seek(at)?;
            Ok(usize::from(r.read_u16()?))
        };
        let is_old = word(0x04)? == MOVEMENTS_START;
        let [movements, animations, counter, display, extension] = if is_old {
            [0x04, 0x06, 0x0A, 0x0C, 0x24]
        } else {
            [0x06, 0x04, 0x0E, 0x24, 0x0C]
        };
        Ok(Self {
            movements: word(movements)?,
            animations: word(animations)?,
            counter: word(counter)?,
            display: word(display)?,
            extension: word(extension)?,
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
pub fn parse_animations(block: &[u8]) -> Result<Vec<Animation>> {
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
pub fn parse_quick_backdrop(data: &[u8]) -> Result<ObjectVisual> {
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
    fn reads_shaders_of_split_tables() {
        let mut data = Vec::new();
        for word in [0u32, 12, 3, 1, 0x3F80_0000, 8, u32::MAX, 0] {
            data.extend(word.to_le_bytes());
        }
        let mut r = ByteReader::new(&data);
        let mut next = || ObjectShader::read_sized(&mut r).unwrap();

        assert!(next().is_none());
        let shader = next().unwrap();
        assert_eq!(shader.index, 3);
        assert_eq!(shader.parameters, [1.0f32.to_le_bytes()]);
        assert!(next().is_none());
        assert_eq!(r.remaining(), 0);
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
