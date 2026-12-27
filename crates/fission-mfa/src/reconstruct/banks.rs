// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Converts images, sounds, and fonts.

use std::collections::HashMap;
use std::io::Write;

use fission_core::Project;
use fission_core::assets::{DecodedImage, StoredImage, reference_handle};
use fission_core::chunks::chunk_id;
use fission_core::crypto::zlib_decompress;
use fission_core::error::Result;
use fission_core::reader::ByteReader;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use rayon::prelude::*;

use super::Notes;
use crate::bank::{Font, Image, ImageBank, ImageHeader, Palette, PaletteColors, Sound};
use crate::codec::{Blob, read_all};

/// Image flag for pixels stored as their size and a zlib stream.
const ZLIB: u8 = 0x08;
const VERSION: u16 = 0x0300;
/// Graphic mode of the banks, which are 24-bit even in projects with 32-bit graphics.
const TRUE_COLOR: u32 = 4;

/// Magenta, which icons use for invisible pixels.
const ICON_KEY: u32 = 0x00F8_00F8;
const ICON_KEY_565: u16 = 0xF81F;

pub(super) fn images(project: &Project, palette: &[u32], notes: &mut Notes) -> ImageBank {
    let converted: Vec<_> = (0..project.image_entries().len())
        .into_par_iter()
        .map(|index| image(&project.read_image(index)?.into_24_bit()?))
        .collect();
    let mut images = Vec::with_capacity(converted.len());
    for image in converted {
        match image {
            Ok(image) => images.push(image),
            Err(e) => notes.add(&format!("an image could not be read: {e}")),
        }
    }
    ImageBank {
        palette: bank_palette(palette),
        images,
    }
}

fn image(image: &StoredImage) -> Result<Image> {
    let header = image.header;
    Ok(Image {
        handle: image.handle,
        checksum: header.checksum,
        references: header.references,
        header: ImageHeader {
            width: header.width,
            height: header.height,
            graphic_mode: header.graphic_mode,
            flags: header.flags | ZLIB,
            reserved: 0,
            hotspot: header.hotspot,
            action_point: header.action_point,
            transparent_color: header.transparent_color,
        },
        data: compress(&image.pixels)?,
    })
}

fn compress(pixels: &[u8]) -> Result<Blob> {
    let mut data = (pixels.len() as u32).to_le_bytes().to_vec();
    let mut encoder = ZlibEncoder::new(&mut data, Compression::fast());
    encoder.write_all(pixels)?;
    encoder.finish()?;
    Ok(Blob(data))
}

/// Collects the small pictures that the editor shows. The same picture is stored only once.
#[derive(Debug, Default)]
pub(super) struct Icons {
    images: Vec<Image>,
    by_source: HashMap<u32, u32>,
}

impl Icons {
    pub(super) const OBJECT_SIZE: u32 = 32;

    /// The icon of an object that starts with the given image, or of one without an image.
    pub(super) fn for_image(&mut self, project: &Project, image: Option<u32>) -> Result<u32> {
        // No image has this handle, since handles in games have 16 bits.
        let source = image.unwrap_or(u32::MAX);
        if let Some(&icon) = self.by_source.get(&source) {
            return Ok(icon);
        }
        let decoded = image.and_then(|handle| project.decode_image_by_handle(handle).ok());
        let icon = match decoded {
            Some(image) => self.add_scaled(&image, Self::OBJECT_SIZE)?,
            None => self.add_solid(Self::OBJECT_SIZE, Self::OBJECT_SIZE, 0x0080_8080)?,
        };
        self.by_source.insert(source, icon);
        Ok(icon)
    }

    /// Adds a picture scaled to fit into a square.
    pub(super) fn add_scaled(&mut self, image: &DecodedImage, size: u32) -> Result<u32> {
        let longest = image.width.max(image.height).max(1);
        // Small pictures keep their size, unless a multiple of it fits.
        let scale = |length: u32| match size / longest {
            0 => (length * size / longest).max(1),
            factor => length * factor,
        };
        let (width, height) = (scale(image.width), scale(image.height));
        let (left, top) = ((size - width) / 2, (size - height) / 2);
        let mut pixels = vec![ICON_KEY_565; (size * size) as usize];
        if image.width > 0 && image.height > 0 {
            for y in 0..height {
                for x in 0..width {
                    let columns = source_range(x, width, image.width);
                    let rows = source_range(y, height, image.height);
                    if let Some(color) = average(image, columns, rows) {
                        pixels[((top + y) * size + left + x) as usize] = color;
                    }
                }
            }
        }
        self.add(size, size, &pixels)
    }

    /// Adds a picture with a single color, given as `0x00BBGGRR`.
    pub(super) fn add_solid(&mut self, width: u32, height: u32, color: u32) -> Result<u32> {
        let [r, g, b, _] = color.to_le_bytes();
        let color = opaque_565([r, g, b]);
        self.add(width, height, &vec![color; (width * height) as usize])
    }

