// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reader and lossless writer for Clickteam Fusion `.mfa` project files.
//!
//! [`Mfa`] mirrors the file field by field, so [`Mfa::to_bytes`] reproduces an unmodified project
//! exactly. [`view::ProjectView`] presents the same project in the terms of `fission-core`, which
//! lets its event decompiler work on the sheets. [`reconstruct::reconstruct`] turns a compiled game
//! into a project.

pub mod bank;
pub mod codec;
pub mod events;
pub mod frame;
pub mod object;
pub mod reconstruct;
pub mod view;

use std::path::Path;

use fission_core::error::Result;
use fission_core::reader::ByteReader;

use bank::{Font, ImageBank, Sound};
use codec::{Binary, Blob, Options, Text, expect_tag, invalid, read_all, record};
use events::EventBlock;
use frame::Frame;
use object::Variable;

/// A project file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mfa {
    pub header: Header,
    pub fonts: Vec<Font>,
    pub sounds: Vec<Sound>,
    pub music: Vec<Sound>,
    /// Pictures the editor shows for objects and the application.
    pub icons: ImageBank,
    pub images: ImageBank,
    pub settings: Settings,
    pub frames: Vec<FrameEntry>,
    pub options: Options,
}

record! {
    pub struct Header {
        /// 6 or 7 in known projects, with no known difference.
        pub format_version: u32,
        pub product_version: u32,
        pub build: u32,
        /// Windows language identifier.
        pub language: u32,
        pub name: Text,
        pub description: Text,
        /// Where the project was last saved.
        pub path: Text,
        /// Picture of the first frame.
        pub thumbnail: Blob,
    }

    pub struct Settings {
        pub name: Text,
        pub author: Text,
        pub description: Text,
        pub copyright: Text,
        pub company: Text,
        pub version: Text,
        pub width: u32,
        pub height: u32,
        pub border_color: u32,
        pub display_flags: u32,
        pub graphic_flags: u32,
        pub help_file: Text,
        pub unknown_text: Text,
        pub initial_score: i32,
        pub initial_lives: i32,
        pub frame_rate: u32,
        /// Platform the project is built for.
        pub build_type: u32,
        /// Path of the built application.
        pub build_file: Text,
        // These three are empty in known projects.
        pub unknown_text2: Text,
        pub unknown_text3: Text,
        pub unknown_text4: Text,
        /// Settings of the installer builder.
        pub installer: Blob,
        /// Files embedded into the application.
        pub binary_files: Vec<Text>,
        pub players: Vec<PlayerControls>,
        /// A Windows menu with its accelerators.
        pub menu: Blob,
        pub window_menu: u32,
        /// Menu item numbers and the images next to them.
        pub menu_images: Vec<[u32; 2]>,
        pub global_values: Vec<Variable>,
        pub global_strings: Vec<Variable>,
        /// An event sheet that runs in every frame, or nothing.
        pub global_events: Blob,
        pub graphic_mode: u32,
        /// Icon bank handles of the application's icon in each size.
        pub application_icons: Vec<u32>,
        pub qualifiers: Vec<CustomQualifier>,
        pub extensions: Vec<Extension>,
    }

    pub struct PlayerControls {
        pub control_type: u32,
        /// Windows virtual-key codes.
        pub keys: Vec<u32>,
    }

    /// A qualifier with a name chosen in the project.
    pub struct CustomQualifier {
        pub name: Text,
        pub number: u32,
    }

    pub struct Extension {
        /// Objects of this extension have type `32 + handle`.
        pub handle: u32,
        pub file: Text,
        pub name: Text,
        pub magic: u32,
        pub sub_type: Text,
        /// 1 for every extension in known projects.
        pub reserved: u32,
    }
}

/// A frame, or its bytes when it contains something this crate does not know.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameEntry {
    Frame(Box<Frame>),
    Unread { bytes: Vec<u8>, reason: String },
}

impl FrameEntry {
    #[must_use]
    pub fn frame(&self) -> Option<&Frame> {
        match self {
            Self::Frame(frame) => Some(frame),
            Self::Unread { .. } => None,
        }
    }

