// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Objects as they appear in the editor's object list.

use fission_core::error::Result;
use fission_core::reader::ByteReader;

use crate::codec::{Binary, Blob, Options, Text, invalid, record};

/// An object. Every frame stores its own copy of the objects it uses.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub object_type: u32,
    pub handle: u32,
    pub name: Text,
    pub transparent: u32,
    pub ink_effect: u32,
    pub ink_effect_param: u32,
    pub anti_aliasing: u32,
    pub flags: u32,
    /// Handle in the project's icon bank.
    pub icon: u32,
    /// Shader, platform, and other newer settings.
    pub options: Options,
    pub body: ObjectBody,
}

/// 1 for every object in known projects; other values would change what follows.
const ICON_FROM_BANK: u32 = 1;

impl Binary for Object {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let object_type = Binary::read(r)?;
        let handle = Binary::read(r)?;
        let name = Binary::read(r)?;
        let [
            transparent,
            ink_effect,
            ink_effect_param,
            anti_aliasing,
            flags,
        ] = Binary::read(r)?;
        let offset = r.position();
        let icon_kind = r.read_u32()?;
        if icon_kind != ICON_FROM_BANK {
            return invalid(offset, format!("unknown icon kind {icon_kind}"));
        }
        Ok(Self {
            object_type,
            handle,
            name,
            transparent,
            ink_effect,
            ink_effect_param,
            anti_aliasing,
            flags,
            icon: Binary::read(r)?,
            options: Binary::read(r)?,
            body: ObjectBody::read(r, object_type)?,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        self.object_type.write(out);
        self.handle.write(out);
        self.name.write(out);
        [
            self.transparent,
            self.ink_effect,
            self.ink_effect_param,
            self.anti_aliasing,
            self.flags,
            ICON_FROM_BANK,
            self.icon,
        ]
        .write(out);
        self.options.write(out);
        self.body.write(out);
    }
}

/// The part of an object that depends on its type.
#[derive(Debug, Clone, PartialEq)]
pub enum ObjectBody {
    QuickBackdrop(QuickBackdrop),
    Backdrop(Backdrop),
    Active(Box<Common>, Option<Vec<Animation>>),
    Text(Box<Common>, Paragraphs),
    /// The Score and Lives objects.
    PlayerCounter(Box<Common>, PlayerCounter),
    Counter(Box<Common>, Counter),
    SubApplication(Box<Common>, SubApplication),
    Extension(Box<Common>, ExtensionObject),
}

impl ObjectBody {
    fn read(r: &mut ByteReader<'_>, object_type: u32) -> Result<Self> {
        let offset = r.position();
        Ok(match object_type {
            0 => Self::QuickBackdrop(Binary::read(r)?),
            1 => Self::Backdrop(Binary::read(r)?),
            2 => Self::Active(Box::new(Binary::read(r)?), Binary::read(r)?),
            3 => Self::Text(Box::new(Binary::read(r)?), Binary::read(r)?),
            5 | 6 => Self::PlayerCounter(Box::new(Binary::read(r)?), Binary::read(r)?),
            7 => Self::Counter(Box::new(Binary::read(r)?), Binary::read(r)?),
            9 => Self::SubApplication(Box::new(Binary::read(r)?), Binary::read(r)?),
            32.. => Self::Extension(Box::new(Binary::read(r)?), Binary::read(r)?),
            _ => {
                return invalid(
                    offset,
                    format!("the layout of object type {object_type} is not known"),
                );
            }
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        if let Some(common) = self.common() {
            common.write(out);
        }
        match self {
            Self::QuickBackdrop(body) => body.write(out),
            Self::Backdrop(body) => body.write(out),
            Self::Active(_, body) => body.write(out),
            Self::Text(_, body) => body.write(out),
            Self::PlayerCounter(_, body) => body.write(out),
            Self::Counter(_, body) => body.write(out),
            Self::SubApplication(_, body) => body.write(out),
            Self::Extension(_, body) => body.write(out),
        }
    }

    /// What every object except backdrops has.
    #[must_use]
    pub fn common(&self) -> Option<&Common> {
        match self {
            Self::QuickBackdrop(_) | Self::Backdrop(_) => None,
            Self::Active(common, _)
            | Self::Text(common, _)
            | Self::PlayerCounter(common, _)
            | Self::Counter(common, _)
            | Self::SubApplication(common, _)
            | Self::Extension(common, _) => Some(common),
        }
    }
}

record! {
    pub struct QuickBackdrop {
        pub obstacle: u32,
        pub collision: u32,
        pub width: u32,
        pub height: u32,
        pub shape: u32,
        pub border_size: u32,
        pub border_color: u32,
        pub fill: u32,
        pub color1: u32,
        pub color2: u32,
        pub flags: u32,
        pub image: u32,
    }

    pub struct Backdrop {
        pub obstacle: u32,
        pub collision: u32,
        pub image: u32,
    }

    pub struct Common {
        pub flags: u32,
        pub new_flags: u32,
        pub background_color: u32,
        /// Qualifier numbers, ending at the first -1.
        pub qualifiers: [i16; 9],
        pub values: Vec<Variable>,
        pub strings: Vec<Variable>,
        pub movements: Vec<Movement>,
        pub behaviors: Vec<Behavior>,
        pub fade_in: Option<Transition>,
        pub fade_out: Option<Transition>,
    }

    /// An Alterable Value, Alterable String, Global Value, or Global String.
    pub struct Variable {
        pub name: Text,
        pub value: VariableValue,
    }

    pub struct Movement {
        pub name: Text,
        /// Movement extension file, or empty for a built-in movement.
        pub extension: Text,
        pub id: u32,
        pub data: Blob,
    }

    pub struct Behavior {
        pub name: Text,
        /// An [`EventBlock`](crate::events::EventBlock), or nothing.
        pub events: Blob,
    }

    pub struct Transition {
        pub module: Text,
        pub name: Text,
        pub module_id: [u8; 4],
        pub transition_id: [u8; 4],
        pub duration_ms: u32,
        pub flags: u32,
        pub color: u32,
        pub parameters: Blob,
    }

    pub struct Animation {
        pub name: Text,
        pub directions: Vec<Direction>,
    }

    pub struct Direction {
        /// From 0 (right), counting counterclockwise in 32 steps.
        pub index: u32,
        pub min_speed: u32,
        pub max_speed: u32,
        /// Number of times the animation plays, or 0 to loop forever.
        pub repeat: u32,
        pub back_to: u32,
        /// Image handles.
        pub frames: Vec<u32>,
    }

    pub struct Paragraphs {
        pub width: u32,
        pub height: u32,
        pub font: u32,
        pub color: u32,
        pub flags: u32,
        pub reserved: u32,
        pub paragraphs: Vec<Paragraph>,
    }

    pub struct Paragraph {
        pub text: Text,
        pub reserved: u32,
    }

    pub struct PlayerCounter {
        pub player: u32,
        /// Handles of the digits, or the picture of one life.
        pub images: Vec<u32>,
        /// Two fields that are 0 in every known project.
        pub reserved: [u32; 2],
        /// Font handle, or -1.
        pub font: i32,
        pub width: u32,
        pub height: u32,
    }

    pub struct Counter {
        pub initial: i32,
        pub minimum: i32,
        pub maximum: i32,
        /// 0 hidden, 1 numbers, 2 vertical bar, 3 horizontal bar, 4 animation, 5 text.
        pub display: u32,
        pub fill: u32,
        pub color1: u32,
        pub color2: u32,
        pub vertical_gradient: u32,
        pub bar_direction: u32,
        pub width: u32,
        pub height: u32,
        pub images: Vec<u32>,
        /// Font handle, or -1.
        pub font: i32,
    }

    pub struct SubApplication {
        pub file: Text,
        pub width: u32,
        pub height: u32,
        pub flags: u32,
        pub frame: u32,
        pub reserved: i32,
    }

    pub struct ExtensionObject {
        pub animations: Option<Vec<Animation>>,
        pub module: ExtensionModule,
        /// The extension's own settings, starting with their size.
        pub data: Blob,
    }
}

/// Names the extension an object belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtensionModule {
    pub name: Text,
    pub file: Text,
    pub magic: u32,
    pub sub_type: Text,
}

impl Binary for ExtensionModule {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let offset = r.position();
        let kind = r.read_i32()?;
        if kind != -1 {
            return invalid(offset, format!("unknown extension reference {kind}"));
        }
        Ok(Self {
            name: Binary::read(r)?,
            file: Binary::read(r)?,
            magic: Binary::read(r)?,
            sub_type: Binary::read(r)?,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        (-1i32).write(out);
        self.name.write(out);
        self.file.write(out);
        self.magic.write(out);
        self.sub_type.write(out);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VariableValue {
    Int(i32),
    Text(Text),
}

impl Default for VariableValue {
    fn default() -> Self {
        Self::Int(0)
    }
}

impl Binary for VariableValue {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let offset = r.position();
        match r.read_u32()? {
            0 => Binary::read(r).map(Self::Int),
            2 => Binary::read(r).map(Self::Text),
            other => invalid(offset, format!("unknown value type {other}")),
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Self::Int(value) => {
                0u32.write(out);
                value.write(out);
            }
            Self::Text(text) => {
                2u32.write(out);
                text.write(out);
            }
        }
    }
}
