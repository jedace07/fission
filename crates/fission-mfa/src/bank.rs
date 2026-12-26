//! Fonts, sounds, music, and images.

use fission_core::assets::{DecodedImage, decode_project_image};
use fission_core::error::Result;
use fission_core::reader::ByteReader;

use crate::codec::{Binary, Blob, invalid, record};

record! {
    /// A font, described by a Windows `LOGFONTW`.
    pub struct Font {
        pub handle: u32,
        pub checksum: u32,
        pub references: u32,
        /// 0 in every known project.
        pub reserved: u32,
        pub height: i32,
        pub width: i32,
        pub escapement: i32,
        pub orientation: i32,
        pub weight: i32,
        pub italic: u8,
        pub underline: u8,
        pub strike_out: u8,
        pub char_set: u8,
        pub precision_quality_pitch: [u8; 4],
        pub face_name: [u16; 32],
    }

    /// The colors an image bank was stored with.
    pub struct Palette {
        pub graphic_mode: u32,
        pub version: u16,
        pub colors: PaletteColors,
    }
}

impl Font {
    #[must_use]
    pub fn name(&self) -> String {
        let name = self.face_name.split(|&unit| unit == 0).next();
        String::from_utf16_lossy(name.unwrap_or_default())
    }
}

/// Palette entries behind a 16-bit count.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaletteColors(pub Vec<u32>);

impl Binary for PaletteColors {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let count = r.read_u16()?;
        (0..count)
            .map(|_| u32::read(r))
            .collect::<Result<_>>()
            .map(Self)
    }

    fn write(&self, out: &mut Vec<u8>) {
        (self.0.len() as u16).write(out);
        for color in &self.0 {
            color.write(out);
        }
    }
}

/// A sound sample or a piece of music.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sound {
    pub handle: u32,
    pub checksum: u32,
    pub references: u32,
    pub flags: u32,
    pub reserved: u32,
    /// Name with the padding it was stored with.
    pub stored_name: Vec<u16>,
    /// The original audio file.
    pub data: Blob,
}

impl Sound {
    #[must_use]
    pub fn name(&self) -> String {
        let name = self.stored_name.split(|&unit| unit == 0).next();
        String::from_utf16_lossy(name.unwrap_or_default())
    }
}

impl Binary for Sound {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let [handle, checksum, references] = Binary::read(r)?;
        let size = r.read_u32()? as usize;
        let [flags, reserved] = Binary::read(r)?;
        let name_units = r.read_u32()? as usize;
        let offset = r.position();
        // The size covers the name as well.
        let Some((name, data)) = r.read_bytes(size)?.split_at_checked(name_units * 2) else {
            return invalid(offset, "sound name is longer than the sound");
        };
        let (units, _) = name.as_chunks::<2>();
        Ok(Self {
            handle,
            checksum,
            references,
            flags,
            reserved,
            stored_name: units.iter().map(|&u| u16::from_le_bytes(u)).collect(),
            data: Blob(data.to_vec()),
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        [self.handle, self.checksum, self.references].write(out);
        ((self.stored_name.len() * 2 + self.data.0.len()) as u32).write(out);
        [self.flags, self.reserved].write(out);
        self.stored_name.write(out);
        out.extend_from_slice(&self.data.0);
    }
}

/// An image, stored with the same header as in compiled games.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Image {
    pub handle: u32,
    pub checksum: u32,
    pub references: u32,
    pub header: ImageHeader,
    pub data: Blob,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImageHeader {
    pub width: u16,
    pub height: u16,
    pub graphic_mode: u8,
    pub flags: u8,
    pub reserved: u16,
    pub hotspot: [i16; 2],
    pub action_point: [i16; 2],
    /// `0x00BBGGRR`
    pub transparent_color: u32,
}

impl Image {
    /// Decodes the pixels.
    pub fn decode(&self) -> Result<DecodedImage> {
        let mut record = Vec::with_capacity(self.data.0.len() + 36);
        self.write(&mut record);
        decode_project_image(&record)
    }
}

impl Binary for Image {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let [handle, checksum, references] = Binary::read(r)?;
        // The size comes before the header but covers only the pixels.
        let size = r.read_u32()? as usize;
        Ok(Self {
            handle,
            checksum,
            references,
            header: ImageHeader {
                width: Binary::read(r)?,
                height: Binary::read(r)?,
                graphic_mode: Binary::read(r)?,
                flags: Binary::read(r)?,
                reserved: Binary::read(r)?,
                hotspot: Binary::read(r)?,
                action_point: Binary::read(r)?,
                transparent_color: Binary::read(r)?,
            },
            data: Blob(r.read_bytes(size)?.to_vec()),
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        [self.handle, self.checksum, self.references].write(out);
        (self.data.0.len() as u32).write(out);
        self.header.width.write(out);
        self.header.height.write(out);
        self.header.graphic_mode.write(out);
        self.header.flags.write(out);
        self.header.reserved.write(out);
        self.header.hotspot.write(out);
        self.header.action_point.write(out);
        self.header.transparent_color.write(out);
        out.extend_from_slice(&self.data.0);
    }
}

record! {
    pub struct ImageBank {
        pub palette: Palette,
        pub images: Vec<Image>,
    }
}

impl ImageBank {
    #[must_use]
    pub fn by_handle(&self, handle: u32) -> Option<&Image> {
        self.images.iter().find(|i| i.handle == handle)
    }
}
