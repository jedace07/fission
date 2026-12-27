// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Converts objects from the properties that the runtime needs to what the editor stores.

use fission_core::Project;
use fission_core::ast::{BackdropFill, BackdropShape, ObjectVisual};
use fission_core::error::Result;
use fission_core::parse::objects::{
    CommonOffsets, RawObject, parse_animations, parse_quick_backdrop,
};
use fission_core::reader::ByteReader;

use super::Notes;
use super::banks::Icons;
use crate::codec::{Binary, Blob, OptionEntry, Options, Text};
use crate::object::{
    Animation, Backdrop, Common, Counter, Direction, ExtensionModule, ExtensionObject, Movement,
    Object, ObjectBody, Paragraph, Paragraphs, PlayerCounter, QuickBackdrop, SubApplication,
    Transition, Variable, VariableValue,
};

/// The ink effect parameter of objects without a blend color.
const NO_BLEND: u32 = 0xFFFF_FFFF;
const NO_FONT: i32 = -1;

/// Color of the first and second gradient stop, where an object does not use them.
const UNUSED_COLORS: [u32; 2] = [0x0080_8080, 0x00FF_FFFF];

pub(super) struct ObjectConverter<'a> {
    pub(super) project: &'a Project,
    pub(super) icons: &'a mut Icons,
    pub(super) notes: &'a mut Notes,
}

impl ObjectConverter<'_> {
    /// Converts an object, or returns `None` if its layout in projects is not known.
    pub(super) fn convert(&mut self, raw: &RawObject) -> Result<Option<Object>> {
        /// Set when the background shows through transparent pixels.
        const TRANSPARENT: u32 = 0x1000_0000;
        const ANTI_ALIASING: u32 = 0x2000_0000;
        const INK_EFFECT: u32 = 0x0FFF;
        /// Tells the runtime not to unload the object's images, or similar. Not in projects.
        const GAME_ONLY: u16 = 0x40;
        const EDITOR_ONLY: u16 = 0x20;
        let Some((body, flags)) = self.body(raw)? else {
            self.notes.add(&format!(
                "objects of type {} have an unknown layout in projects and were left out",
                raw.object_type
            ));
            return Ok(None);
        };
        let visual = self.project.object_by_handle(raw.handle);
        let image = visual.and_then(|o| o.visual.as_ref()?.first_image());
        Ok(Some(Object {
            object_type: raw.object_type as u32,
            handle: u32::from(raw.handle),
            name: raw.display_name().as_str().into(),
            transparent: u32::from(raw.ink_effect & TRANSPARENT != 0),
            ink_effect: raw.ink_effect & INK_EFFECT,
            // The editor keeps these settings in the options instead.
            ink_effect_param: 0,
            anti_aliasing: u32::from(raw.ink_effect & ANTI_ALIASING != 0),
            flags: u32::from(raw.flags & !GAME_ONLY | EDITOR_ONLY),
            icon: self.icons.for_image(self.project, image.map(u32::from))?,
            options: self.options(raw, flags),
            body,
        }))
    }

    fn body(&mut self, raw: &RawObject) -> Result<Option<(ObjectBody, u32)>> {
        let data = raw.common.as_slice();
        Ok(Some(match raw.object_type {
            0 => (ObjectBody::QuickBackdrop(quick_backdrop(data)?), 0),
            1 => (ObjectBody::Backdrop(backdrop(data)?), 0),
            object_type => {
                let offsets = CommonOffsets::read(data)?;
                let (common, flags) = common(raw, &offsets)?;
                let common = Box::new(common);
                let block = |offset: usize| data.get(offset..).filter(|_| offset > 0);
                let display = block(offsets.display);
                let body = match object_type {
                    2 => ObjectBody::Active(common, animations(block(offsets.animations))?),
                    3 => ObjectBody::Text(common, paragraphs(display)?),
                    5 | 6 => ObjectBody::PlayerCounter(common, player_counter(display)?),
                    7 => {
                        let (counter, digits) = counter(block(offsets.counter), display)?;
                        if digits != 0 {
                            self.notes.add(
                                "counters with a fixed number of digits or decimals show all of \
                                 them, because the way projects store this is not known",
                            );
                        }
                        ObjectBody::Counter(common, counter)
                    }
                    9 => {
                        let (body, has_file) = sub_application(display)?;
                        if has_file {
                            self.notes
                                .add("sub-applications that open another file have lost its name");
                        }
                        ObjectBody::SubApplication(common, body)
                    }
                    32.. => {
                        let extension = ExtensionObject {
                            animations: animations(block(offsets.animations))?,
                            module: self.module(object_type),
                            data: extension_data(block(offsets.extension).unwrap_or_default())?,
                        };
                        ObjectBody::Extension(common, extension)
                    }
                    _ => return Ok(None),
                };
                (body, flags)
            }
        }))
    }

    fn module(&mut self, object_type: i16) -> ExtensionModule {
        let mut extensions = self.project.extensions().iter();
        let Some(extension) = extensions.find(|e| e.object_type == object_type) else {
            self.notes
                .add("some objects belong to an extension that the game does not list");
            return ExtensionModule::default();
        };
        ExtensionModule {
            name: extension_display_name(self.project, extension).into(),
            file: extension.module_name().as_str().into(),
            magic: extension.magic_number as u32,
            sub_type: extension.sub_type.as_str().into(),
        }
    }

    fn options(&mut self, raw: &RawObject, flags: u32) -> Options {
        let mut options = Vec::new();
        let mut add = |id: u8, data: Vec<u8>| {
            options.push(OptionEntry {
                id,
                data: Blob(data),
            });
        };
        match raw.object_type {
            5 => add(0x17, vec![0, 9]),
            6 => add(0x17, vec![0, 2]),
            7 => add(0x16, vec![0, 0, 0x10, 2]),
            _ => {}
        }
        if raw.ink_effect_param != NO_BLEND || raw.shader.is_some() {
            let mut data = Vec::new();
            raw.ink_effect_param.write(&mut data);
            let shader = raw.shader.as_ref();
            write_shader(
                self.project.shaders(),
                shader.map(|s| (s.index, s.parameters.as_slice())),
                self.notes,
                &mut data,
            );
            add(0x2D, data);
        }
        if flags != 0 {
            let flags: Vec<_> = (0..32 - flags.leading_zeros())
                .map(|n| Variable {
                    name: Text::default(),
                    value: VariableValue::Int((flags >> n & 1) as i32),
                })
                .collect();
            let mut data = Vec::new();
            flags.write(&mut data);
            add(0x39, data);
        }
        Options(options)
    }
}

