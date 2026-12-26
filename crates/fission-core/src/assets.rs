use std::ops::Range;

use lz4_flex::block::decompress as lz4_decompress;
use serde::Serialize;

use crate::chunks::ParseContext;
use crate::crypto::{looks_like_zlib, zlib_decompress};
use crate::error::{FissionError, Result};
use crate::reader::ByteReader;

/// Encoding family of an indexed image bank entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ImageStorageKind {
    /// Fusion 2.5+ inline 40-byte header + LZ4/raw pixel payload.
    Fusion25Plus,
    /// Classic Fusion 2.5 `[handle, decomp_size, comp_size, zlib(header + pixels)]`.
    Fusion25Classic,
}

/// Lightweight offset-indexed entry in `ImageBank` (`0x6666`), requiring zero pixel decoding upfront.
#[derive(Debug, Clone, Serialize)]
pub struct ImageEntry {
    pub index: usize,
    pub handle: u32,
    pub width: Option<u16>,
    pub height: Option<u16>,
    pub graphic_mode: Option<u8>,
    pub flags: Option<u8>,
    pub storage: ImageStorageKind,
    /// Byte offset inside the `ImageBank` chunk payload.
    pub offset: usize,
    /// Raw byte length of this entry's payload.
    pub raw_size: usize,
}

impl ImageEntry {
    #[must_use]
    pub const fn range(&self) -> Range<usize> {
        self.offset..self.offset + self.raw_size
    }
}

/// Decoded RGBA8 image ready for PNG export or `egui` texture upload.
#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub handle: u32,
    pub width: u32,
    pub height: u32,
    pub hotspot_x: i16,
    pub hotspot_y: i16,
    pub action_x: i16,
    pub action_y: i16,
    /// Tightly packed `width * height * 4` RGBA8 pixels.
    pub rgba: Vec<u8>,
}

impl DecodedImage {
    /// Encodes this RGBA8 image to PNG bytes.
    pub fn to_png_bytes(&self) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut buf);
        image::ImageEncoder::write_image(
            encoder,
            &self.rgba,
            self.width,
            self.height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| FissionError::Decompression(format!("PNG encode failed: {e}")))?;
        Ok(buf)
    }
}

/// Lightweight offset-indexed entry in `SoundBank` (`0x6668`).
#[derive(Debug, Clone, Serialize)]
pub struct SoundEntry {
    pub index: usize,
    pub handle: u32,
    pub flags: u32,
    pub name_len: u32,
    pub decompressed_size: usize,
    pub offset: usize,
    pub raw_size: usize,
}

impl SoundEntry {
    #[must_use]
    pub const fn range(&self) -> Range<usize> {
        self.offset..self.offset + self.raw_size
    }
}

/// Decoded sound sample with name, detected audio extension, and raw audio bytes.
#[derive(Debug, Clone)]
pub struct DecodedSound {
    pub handle: u32,
    pub name: String,
    pub extension: &'static str,
    pub data: Vec<u8>,
}

/// Scans `ImageBank` (`0x6666`) lazily into offset-indexed entries without decompressing pixels.
pub fn index_image_bank(bank_bytes: &[u8], ctx: &ParseContext) -> Result<Vec<ImageEntry>> {
    if bank_bytes.len() < 4 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(bank_bytes);
    let count = r.read_u32()? as usize;
    if count == 0 {
        return Ok(Vec::new());
    }

    // Detect Fusion 2.5+ inline format vs classic zlib-wrapped format empirically on the first entry:
    // Classic entries have `[handle: u32][decomp_sz: u32][comp_sz: u32][zlib 0x78 ...]`.
    let is_plus_layout = if ctx.plus && bank_bytes.len() >= 44 {
        let classic_zlib = bank_bytes.get(16..18).is_some_and(looks_like_zlib);
        !classic_zlib
    } else {
        false
    };

    let mut entries = Vec::with_capacity(count.min(65536));
    if is_plus_layout {
        for index in 0..count {
            let entry_start = r.position();
            if r.remaining() < 40 {
                break;
            }
            let handle = r.read_u32()?;
            let _unk = r.read_u32()?;
            let _checksum = r.read_u32()?;
            let _refs = r.read_u32()?;
            let data_size = r.read_u32()? as usize;
            let width = r.read_u16()?;
            let height = r.read_u16()?;
            let graphic_mode = r.read_u8()?;
            let flags = r.read_u8()?;
            let _pad = r.read_u16()?;
            r.skip(12)?; // hotspots + action points + transparent color

            if data_size > r.remaining() {
                break;
            }
            r.skip(data_size)?;

            entries.push(ImageEntry {
                index,
                handle,
                width: Some(width),
                height: Some(height),
                graphic_mode: Some(graphic_mode),
                flags: Some(flags),
                storage: ImageStorageKind::Fusion25Plus,
                offset: entry_start,
                raw_size: 40 + data_size,
            });
        }
    } else {
        for index in 0..count {
            let entry_start = r.position();
            if r.remaining() < 12 {
                break;
            }
            let handle = r.read_u32()?;
            let _decomp_size = r.read_u32()?;
            let comp_size = r.read_u32()? as usize;
            if comp_size > r.remaining() {
                break;
            }
            r.skip(comp_size)?;

            entries.push(ImageEntry {
                index,
                handle,
                width: None,
                height: None,
                graphic_mode: None,
                flags: None,
                storage: ImageStorageKind::Fusion25Classic,
                offset: entry_start,
                raw_size: 12 + comp_size,
            });
        }
    }

    Ok(entries)
}

