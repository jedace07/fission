// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Frames, layers, and the objects placed on them.

use fission_core::error::Result;
use fission_core::reader::ByteReader;

use crate::codec::{Binary, Options, Text, invalid, record};
use crate::events::EventSheet;
use crate::object::{Object, Transition};

record! {
    pub struct Frame {
        pub handle: u32,
        pub name: Text,
        pub width: i32,
        pub height: i32,
        pub background_color: u32,
        pub flags: u32,
        pub max_objects: u32,
        pub password: Text,
        /// Recorded demo. Newer editors keep the scroll position of the event editor here.
        pub demo: Text,
        /// Where the frame editor was scrolled to.
        pub view_position: [i32; 2],
        pub palette: Vec<u32>,
        pub stamp_handle: u32,
        pub active_layer: u32,
        pub layers: Vec<Layer>,
        pub fade_in: Option<Transition>,
        pub fade_out: Option<Transition>,
        pub objects: Vec<Object>,
        pub folders: Vec<Folder>,
        pub instances: Vec<Instance>,
        pub events: EventSheet,
        pub options: Options,
    }

    pub struct Layer {
        pub name: Text,
        pub flags: u32,
        pub x_coefficient: f32,
        pub y_coefficient: f32,
    }

    /// An object placed on the frame.
    pub struct Instance {
        pub x: i32,
        pub y: i32,
        pub layer: u32,
        pub handle: u32,
        pub flags: u32,
        pub parent_type: u32,
        /// Handle of the [`Object`].
        pub object: u32,
        pub parent: i32,
    }
}

impl Frame {
    #[must_use]
    pub fn object(&self, handle: u32) -> Option<&Object> {
        self.objects.iter().find(|o| o.handle == handle)
    }
}

/// An entry of the editor's object list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Folder {
    Named {
        name: Text,
        objects: Vec<u32>,
    },
    /// An object outside every folder.
    Object(u32),
}

const FOLDER: u32 = 0x7000_0004;
const LOOSE_OBJECT: u32 = 0x7000_0005;

impl Binary for Folder {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let offset = r.position();
        Ok(match r.read_u32()? {
            FOLDER => Self::Named {
                name: Binary::read(r)?,
                objects: Binary::read(r)?,
            },
            LOOSE_OBJECT => Self::Object(Binary::read(r)?),
            other => return invalid(offset, format!("unknown folder kind {other:#x}")),
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Self::Named { name, objects } => {
                FOLDER.write(out);
                name.write(out);
                objects.write(out);
            }
            Self::Object(handle) => [LOOSE_OBJECT, *handle].write(out),
        }
    }
}