/// Writes the list of shaders of an object, layer, or frame, which has at most one. The shader is
/// given as its index in the game and the values of its parameters.
pub(super) fn write_shader(
    shaders: &[fission_core::ast::ShaderEntry],
    shader: Option<(i32, &[[u8; 4]])>,
    notes: &mut Notes,
    out: &mut Vec<u8>,
) {
    let known = shader.and_then(|(index, values)| {
        let entry = shaders.get(usize::try_from(index).ok()?)?;
        Some((entry.file_name()?, &entry.parameters, values))
    });
    let Some((name, parameters, values)) = known else {
        if shader.is_some() {
            notes.add("some effects refer to missing shader entries and were reset");
        }
        0u32.write(out);
        return;
    };
    1u32.write(out);
    Text::from(name).write(out);
    (values.len() as u32).write(out);
    for (i, value) in values.iter().enumerate() {
        let parameter = parameters.get(i);
        Text::from(parameter.map_or("", |p| p.name.as_str())).write(out);
        parameter.map_or(0, |p| u32::from(p.param_type)).write(out);
        out.extend_from_slice(value);
    }
}

/// Editor display name for an extension: prefer the ACE schema's title when available, falling
/// back to the module filename without `.mfx`.
pub(super) fn extension_display_name<'a>(
    project: &'a Project,
    extension: &'a fission_core::ast::ExtensionInfo,
) -> &'a str {
    project
        .ace_db()
        .extension_schemas()
        .get(&extension.object_type)
        .map(|s| s.extension_name.as_str())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| extension_title(&extension.name))
}