/// Decodes a single indexed image entry from `ImageBank` into RGBA8 pixels.
pub fn decode_image(bank_bytes: &[u8], entry: &ImageEntry) -> Result<DecodedImage> {
    let slice = bank_bytes
        .get(entry.range())
        .ok_or_else(|| FissionError::NotFound(format!("image #{} out of bounds", entry.handle)))?;

    match entry.storage {
        ImageStorageKind::Fusion25Plus => decode_image_plus(slice),
        ImageStorageKind::Fusion25Classic => decode_image_classic(slice),
    }
}

fn decode_image_plus(slice: &[u8]) -> Result<DecodedImage> {
    let mut r = ByteReader::new(slice);
    let handle = r.read_u32()?;
    let _unk = r.read_u32()?;
    let _checksum = r.read_u32()?;
    let _refs = r.read_u32()?;
    let data_size = r.read_u32()? as usize;
    let width = u32::from(r.read_u16()?);
    let height = u32::from(r.read_u16()?);
    let graphic_mode = r.read_u8()?;
    let flags = r.read_u8()?;
    let _pad = r.read_u16()?;
    let hotspot_x = r.read_i16()?;
    let hotspot_y = r.read_i16()?;
    let action_x = r.read_i16()?;
    let action_y = r.read_i16()?;
    let transparent_color = r.read_u32()?;

    let payload = r.read_bytes(data_size.min(r.remaining()))?;
    let is_lz4 = (flags & 0x80) != 0 || (flags & 0x40) != 0;
    let pixels = if is_lz4 && payload.len() >= 4 {
        let decomp_len =
            u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
        lz4_decompress(&payload[4..], decomp_len)
            .or_else(|_| {
                if looks_like_zlib(&payload[4..]) {
                    zlib_decompress(&payload[4..], Some(decomp_len)).map_err(|e| {
                        lz4_flex::block::DecompressError::OutputTooSmall {
                            expected: decomp_len,
                            actual: e.to_string().len(),
                        }
                    })
                } else {
                    Ok(payload[4..].to_vec())
                }
            })
            .map_err(|e| FissionError::Decompression(format!("image #{handle} LZ4 failed: {e}")))?
    } else if looks_like_zlib(payload) {
        zlib_decompress(payload, None)?
    } else {
        payload.to_vec()
    };

    let rgba = decode_pixel_buffer(
        &pixels,
        width,
        height,
        graphic_mode,
        flags,
        transparent_color,
    );
    Ok(DecodedImage {
        handle,
        width,
        height,
        hotspot_x,
        hotspot_y,
        action_x,
        action_y,
        rgba,
    })
}