    fn add(&mut self, width: u32, height: u32, pixels: &[u16]) -> Result<u32> {
        const RGB565: u8 = 7;
        let handle = self.images.len() as u32;
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
        self.images.push(Image {
            handle,
            // How the editor computes checksums is not known.
            checksum: bytes.iter().map(|&b| u32::from(b)).sum(),
            references: 1,
            header: ImageHeader {
                width: width as u16,
                height: height as u16,
                graphic_mode: RGB565,
                flags: ZLIB,
                transparent_color: ICON_KEY,
                ..ImageHeader::default()
            },
            data: compress(&bytes)?,
        });
        Ok(handle)
    }

    pub(super) fn into_bank(self, palette: &[u32]) -> ImageBank {
        ImageBank {
            palette: bank_palette(palette),
            images: self.images,
        }
    }
}

fn bank_palette(frame_palette: &[u32]) -> Palette {
    Palette {
        graphic_mode: TRUE_COLOR,
        version: VERSION,
        // The top byte of a frame's palette entry holds flags.
        colors: PaletteColors(frame_palette.iter().map(|c| c & 0x00FF_FFFF).collect()),
    }
}

/// The source pixels that end up in one pixel of the scaled picture.
fn source_range(position: u32, scaled: u32, original: u32) -> std::ops::Range<u32> {
    let at = |p: u32| (u64::from(p) * u64::from(original) / u64::from(scaled)) as u32;
    let start = at(position);
    start..at(position + 1).max(start + 1)
}

/// The mean color, or `None` where most of the area is transparent.
fn average(
    image: &DecodedImage,
    columns: std::ops::Range<u32>,
    rows: std::ops::Range<u32>,
) -> Option<u16> {
    let area = u64::from(columns.end - columns.start) * u64::from(rows.end - rows.start);
    let (mut sum, mut opacity) = ([0u64; 3], 0u64);
    for y in rows {
        for x in columns.clone() {
            let start = (y as usize * image.width as usize + x as usize) * 4;
            let alpha = u64::from(image.rgba[start + 3]);
            opacity += alpha;
            for (sum, &color) in sum.iter_mut().zip(&image.rgba[start..]) {
                *sum += u64::from(color) * alpha;
            }
        }
    }
    (opacity * 2 >= area * 255).then(|| opaque_565(sum.map(|s| (s / opacity) as u8)))
}

/// Converts a color that must not become the invisible one.
fn opaque_565([r, g, b]: [u8; 3]) -> u16 {
    let color = u16::from(r >> 3) << 11 | u16::from(g >> 2) << 5 | u16::from(b >> 3);
    if color == ICON_KEY_565 {
        color | 1 << 5
    } else {
        color
    }
}

/// Converts the sounds. Projects refer to sounds by name, so names that occur twice get a number.
pub(super) fn sounds(project: &Project, notes: &mut Notes) -> Vec<Sound> {
    /// Marks sounds in games, with an unknown meaning.
    const GAME_ONLY: u32 = 0x4000;
    let mut seen = HashMap::new();
    let mut sounds = Vec::new();
    for (index, entry) in project.sound_entries().iter().enumerate() {
        let data = match project.decode_sound_by_index(index) {
            Ok(sound) => sound.data,
            Err(e) => {
                notes.add(&format!("a sound could not be read: {e}"));
                continue;
            }
        };
        let count: &mut u32 = seen.entry(entry.name.to_lowercase()).or_default();
        *count += 1;
        let mut name = entry.name.clone();
        if *count > 1 {
            name = format!("{name} ({count})");
            notes.add("sounds with the same name got a number at the end");
        }
        let mut stored_name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        stored_name.resize(stored_name.len().next_multiple_of(4), 0);
        sounds.push(Sound {
            handle: entry.handle,
            checksum: entry.checksum,
            references: entry.references,
            flags: entry.flags & !GAME_ONLY,
            reserved: 0,
            stored_name,
            data: Blob(data),
        });
    }
    sounds
}

pub(super) fn fonts(project: &Project) -> Result<Vec<Font>> {
    /// Size of the checksum, the references, an unused field, and a `LOGFONTW`.
    const RECORD: usize = 104;
    let ctx = project.package().context();
    let Some(bank) = project.package().read_chunk_by_id(chunk_id::FONT_BANK)? else {
        return Ok(Vec::new());
    };
    let mut r = ByteReader::new(&bank);
    let count = r.read_u32()?;
    (0..count)
        .map(|_| {
            let handle = reference_handle(r.read_u32()?, ctx);
            let size = r.read_u32()? as usize;
            let compressed = r.read_u32()? as usize;
            let data = zlib_decompress(r.read_bytes(compressed)?, Some(size))?;
            let mut record = handle.to_le_bytes().to_vec();
            record.extend_from_slice(ByteReader::new(&data).read_bytes(RECORD)?);
            Ok(Font {
                reserved: 0,
                ..read_all(&record)?
            })
        })
        .collect()
}