/// The game does not have the names that extensions go by in the editor.
pub(super) fn extension_title(file: &str) -> &str {
    file.len()
        .checked_sub(4)
        .filter(|&n| file.is_char_boundary(n) && file[n..].eq_ignore_ascii_case(".mfx"))
        .map_or(file, |n| &file[..n])
}

fn quick_backdrop(data: &[u8]) -> Result<QuickBackdrop> {
    let ObjectVisual::QuickBackdrop {
        width,
        height,
        border_size,
        border_color,
        shape,
        fill,
    } = parse_quick_backdrop(data)?
    else {
        return Ok(QuickBackdrop::default());
    };
    let mut r = ByteReader::new(data);
    r.skip(4)?;
    let [mut color1, mut color2] = UNUSED_COLORS;
    let mut image = u32::MAX;
    let mut flags = 0;
    let fill = match fill {
        BackdropFill::None => 0,
        BackdropFill::Solid { color } => {
            color1 = color;
            1
        }
        BackdropFill::Gradient { from, to, vertical } => {
            (color1, color2, flags) = (from, to, u32::from(vertical));
            2
        }
        BackdropFill::Image { image: handle } => {
            image = u32::from(handle);
            3
        }
    };
    Ok(QuickBackdrop {
        obstacle: r.read_u16()?.into(),
        collision: r.read_u16()?.into(),
        width,
        height,
        shape: match shape {
            BackdropShape::Line => 1,
            BackdropShape::Rectangle => 2,
            BackdropShape::Ellipse => 3,
        },
        border_size: border_size.into(),
        border_color,
        fill,
        color1,
        color2,
        flags,
        image,
    })
}

fn backdrop(data: &[u8]) -> Result<Backdrop> {
    let mut r = ByteReader::new(data);
    r.skip(4)?;
    let obstacle = r.read_u16()?.into();
    let collision = r.read_u16()?.into();
    r.skip(8)?; // width, height
    Ok(Backdrop {
        obstacle,
        collision,
        image: r.read_u16()?.into(),
    })
}

fn common(raw: &RawObject, offsets: &CommonOffsets) -> Result<(Common, u32)> {
    /// Set on every object in games and on none in projects.
    const GAME_ONLY: u32 = 0x0004_0000;
    const GAME_ONLY_NEW: u16 = 0x04;
    let data = raw.common.as_slice();
    let mut r = ByteReader::new(data);
    r.seek(0x10)?;
    let flags = r.read_u32()? & !GAME_ONLY;
    let mut qualifiers = [-1; 9];
    for qualifier in &mut qualifiers[..8] {
        *qualifier = r.read_i16()?;
    }
    r.seek(0x2A)?;
    let new_flags = r.read_u16()?;
    r.seek(0x32)?;
    let background_color = r.read_u32()?;
    let fade_in = r.read_u32()? as usize;
    let fade_out = r.read_u32()? as usize;
    let fade = |offset: usize| {
        let data = data.get(offset..).filter(|_| offset > 0);
        data.map(transition).transpose()
    };
    let (values, initial_flags) = values(data, offsets.values)?;
    Ok((
        Common {
            flags,
            new_flags: u32::from(if raw.object_type == 2 {
                new_flags
            } else {
                new_flags & !GAME_ONLY_NEW
            }),
            background_color,
            qualifiers,
            values,
            strings: strings(data, offsets.strings)?,
            movements: movements(data, offsets.movements)?,
            behaviors: Vec::new(),
            fade_in: fade(fade_in)?,
            fade_out: fade(fade_out)?,
        },
        initial_flags,
    ))
}