fn decode_image_classic(slice: &[u8]) -> Result<DecodedImage> {
    let mut r = ByteReader::new(slice);
    let handle = r.read_u32()?;
    let decomp_size = r.read_u32()? as usize;
    let comp_size = r.read_u32()? as usize;
    let stream = r.read_bytes(comp_size.min(r.remaining()))?;
    let decompressed = if looks_like_zlib(stream) {
        zlib_decompress(stream, Some(decomp_size))?
    } else {
        stream.to_vec()
    };

    let mut ir = ByteReader::new(&decompressed);
    let _checksum = ir.read_u32()?;
    let _refs = ir.read_u32()?;
    let data_size = ir.read_u32()? as usize;
    let width = u32::from(ir.read_u16()?);
    let height = u32::from(ir.read_u16()?);
    let graphic_mode = ir.read_u8()?;
    let flags = ir.read_u8()?;
    let _pad = ir.read_u16()?;
    let hotspot_x = ir.read_i16()?;
    let hotspot_y = ir.read_i16()?;
    let action_x = ir.read_i16()?;
    let action_y = ir.read_i16()?;
    let transparent_color = ir.read_u32()?;

    let pixels = ir.read_bytes(data_size.min(ir.remaining()))?;
    let rgba = decode_pixel_buffer(
        pixels,
        width,
        height,
        graphic_mode,
        flags,
        transparent_color,
    );
    Ok(DecodedImage {
        handle,
        width,
        height,
        hotspot_x,
        hotspot_y,
        action_x,
        action_y,
        rgba,
    })
}

/// Converts Fusion surface pixel formats (BGRA32, BGR24, RGB565, RGB555, optional separate alpha plane)
/// into tightly packed RGBA8.
#[allow(clippy::many_single_char_names)]
fn decode_pixel_buffer(
    raw: &[u8],
    width: u32,
    height: u32,
    graphic_mode: u8,
    flags: u8,
    transparent_color: u32,
) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let pixel_count = w.saturating_mul(h);
    let mut rgba = vec![0u8; pixel_count * 4];
    if pixel_count == 0 || raw.is_empty() {
        return rgba;
    }

    let has_alpha_flag = (flags & 0x08) != 0;
    let is_rgba_flag = (flags & 0x10) != 0;
    let tr_r = (transparent_color & 0xFF) as u8;
    let tr_g = ((transparent_color >> 8) & 0xFF) as u8;
    let tr_b = ((transparent_color >> 16) & 0xFF) as u8;

    // 32-bit BGRA / RGBA (Fusion 2.5+ mode 8 or RGBA flag with 4 bytes/px)
    if (graphic_mode == 8 || is_rgba_flag) && raw.len() >= pixel_count * 4 {
        for (dst, src) in rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(raw.as_chunks::<4>().0)
        {
            // Fusion 2.5+ D3D11 textures store BGRA8 (or RGBA8 when graphic_mode != 8)
            if graphic_mode == 8 {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = src[3];
            } else {
                dst.copy_from_slice(src);
            }
        }
        return rgba;
    }

    // 24-bit BGR with optional 2-byte-aligned scanline padding + optional separate alpha plane
    if graphic_mode == 4 {
        let pad = (4 - ((w * 3) % 4)) % 4;
        // Classic Fusion 2.5 aligns color rows to 2 bytes (sometimes 4); check which fits!
        let pad2 = (w * 3) % 2;
        let stride2 = w * 3 + pad2;
        let stride4 = w * 3 + pad;
        let stride = if raw.len() >= stride2 * h && (raw.len() < stride4 * h || pad2 == pad) {
            stride2
        } else if raw.len() >= stride4 * h {
            stride4
        } else {
            w * 3
        };

        let color_bytes = stride * h;
        let alpha_pad = (4 - (w % 4)) % 4;
        let alpha_stride = w + alpha_pad;
        let has_alpha_plane = has_alpha_flag && raw.len() >= color_bytes + alpha_stride * h;

        for y in 0..h {
            let row_off = y * stride;
            for x in 0..w {
                let p = row_off + x * 3;
                if p + 2 >= raw.len() {
                    break;
                }
                let b = raw[p];
                let g = raw[p + 1];
                let r = raw[p + 2];
                let a = if has_alpha_plane {
                    raw[color_bytes + y * alpha_stride + x]
                } else if r == tr_r && g == tr_g && b == tr_b {
                    0
                } else {
                    255
                };
                let dst = (y * w + x) * 4;
                rgba[dst] = r;
                rgba[dst + 1] = g;
                rgba[dst + 2] = b;
                rgba[dst + 3] = a;
            }
        }
        return rgba;
    }

    // 16-bit RGB565 (mode 6) or RGB555 (mode 7)
    if matches!(graphic_mode, 6 | 7) {
        let pad = (w * 2) % 4;
        let stride = if raw.len() >= (w * 2 + pad) * h {
            w * 2 + pad
        } else {
            w * 2
        };
        let color_bytes = stride * h;
        let alpha_stride = w + ((4 - (w % 4)) % 4);
        let has_alpha_plane = has_alpha_flag && raw.len() >= color_bytes + alpha_stride * h;

        for y in 0..h {
            let row_off = y * stride;
            for x in 0..w {
                let p = row_off + x * 2;
                if p + 1 >= raw.len() {
                    break;
                }
                let px = u16::from_le_bytes([raw[p], raw[p + 1]]);
                let (r, g, b) = if graphic_mode == 6 {
                    (
                        (((px >> 11) & 0x1F) * 255 / 31) as u8,
                        (((px >> 5) & 0x3F) * 255 / 63) as u8,
                        ((px & 0x1F) * 255 / 31) as u8,
                    )
                } else {
                    (
                        (((px >> 10) & 0x1F) * 255 / 31) as u8,
                        (((px >> 5) & 0x1F) * 255 / 31) as u8,
                        ((px & 0x1F) * 255 / 31) as u8,
                    )
                };
                let a = if has_alpha_plane {
                    raw[color_bytes + y * alpha_stride + x]
                } else {
                    255
                };
                let dst = (y * w + x) * 4;
                rgba[dst] = r;
                rgba[dst + 1] = g;
                rgba[dst + 2] = b;
                rgba[dst + 3] = a;
            }
        }
        return rgba;
    }

    // Fallback: best-effort 4-byte or 3-byte copy so preview never panics.
    if raw.len() >= pixel_count * 4 {
        rgba.copy_from_slice(&raw[..pixel_count * 4]);
    }
    rgba
}