    fn parse(bytes: &[u8]) -> Self {
        match read_all(bytes) {
            Ok(frame) => Self::Frame(Box::new(frame)),
            Err(e) => Self::Unread {
                bytes: bytes.to_vec(),
                reason: e.to_string(),
            },
        }
    }
}

const SIGNATURE: [u8; 4] = *b"MFU2";
const FONTS: [u8; 4] = *b"ATNF";
const SOUNDS: [u8; 4] = *b"APMS";
const MUSIC: [u8; 4] = *b"ASUM";
const IMAGES: [u8; 4] = *b"AGMI";

fn read_tagged<T: Binary>(r: &mut ByteReader<'_>, tag: [u8; 4]) -> Result<T> {
    expect_tag(r, tag)?;
    T::read(r)
}

fn write_tagged(out: &mut Vec<u8>, tag: [u8; 4], value: &impl Binary) {
    out.extend_from_slice(&tag);
    value.write(out);
}

impl Mfa {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::parse(&std::fs::read(path)?)
    }

    /// Whether `bytes` start like a project file this crate can read.
    #[must_use]
    pub fn is_project(bytes: &[u8]) -> bool {
        bytes.starts_with(&SIGNATURE)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = ByteReader::new(bytes);
        let mut mfa = Self {
            header: read_tagged(&mut r, SIGNATURE)?,
            fonts: read_tagged(&mut r, FONTS)?,
            sounds: read_tagged(&mut r, SOUNDS)?,
            music: read_tagged(&mut r, MUSIC)?,
            icons: read_tagged(&mut r, IMAGES)?,
            images: read_tagged(&mut r, IMAGES)?,
            settings: Binary::read(&mut r)?,
            ..Self::default()
        };

        // One offset per frame, then the offset of what follows the last one.
        let mut starts = Vec::<u32>::read(&mut r)?;
        starts.push(Binary::read(&mut r)?);
        let mut start = r.position();
        if starts[0] as usize != start {
            return invalid(start, "the first frame is somewhere else");
        }
        for &end in &starts[1..] {
            let end = end as usize;
            let Some(frame) = bytes.get(start..end) else {
                return invalid(start, format!("the frame ends at {end:#x}"));
            };
            mfa.frames.push(FrameEntry::parse(frame));
            start = end;
        }
        r.seek(start)?;
        mfa.options = Binary::read(&mut r)?;
        if r.remaining() != 0 {
            return invalid(r.position(), format!("{} bytes left over", r.remaining()));
        }
        Ok(mfa)
    }

    /// Writes the project file.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_tagged(&mut out, SIGNATURE, &self.header);
        write_tagged(&mut out, FONTS, &self.fonts);
        write_tagged(&mut out, SOUNDS, &self.sounds);
        write_tagged(&mut out, MUSIC, &self.music);
        write_tagged(&mut out, IMAGES, &self.icons);
        write_tagged(&mut out, IMAGES, &self.images);
        self.settings.write(&mut out);

        (self.frames.len() as u32).write(&mut out);
        let mut slot = out.len();
        out.resize(slot + (self.frames.len() + 1) * 4, 0);
        for frame in &self.frames {
            slot = fill_offset(&mut out, slot);
            match frame {
                FrameEntry::Frame(frame) => frame.write(&mut out),
                FrameEntry::Unread { bytes, .. } => out.extend_from_slice(bytes),
            }
        }
        fill_offset(&mut out, slot);
        self.options.write(&mut out);
        out
    }

    /// The events that run in every frame.
    pub fn global_events(&self) -> Result<Option<EventBlock>> {
        EventBlock::from_blob(&self.settings.global_events)
    }
}

/// Points `slot` at the end of `out` and returns the next slot.
fn fill_offset(out: &mut [u8], slot: usize) -> usize {
    let offset = out.len() as u32;
    out[slot..slot + 4].copy_from_slice(&offset.to_le_bytes());
    slot + 4
}

#[cfg(test)]
mod tests;