/// Alterable Values and the bits of the Alterable Flags.
fn values(data: &[u8], offset: usize) -> Result<(Vec<Variable>, u32)> {
    let mut r = ByteReader::new(data);
    if offset == 0 {
        return Ok((Vec::new(), 0));
    }
    r.seek(offset)?;
    let count = r.read_u16()?;
    let values = (0..count)
        .map(|_| {
            Ok(Variable {
                name: Text::default(),
                value: VariableValue::Int(r.read_i32()?),
            })
        })
        .collect::<Result<_>>()?;
    Ok((values, r.read_u32()?))
}

fn strings(data: &[u8], offset: usize) -> Result<Vec<Variable>> {
    let mut r = ByteReader::new(data);
    if offset == 0 {
        return Ok(Vec::new());
    }
    r.seek(offset)?;
    let count = r.read_u16()?;
    (0..count)
        .map(|_| {
            Ok(Variable {
                name: Text::default(),
                value: VariableValue::Text(read_wide(&mut r)?),
            })
        })
        .collect()
}

/// Reads a terminated string without changing its code units.
fn read_wide(r: &mut ByteReader<'_>) -> Result<Text> {
    let mut units = Vec::new();
    loop {
        match r.read_u16()? {
            0 => return Ok(Text::Wide(units)),
            unit => units.push(unit),
        }
    }
}

/// Movements: a count, then the offsets of the module name, the module's id, the offset of the
/// data, and its size.
fn movements(data: &[u8], offset: usize) -> Result<Vec<Movement>> {
    /// Set up by the runtime in front of the data of movement extensions.
    const MODULE_HEADER: usize = 12;
    if offset == 0 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(data);
    r.seek(offset)?;
    let block = r.remaining_slice();
    let mut r = ByteReader::new(block);
    let count = r.read_u32()?;
    (0..count)
        .map(|index| {
            let name = r.read_u32()? as usize;
            let id = r.read_u32()?;
            let start = r.read_u32()? as usize;
            let size = r.read_u32()? as usize;
            let mut data = ByteReader::new(block);
            data.seek(start)?;
            let mut data = data.read_bytes(size)?;
            let mut extension = Text::default();
            if name != 0 {
                let mut r = ByteReader::new(block);
                r.seek(name)?;
                extension = read_wide(&mut r)?;
                data = data.get(MODULE_HEADER..).unwrap_or_default();
            }
            Ok(Movement {
                name: format!("Movement #{index}").as_str().into(),
                extension,
                id,
                data: Blob(data.to_vec()),
            })
        })
        .collect()
}

/// Transition: module and transition ids, duration, flags, color, then the offsets of the module's
/// file name and of the parameters, and the parameters' size.
pub(super) fn transition(data: &[u8]) -> Result<Transition> {
    let mut r = ByteReader::new(data);
    let module_id = r.read_array()?;
    let transition_id = r.read_array()?;
    let duration_ms = r.read_u32()?;
    let flags = r.read_u32()?;
    let color = r.read_u32()?;
    let name = r.read_u32()? as usize;
    let parameters = r.read_u32()? as usize;
    let size = r.read_u32()? as usize;
    r.seek(name)?;
    let module = read_wide(&mut r)?;
    r.seek(parameters)?;
    Ok(Transition {
        module,
        name: match &transition_id {
            b"FADE" => "Fade".into(),
            other => other.escape_ascii().to_string().as_str().into(),
        },
        module_id,
        transition_id,
        duration_ms,
        flags,
        color,
        parameters: Blob(r.read_bytes(size)?.to_vec()),
    })
}

/// Projects list every animation up to the last one that is used.
fn animations(block: Option<&[u8]>) -> Result<Option<Vec<Animation>>> {
    /// Animations with a fixed meaning, which don't need a name.
    const BUILT_IN: usize = 12;
    let Some(block) = block else {
        return Ok(None);
    };
    let mut animations = Vec::new();
    for animation in parse_animations(block)? {
        let index = usize::from(animation.index);
        for unnamed in animations.len()..=index {
            animations.push(Animation {
                name: if unnamed < BUILT_IN {
                    Text::default()
                } else {
                    format!("Animation {unnamed}").as_str().into()
                },
                directions: Vec::new(),
            });
        }
        animations[index].directions = animation
            .directions
            .into_iter()
            .map(|d| Direction {
                index: d.direction.into(),
                min_speed: d.min_speed.into(),
                max_speed: d.max_speed.into(),
                repeat: d.repeat.into(),
                back_to: d.back_to.into(),
                frames: d.frames.into_iter().map(u32::from).collect(),
            })
            .collect();
    }
    Ok(Some(animations))
}

