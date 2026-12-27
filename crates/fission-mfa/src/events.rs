// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Event sheets, with what the event editor remembers about them.

use fission_core::error::Result;
use fission_core::reader::ByteReader;

use crate::codec::{Binary, Blob, Text, expect_tag, invalid, read_all, record};

/// The event sheet of a frame: a version followed by tagged sections.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventSheet {
    pub version: u16,
    pub frame_type: u16,
    pub sections: Vec<Section>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Section {
    /// Events in the encoding of compiled games before build 284.
    Events(Blob),
    /// Texts of the comment lines.
    Comments(Vec<Comment>),
    /// What the object numbers inside the events stand for.
    Objects(Vec<EventObject>),
    /// Columns of the event editor.
    Columns(Columns),
    /// Scroll position and zoom of the editors, whose fields are not understood.
    EditorState { tag: [u8; 4], data: Vec<u8> },
}

record! {
    pub struct Comment {
        pub id: u32,
        pub text: Text,
    }

    /// An object column of the event editor.
    pub struct Column {
        pub object_type: i16,
        pub handle: u16,
        pub flags: u16,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventObject {
    /// Number that conditions, actions, and expressions use.
    pub handle: u32,
    pub object_type: u16,
    pub name: Text,
    pub type_name: Text,
    pub flags: u16,
    pub target: EventTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventTarget {
    /// An object of the frame.
    Object {
        object: u32,
        instance: i32,
    },
    /// An object created from the event editor, identified only by its icon.
    Icon(Blob),
    Qualifier(u16),
    /// In a behavior, the object that has the behavior.
    Owner,
}

impl Default for EventTarget {
    fn default() -> Self {
        Self::Qualifier(0)
    }
}

const TARGET_OBJECT: u16 = 1;
const TARGET_ICON: u16 = 2;
const TARGET_QUALIFIER: u16 = 3;

const ICON: &[u8; 4] = b"OIC2";
const NO_ICON: &[u8; 4] = b"OIC0";

impl Binary for EventObject {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let handle = Binary::read(r)?;
        let offset = r.position();
        let kind = r.read_u16()?;
        Ok(Self {
            handle,
            object_type: Binary::read(r)?,
            name: Binary::read(r)?,
            type_name: Binary::read(r)?,
            flags: Binary::read(r)?,
            target: match kind {
                TARGET_OBJECT => EventTarget::Object {
                    object: Binary::read(r)?,
                    instance: Binary::read(r)?,
                },
                TARGET_ICON => {
                    let offset = r.position();
                    let tag = r.read_array::<4>()?;
                    match &tag {
                        ICON => EventTarget::Icon(Binary::read(r)?),
                        NO_ICON => EventTarget::Owner,
                        _ => return invalid(offset, "unknown icon of an event object"),
                    }
                }
                TARGET_QUALIFIER => EventTarget::Qualifier(Binary::read(r)?),
                other => return invalid(offset, format!("unknown event object kind {other}")),
            },
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        self.handle.write(out);
        match self.target {
            EventTarget::Object { .. } => TARGET_OBJECT,
            EventTarget::Icon(_) | EventTarget::Owner => TARGET_ICON,
            EventTarget::Qualifier(_) => TARGET_QUALIFIER,
        }
        .write(out);
        self.object_type.write(out);
        self.name.write(out);
        self.type_name.write(out);
        self.flags.write(out);
        match &self.target {
            EventTarget::Object { object, instance } => {
                object.write(out);
                instance.write(out);
            }
            EventTarget::Icon(icon) => {
                out.extend_from_slice(ICON);
                icon.write(out);
            }
            EventTarget::Owner => out.extend_from_slice(NO_ICON),
            EventTarget::Qualifier(number) => number.write(out),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Columns {
    pub first: u16,
    pub columns: Vec<Column>,
    pub folders: Vec<Text>,
}

impl Binary for Columns {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let first = r.read_u16()?;
        let mut columns = vec![Column::default(); usize::from(r.read_u16()?)];
        // Stored field by field rather than column by column.
        for column in &mut columns {
            column.object_type = Binary::read(r)?;
        }
        for column in &mut columns {
            column.handle = Binary::read(r)?;
        }
        for column in &mut columns {
            column.flags = Binary::read(r)?;
        }
        let folder_count = r.read_u16()?;
        Ok(Self {
            first,
            columns,
            folders: (0..folder_count)
                .map(|_| Text::read(r))
                .collect::<Result<_>>()?,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        self.first.write(out);
        (self.columns.len() as u16).write(out);
        for column in &self.columns {
            column.object_type.write(out);
        }
        for column in &self.columns {
            column.handle.write(out);
        }
        for column in &self.columns {
            column.flags.write(out);
        }
        (self.folders.len() as u16).write(out);
        for folder in &self.folders {
            folder.write(out);
        }
    }
}

/// Name of a group of events in [`EventBlock`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub index: u32,
    pub number: u16,
    /// Ends at the first zero. The rest of the buffer is whatever was in memory.
    pub name: [u16; 80],
}

impl Binary for Group {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        Ok(Self {
            index: Binary::read(r)?,
            number: Binary::read(r)?,
            name: Binary::read(r)?,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        self.index.write(out);
        self.number.write(out);
        self.name.write(out);
    }
}

/// An event sheet outside of a frame: the global events, or a behavior of an object.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventBlock {
    pub version: u16,
    pub frame_type: u16,
    pub options: u32,
    pub sections: Vec<BlockSection>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BlockSection {
    /// Events in the encoding of compiled games before build 284.
    Events(Blob),
    /// Texts of the comment lines.
    Comments(Vec<Comment>),
    /// What the object numbers inside the events stand for.
    Objects(Vec<EventObject>),
    Groups(Vec<Group>),
    /// State of the event editor, whose fields are not understood.
    Layout(Blob),
}

impl EventBlock {
    /// Reads a stored block, or `None` when there is none.
    pub fn from_blob(blob: &Blob) -> Result<Option<Self>> {
        if blob.0.is_empty() {
            return Ok(None);
        }
        read_all(&blob.0).map(Some)
    }
}

impl Binary for EventBlock {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        expect_tag(r, *b"KLBE")?;
        expect_tag(r, *b"DAEH")?;
        let mut sheet = Self {
            version: Binary::read(r)?,
            frame_type: Binary::read(r)?,
            options: Binary::read(r)?,
            sections: Vec::new(),
        };
        loop {
            let offset = r.position();
            let tag = r.read_array::<4>()?;
            sheet.sections.push(match &tag {
                END => return Ok(sheet),
                b"STVE" => BlockSection::Events(Binary::read(r)?),
                b"SMER" => BlockSection::Comments(Binary::read(r)?),
                b"SJBO" => BlockSection::Objects(Binary::read(r)?),
                b"SPRG" => BlockSection::Groups(Binary::read(r)?),
                b"TYAL" => BlockSection::Layout(Binary::read(r)?),
                _ => return unknown_section(offset, tag),
            });
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"KLBEDAEH");
        self.version.write(out);
        self.frame_type.write(out);
        self.options.write(out);
        for section in &self.sections {
            match section {
                BlockSection::Events(events) => write_section(out, *b"STVE", events),
                BlockSection::Comments(comments) => write_section(out, *b"SMER", comments),
                BlockSection::Objects(objects) => write_section(out, *b"SJBO", objects),
                BlockSection::Groups(groups) => write_section(out, *b"SPRG", groups),
                BlockSection::Layout(layout) => write_section(out, *b"TYAL", layout),
            }
        }
        out.extend_from_slice(END);
    }
}

fn write_section(out: &mut Vec<u8>, tag: [u8; 4], content: &impl Binary) {
    out.extend_from_slice(&tag);
    content.write(out);
}

fn unknown_section<T>(offset: usize, tag: [u8; 4]) -> Result<T> {
    let tag = tag.escape_ascii();
    invalid(offset, format!("unknown event section \"{tag}\""))
}

const END: &[u8; 4] = b"!DNE";

/// Length of the editor state sections, whose stored size does not cover all of them.
const fn editor_state_len(tag: [u8; 4]) -> Option<usize> {
    match &tag {
        b"EvTs" => Some(22),
        b"EvLs" => Some(18),
        b"E2Ts" => Some(12),
        b"EvCs" => Some(20),
        _ => None,
    }
}

impl Binary for EventSheet {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let version = Binary::read(r)?;
        let frame_type = Binary::read(r)?;
        let mut sections = Vec::new();
        loop {
            let offset = r.position();
            let tag = r.read_array::<4>()?;
            sections.push(match &tag {
                END => {
                    return Ok(Self {
                        version,
                        frame_type,
                        sections,
                    });
                }
                b"Evts" => Section::Events(Binary::read(r)?),
                b"Rems" => Section::Comments(Binary::read(r)?),
                b"EvOb" => Section::Objects(Binary::read(r)?),
                b"EvEd" => Section::Columns(Binary::read(r)?),
                _ => {
                    let Some(len) = editor_state_len(tag) else {
                        return unknown_section(offset, tag);
                    };
                    let data = r.read_bytes(len)?.to_vec();
                    Section::EditorState { tag, data }
                }
            });
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        self.version.write(out);
        self.frame_type.write(out);
        for section in &self.sections {
            match section {
                Section::Events(events) => write_section(out, *b"Evts", events),
                Section::Comments(comments) => write_section(out, *b"Rems", comments),
                Section::Objects(objects) => write_section(out, *b"EvOb", objects),
                Section::Columns(columns) => write_section(out, *b"EvEd", columns),
                Section::EditorState { tag, data } => {
                    out.extend_from_slice(tag);
                    out.extend_from_slice(data);
                }
            }
        }
        out.extend_from_slice(END);
    }
}

impl EventSheet {
    /// The encoded events, or nothing when the sheet is empty.
    #[must_use]
    pub fn events(&self) -> &[u8] {
        self.sections
            .iter()
            .find_map(|s| match s {
                Section::Events(events) => Some(events.0.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }

    #[must_use]
    pub fn objects(&self) -> &[EventObject] {
        self.sections
            .iter()
            .find_map(|s| match s {
                Section::Objects(objects) => Some(objects.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }

    #[must_use]
    pub fn comments(&self) -> &[Comment] {
        self.sections
            .iter()
            .find_map(|s| match s {
                Section::Comments(comments) => Some(comments.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }
}

impl EventBlock {
    /// The encoded events, or nothing when the sheet is empty.
    #[must_use]
    pub fn events(&self) -> &[u8] {
        self.sections
            .iter()
            .find_map(|s| match s {
                BlockSection::Events(events) => Some(events.0.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }

    #[must_use]
    pub fn comments(&self) -> &[Comment] {
        self.sections
            .iter()
            .find_map(|s| match s {
                BlockSection::Comments(comments) => Some(comments.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }

    #[must_use]
    pub fn objects(&self) -> &[EventObject] {
        self.sections
            .iter()
            .find_map(|s| match s {
                BlockSection::Objects(objects) => Some(objects.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }
}