/// Scans `SoundBank` (`0x6668`) lazily into offset-indexed entries without decompressing audio.
pub fn index_sound_bank(bank_bytes: &[u8]) -> Result<Vec<SoundEntry>> {
    if bank_bytes.len() < 4 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(bank_bytes);
    let count = r.read_u32()? as usize;
    let mut entries = Vec::with_capacity(count.min(16384));

    for index in 0..count {
        let entry_start = r.position();
        if r.remaining() < 32 {
            break;
        }
        let handle = r.read_u32()?;
        let _checksum = r.read_u32()?;
        let _refs = r.read_u32()?;
        let decompressed_size = r.read_u32()? as usize;
        let flags = r.read_u32()?;
        let _reserved = r.read_u32()?;
        let name_len = r.read_u32()?;
        let comp_size = r.read_u32()? as usize;
        if comp_size > r.remaining() {
            break;
        }
        r.skip(comp_size)?;

        entries.push(SoundEntry {
            index,
            handle,
            flags,
            name_len,
            decompressed_size,
            offset: entry_start,
            raw_size: 32 + comp_size,
        });
    }

    Ok(entries)
}

/// Decodes a single indexed sound entry from `SoundBank` into its name + audio payload.
pub fn decode_sound(
    bank_bytes: &[u8],
    entry: &SoundEntry,
    ctx: &ParseContext,
) -> Result<DecodedSound> {
    let slice = bank_bytes
        .get(entry.range())
        .ok_or_else(|| FissionError::NotFound(format!("sound #{} out of bounds", entry.handle)))?;
    let payload = &slice[32..];
    let decoded = if looks_like_zlib(payload) {
        zlib_decompress(payload, Some(entry.decompressed_size))?
    } else {
        payload.to_vec()
    };

    let name_bytes = (entry.name_len as usize) * if ctx.unicode { 2 } else { 1 };
    let (name, audio_data) = if name_bytes <= decoded.len() {
        let mut nr = ByteReader::new(&decoded[..name_bytes]);
        let name = nr
            .read_fixed_str(entry.name_len as usize, ctx.unicode)
            .unwrap_or_else(|_| format!("sound_{}", entry.handle));
        (name, decoded[name_bytes..].to_vec())
    } else {
        (format!("sound_{}", entry.handle), decoded)
    };

    let extension = detect_audio_extension(&audio_data);
    Ok(DecodedSound {
        handle: entry.handle,
        name,
        extension,
        data: audio_data,
    })
}

fn detect_audio_extension(data: &[u8]) -> &'static str {
    if data.starts_with(b"RIFF") {
        "wav"
    } else if data.starts_with(b"OggS") {
        "ogg"
    } else if data.starts_with(b"ID3")
        || (data.len() >= 2 && data[0] == 0xFF && (data[1] & 0xE0) == 0xE0)
    {
        "mp3"
    } else if data.starts_with(b"fLaC") {
        "flac"
    } else if data.starts_with(b"MThd") {
        "mid"
    } else {
        "bin"
    }
}