fn paragraphs(block: Option<&[u8]>) -> Result<Paragraphs> {
    let Some(block) = block else {
        return Ok(Paragraphs::default());
    };
    let mut r = ByteReader::new(block);
    r.skip(4)?; // size
    let mut text = Paragraphs {
        width: r.read_u32()?,
        height: r.read_u32()?,
        ..Paragraphs::default()
    };
    let count = r.read_u32()?;
    for index in 0..count {
        let offset = r.read_u32()? as usize;
        let mut paragraph = ByteReader::new(block);
        paragraph.seek(offset)?;
        let font = paragraph.read_u16()?;
        let flags = paragraph.read_u16()?;
        let color = paragraph.read_u32()?;
        if index == 0 {
            text.font = font.into();
            text.flags = flags.into();
            text.color = color;
        }
        text.paragraphs.push(Paragraph {
            text: read_wide(&mut paragraph)?,
            reserved: 0,
        });
    }
    Ok(text)
}

/// How a counter looks.
struct Display {
    width: u32,
    height: u32,
    player: u16,
    kind: u16,
    flags: u16,
    font: u16,
    images: Vec<u32>,
    /// The fill of a bar, or the color of text: kind, two colors, and the direction.
    fill: Option<(u16, u32, u32, u16)>,
}

impl Display {
    const NUMBERS: u16 = 1;
    const VERTICAL_BAR: u16 = 2;
    const HORIZONTAL_BAR: u16 = 3;
    const ANIMATION: u16 = 4;
    const TEXT: u16 = 5;

    fn read(block: &[u8]) -> Result<Self> {
        let mut r = ByteReader::new(block);
        r.skip(4)?; // size
        let mut display = Self {
            width: r.read_u32()?,
            height: r.read_u32()?,
            player: r.read_u16()?,
            kind: r.read_u16()?,
            flags: r.read_u16()?,
            font: r.read_u16()?,
            images: Vec::new(),
            fill: None,
        };
        match display.kind {
            Self::NUMBERS | Self::ANIMATION => {
                let count = r.read_u16()?;
                display.images = (0..count)
                    .map(|_| r.read_u16().map(u32::from))
                    .collect::<Result<_>>()?;
            }
            Self::VERTICAL_BAR | Self::HORIZONTAL_BAR | Self::TEXT => {
                r.skip(8)?; // border size, border color, shape
                display.fill = Some((r.read_u16()?, r.read_u32()?, r.read_u32()?, r.read_u16()?));
            }
            _ => {}
        }
        Ok(display)
    }

    /// Only text has a font. The field is 0 elsewhere.
    fn font(&self) -> i32 {
        if self.kind == Self::TEXT {
            self.font.into()
        } else {
            NO_FONT
        }
    }
}

fn player_counter(block: Option<&[u8]>) -> Result<PlayerCounter> {
    let Some(block) = block else {
        return Ok(PlayerCounter {
            player: 1,
            font: NO_FONT,
            ..PlayerCounter::default()
        });
    };
    let display = Display::read(block)?;
    Ok(PlayerCounter {
        player: display.player.into(),
        font: display.font(),
        images: display.images,
        reserved: [0, 0],
        width: display.width,
        height: display.height,
    })
}

/// Converts a counter. The second value is nonzero if it uses number formatting.
fn counter(value: Option<&[u8]>, display: Option<&[u8]>) -> Result<(Counter, u16)> {
    const UP_OR_LEFT: u16 = 0x0100;
    let mut counter = Counter {
        fill: 1,
        color2: 0xFF,
        bar_direction: 1,
        font: NO_FONT,
        ..Counter::default()
    };
    if let Some(value) = value {
        let mut r = ByteReader::new(value);
        r.skip(2)?; // size
        counter.initial = r.read_i32()?;
        counter.minimum = r.read_i32()?;
        counter.maximum = r.read_i32()?;
    }
    let mut digits = 0;
    if let Some(display) = display {
        let display = Display::read(display)?;
        counter.display = display.kind.into();
        counter.font = display.font();
        counter.width = display.width;
        counter.height = display.height;
        if let Some((fill, color1, color2, vertical)) = display.fill {
            counter.color1 = color1;
            if display.kind != Display::TEXT {
                counter.fill = fill.into();
                counter.vertical_gradient = vertical.into();
                counter.bar_direction = u32::from(display.flags & UP_OR_LEFT != 0);
                if fill == 2 {
                    counter.color2 = color2;
                }
            }
        }
        digits = display.flags & !UP_OR_LEFT;
        counter.images = display.images;
    }
    Ok((counter, digits))
}

/// Converts a sub-application. The second value tells whether it opens another file, whose place in
/// the block is not known.
fn sub_application(block: Option<&[u8]>) -> Result<(SubApplication, bool)> {
    let mut body = SubApplication {
        reserved: -1,
        ..SubApplication::default()
    };
    let Some(block) = block else {
        return Ok((body, false));
    };
    let mut r = ByteReader::new(block);
    r.skip(4)?; // size
    body.width = r.read_u32()?;
    body.height = r.read_u32()?;
    r.skip(2)?; // version
    body.frame = r.read_u16()?.into();
    body.flags = r.read_u32()?;
    Ok((body, r.remaining_slice().iter().any(|&b| b != 0)))
}

/// The settings of an extension object, which start with their size.
fn extension_data(block: &[u8]) -> Result<Blob> {
    /// The runtime uses this part of the header for a pointer. It is zero in projects.
    const PRIVATE: std::ops::Range<usize> = 12..16;
    if block.is_empty() {
        return Ok(Blob::default());
    }
    let size = ByteReader::new(block).read_u32()? as usize;
    let mut data = ByteReader::new(block).read_bytes(size)?.to_vec();
    if let Some(private) = data.get_mut(PRIVATE) {
        private.fill(0);
    }
    Ok(Blob(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replacement_filename_keeps_the_shader_parameters() {
        use fission_core::ast::{ShaderAlias, ShaderEntry, ShaderParam};

        let filename = "000_Shader_0.fx";
        let shader = ShaderEntry {
            index: 0,
            name: String::new(),
            alias: Some(ShaderAlias::Generated(filename.into())),
            source: Some("source".into()),
            bytecode: vec![],
            reflection: None,
            uses_background: false,
            parameters: vec![ShaderParam {
                name: "gain".into(),
                param_type: 1,
            }],
        };
        let mut notes = Notes::default();
        let mut data = Vec::new();
        write_shader(&[shader], Some((0, &[[1, 2, 3, 4]])), &mut notes, &mut data);
        let mut expected = Vec::new();
        1u32.write(&mut expected);
        Text::from(filename).write(&mut expected);
        1u32.write(&mut expected);
        Text::from("gain").write(&mut expected);
        1u32.write(&mut expected);
        expected.extend([1, 2, 3, 4]);
        assert_eq!(data, expected);
        assert_eq!(notes.into_vec(), Vec::<String>::new());
    }

    #[test]
    fn extension_data_loses_the_runtime_pointer() {
        let mut block = vec![24, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0];
        block.extend([0xAA; 4]);
        block.extend([0; 4]);
        block.extend([1, 2, 3, 4]);
        block.extend([9; 10]);

        let data = extension_data(&block).unwrap().0;

        assert_eq!(data.len(), 24);
        assert_eq!(data[12..], [0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4]);
        assert_eq!(extension_data(&[]).unwrap().0, [0; 0]);
        assert!(extension_data(&[50, 0, 0, 0]).is_err());
    }
}
