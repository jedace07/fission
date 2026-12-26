use std::borrow::Cow;
use std::io::Read;
use std::ops::Range;

use flate2::read::ZlibDecoder;
use lz4_flex::block::decompress as lz4_decompress;
use serde::Serialize;

use crate::chunks::ParseContext;
use crate::crypto::{looks_like_zlib, zlib_decompress};
use crate::error::{FissionError, Result};
use crate::reader::ByteReader;

/// Converts a handle stored in a bank to the one objects and events refer to it by.
///
/// From build 284 on, bank handles count from one while references count from zero.
#[must_use]
pub fn reference_handle(bank_handle: u32, ctx: &ParseContext) -> u32 {
    if ctx.product_build >= 284 {
        bank_handle.wrapping_sub(1)
    } else {
        bank_handle
    }
}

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
    /// Handle that objects refer to this image by.
    pub handle: u32,
    pub width: Option<u16>,
    pub height: Option<u16>,
    pub graphic_mode: Option<u8>,
    pub flags: Option<u8>,
    /// Whether colors were multiplied by an inline alpha channel when the project was built.
    pub premultiplied: bool,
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
    /// Handle that events refer to this sample by.
    pub handle: u32,
    pub name: String,
    #[serde(skip)]
    pub checksum: u32,
    #[serde(skip)]
    pub references: u32,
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
///
/// `premultiplied` is the project's setting for images with an inline alpha channel.
pub fn index_image_bank(
    bank_bytes: &[u8],
    ctx: &ParseContext,
    premultiplied: bool,
) -> Result<Vec<ImageEntry>> {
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
            let handle = reference_handle(r.read_u32()?, ctx);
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
                premultiplied,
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
            let handle = reference_handle(r.read_u32()?, ctx);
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
                premultiplied,
                storage: ImageStorageKind::Fusion25Classic,
                offset: entry_start,
                raw_size: 12 + comp_size,
            });
        }
    }

    Ok(entries)
}

/// Reads an indexed image entry from `ImageBank` and decompresses its pixels.
pub fn read_image(bank_bytes: &[u8], entry: &ImageEntry) -> Result<StoredImage> {
    let slice = bank_bytes
        .get(entry.range())
        .ok_or_else(|| FissionError::NotFound(format!("image #{} out of bounds", entry.handle)))?;

    let (header, pixels) = match entry.storage {
        ImageStorageKind::Fusion25Plus => {
            let mut r = ByteReader::new(slice);
            r.skip(8)?; // handle, unknown
            let (header, payload) = ImageHeader::read(&mut r)?;
            let pixels = header.layout()?.unpack(payload)?.into_owned();
            (header, pixels)
        }
        ImageStorageKind::Fusion25Classic => {
            let mut r = ByteReader::new(slice);
            r.skip(4)?; // handle
            let size = r.read_u32()? as usize;
            let stored_size = r.read_u32()? as usize;
            let data = zlib_decompress(r.read_bytes(stored_size)?, Some(size))?;
            let (header, pixels) = ImageHeader::read(&mut ByteReader::new(&data))?;
            (header, pixels.to_vec())
        }
    };
    Ok(StoredImage {
        handle: entry.handle,
        premultiplied: entry.premultiplied,
        header,
        pixels,
    })
}

/// Decodes a single indexed image entry from `ImageBank` into RGBA8 pixels.
pub fn decode_image(bank_bytes: &[u8], entry: &ImageEntry) -> Result<DecodedImage> {
    read_image(bank_bytes, entry)?.decode()
}

/// An image of a compiled game with its pixels as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredImage {
    /// Handle that objects refer to this image by.
    pub handle: u32,
    pub header: ImageHeader,
    /// Whether colors were multiplied by an inline alpha channel.
    pub premultiplied: bool,
    pub pixels: Vec<u8>,
}

impl StoredImage {
    pub fn decode(&self) -> Result<DecodedImage> {
        self.header
            .decode(self.handle, self.premultiplied, &self.pixels)
    }

    /// Converts the pixels to 24-bit colors with a separate alpha plane, or with the transparent
    /// color if the image has no alpha. The colors stay as they are, except that premultiplied ones
    /// are restored.
    pub fn into_24_bit(self) -> Result<Self> {
        const BGR24: u8 = 4;
        let from = self.header.layout()?;
        if self.header.graphic_mode == BGR24 {
            return Ok(self);
        }
        let mut header = self.header;
        header.graphic_mode = BGR24;
        header.flags &= !(PixelLayout::HAS_ALPHA | PixelLayout::INLINE_ALPHA);
        if from.alpha != AlphaSource::ColorKey {
            header.flags |= PixelLayout::HAS_ALPHA;
        }
        let to = header.layout()?;
        let mut pixels = vec![0; to.size()];
        let (colors, plane) = pixels.split_at_mut(to.color_stride() * to.height);
        let rgba = self.decode()?.rgba;
        for (i, &[r, g, b, alpha]) in rgba.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % to.width, i / to.width);
            colors[y * to.color_stride() + x * 3..][..3].copy_from_slice(&[b, g, r]);
            if !plane.is_empty() {
                plane[y * to.alpha_stride() + x] = alpha;
            }
        }
        Ok(Self {
            header,
            premultiplied: false,
            pixels,
            ..self
        })
    }
}

/// Decodes an image record of a `.mfa` project: its handle, header, and pixels.
pub fn decode_project_image(record: &[u8]) -> Result<DecodedImage> {
    /// Image flags for run-length encoded pixels of 16 and 24 bits.
    const RUN_LENGTH: u8 = 0x02 | 0x04;
    /// Image flag for pixels stored as their size and a zlib stream.
    const ZLIB: u8 = 0x08;

    let mut r = ByteReader::new(record);
    let handle = r.read_u32()?;
    let (header, data) = ImageHeader::read(&mut r)?;
    let pixels = if header.flags & ZLIB != 0 {
        let mut r = ByteReader::new(data);
        let size = r.read_u32()? as usize;
        Cow::Owned(zlib_decompress(r.remaining_slice(), Some(size))?)
    } else if header.flags & RUN_LENGTH != 0 {
        let layout = header.layout()?;
        Cow::Owned(expand_runs(data, layout.pixel_size(), layout.size())?)
    } else {
        Cow::Borrowed(data)
    };
    header.decode(handle, false, &pixels)
}

/// Expands run-length encoded pixels. A count up to 128 repeats the next pixel, a higher one is
/// followed by that many less 128 different pixels, and 0 ends the image.
fn expand_runs(data: &[u8], pixel_size: usize, size: usize) -> Result<Vec<u8>> {
    let mut r = ByteReader::new(data);
    let mut pixels = Vec::with_capacity(size.min(data.len() * 128));
    loop {
        match usize::from(r.read_u8()?) {
            0 => return Ok(pixels),
            count @ 1..=128 => pixels.extend(r.read_bytes(pixel_size)?.repeat(count)),
            count => pixels.extend_from_slice(r.read_bytes((count - 128) * pixel_size)?),
        }
    }
}

/// What comes in front of every image's pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageHeader {
    pub checksum: u32,
    pub references: u32,
    pub width: u16,
    pub height: u16,
    pub graphic_mode: u8,
    pub flags: u8,
    pub hotspot: [i16; 2],
    pub action_point: [i16; 2],
    /// `0x00BBGGRR`
    pub transparent_color: u32,
}

impl ImageHeader {
    /// Returns the header and the stored pixels behind it.
    fn read<'a>(r: &mut ByteReader<'a>) -> Result<(Self, &'a [u8])> {
        let checksum = r.read_u32()?;
        let references = r.read_u32()?;
        let data_size = r.read_u32()? as usize;
        let header = Self {
            checksum,
            references,
            width: r.read_u16()?,
            height: r.read_u16()?,
            graphic_mode: r.read_u8()?,
            flags: r.read_u8()?,
            hotspot: {
                r.skip(2)?;
                [r.read_i16()?, r.read_i16()?]
            },
            action_point: [r.read_i16()?, r.read_i16()?],
            transparent_color: r.read_u32()?,
        };
        Ok((header, r.read_bytes(data_size)?))
    }

    fn layout(&self) -> Result<PixelLayout> {
        PixelLayout::new(self.width, self.height, self.graphic_mode, self.flags)
    }

    fn decode(&self, handle: u32, premultiplied: bool, pixels: &[u8]) -> Result<DecodedImage> {
        let [r, g, b, _] = self.transparent_color.to_le_bytes();
        Ok(DecodedImage {
            handle,
            width: u32::from(self.width),
            height: u32::from(self.height),
            hotspot_x: self.hotspot[0],
            hotspot_y: self.hotspot[1],
            action_x: self.action_point[0],
            action_y: self.action_point[1],
            rgba: self.layout()?.to_rgba(pixels, [r, g, b], premultiplied)?,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColorFormat {
    Rgb555,
    Rgb565,
    Bgr24,
    /// The fourth byte is unused unless alpha is [`AlphaSource::Inline`].
    Bgrx32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AlphaSource {
    /// Pixels in the image's transparent color are invisible.
    ColorKey,
    /// One byte per pixel, stored after all colors.
    Plane,
    /// The fourth byte of every pixel.
    Inline,
}

/// How an image's pixels are laid out once decompressed.
struct PixelLayout {
    width: usize,
    height: usize,
    format: ColorFormat,
    alpha: AlphaSource,
}

impl PixelLayout {
    const HAS_ALPHA: u8 = 0x10;
    const INLINE_ALPHA: u8 = 0x80;

    fn new(width: u16, height: u16, graphic_mode: u8, flags: u8) -> Result<Self> {
        let format = match graphic_mode {
            4 => ColorFormat::Bgr24,
            // Not seen in any file. Taken to be the format that is otherwise missing.
            6 => ColorFormat::Rgb555,
            7 => ColorFormat::Rgb565,
            8 => ColorFormat::Bgrx32,
            other => {
                return Err(FissionError::Decompression(format!(
                    "unknown image pixel format {other}"
                )));
            }
        };
        let alpha = if format == ColorFormat::Bgrx32 && flags & Self::INLINE_ALPHA != 0 {
            AlphaSource::Inline
        } else if flags & Self::HAS_ALPHA != 0 {
            AlphaSource::Plane
        } else {
            AlphaSource::ColorKey
        };
        Ok(Self {
            width: usize::from(width),
            height: usize::from(height),
            format,
            alpha,
        })
    }

    const fn pixel_size(&self) -> usize {
        match self.format {
            ColorFormat::Rgb555 | ColorFormat::Rgb565 => 2,
            ColorFormat::Bgr24 => 3,
            ColorFormat::Bgrx32 => 4,
        }
    }

    /// Rows of 24-bit images hold an even number of pixels.
    const fn color_stride(&self) -> usize {
        match self.format {
            ColorFormat::Bgr24 => self.width.next_multiple_of(2) * 3,
            _ => self.width * self.pixel_size(),
        }
    }

    const fn alpha_stride(&self) -> usize {
        self.width.next_multiple_of(4)
    }

    const fn size(&self) -> usize {
        let alpha = match self.alpha {
            AlphaSource::Plane => self.alpha_stride(),
            AlphaSource::ColorKey | AlphaSource::Inline => 0,
        };
        (self.color_stride() + alpha) * self.height
    }

    /// Decompresses the pixels of a Fusion 2.5+ image: `[size: u32][LZ4 block]`, or the bare
    /// pixels. No flag tells them apart, but only the first starts with the expected size.
    fn unpack<'a>(&self, payload: &'a [u8]) -> Result<Cow<'a, [u8]>> {
        /// An LZ4 block can't grow by more than this, which rules out absurd allocations.
        const MAX_RATIO: usize = 255;
        let size = self.size();
        if let Some((prefix, block)) = payload.split_first_chunk::<4>()
            && u32::from_le_bytes(*prefix) as usize == size
            && size / MAX_RATIO <= block.len()
        {
            match lz4_decompress(block, size) {
                Ok(pixels) => return Ok(Cow::Owned(pixels)),
                Err(e) if payload.len() != size => {
                    return Err(FissionError::Decompression(format!("image LZ4: {e}")));
                }
                Err(_) => {}
            }
        }
        Ok(Cow::Borrowed(payload))
    }

    fn to_rgba(&self, pixels: &[u8], key: [u8; 3], premultiplied: bool) -> Result<Vec<u8>> {
        if pixels.len() < self.size() {
            return Err(FissionError::Decompression(format!(
                "image needs {} bytes of pixels but has {}",
                self.size(),
                pixels.len()
            )));
        }
        let (colors, plane) = pixels.split_at(self.color_stride() * self.height);
        let mut rgba = Vec::with_capacity(self.width * self.height * 4);
        for y in 0..self.height {
            let row = &colors[y * self.color_stride()..][..self.width * self.pixel_size()];
            let alphas = match self.alpha {
                AlphaSource::Plane => &plane[y * self.alpha_stride()..][..self.width],
                AlphaSource::ColorKey | AlphaSource::Inline => &[],
            };
            for (x, pixel) in row.chunks_exact(self.pixel_size()).enumerate() {
                let mut color = self.color(pixel);
                let alpha = match self.alpha {
                    AlphaSource::Plane => alphas[x],
                    AlphaSource::ColorKey => u8::from(!self.is_key(pixel, key)) * 255,
                    AlphaSource::Inline => pixel[3],
                };
                if premultiplied && self.alpha == AlphaSource::Inline && alpha > 0 {
                    color = color.map(|c| unmultiply(c, alpha));
                }
                rgba.extend_from_slice(&[color[0], color[1], color[2], alpha]);
            }
        }
        Ok(rgba)
    }

    /// Red, green, and blue of one stored pixel.
    fn color(&self, pixel: &[u8]) -> [u8; 3] {
        let scale = |(value, bits): (u16, u32)| {
            let max = (1 << bits) - 1;
            (value * 255 / max) as u8
        };
        self.packed_color(pixel)
            .map_or_else(|| [pixel[2], pixel[1], pixel[0]], |c| c.map(scale))
    }

    /// Whether a pixel has the transparent color, which lost the same low bits as the pixels.
    fn is_key(&self, pixel: &[u8], key: [u8; 3]) -> bool {
        match self.packed_color(pixel) {
            Some(color) => color
                .iter()
                .zip(key)
                .all(|(&(value, bits), key)| value == u16::from(key) >> (8 - bits)),
            None => self.color(pixel) == key,
        }
    }

    /// Red, green, and blue of a 16-bit pixel, each with its number of bits.
    fn packed_color(&self, pixel: &[u8]) -> Option<[(u16, u32); 3]> {
        let green_bits = match self.format {
            ColorFormat::Rgb555 => 5,
            ColorFormat::Rgb565 => 6,
            ColorFormat::Bgr24 | ColorFormat::Bgrx32 => return None,
        };
        let value = u16::from_le_bytes([pixel[0], pixel[1]]);
        let field = |shift: u32, bits: u32| ((value >> shift) & ((1 << bits) - 1), bits);
        Some([field(5 + green_bits, 5), field(5, green_bits), field(0, 5)])
    }
}

/// Undoes a multiplication by `alpha`, which must not be zero.
fn unmultiply(color: u8, alpha: u8) -> u8 {
    let (color, alpha) = (u16::from(color), u16::from(alpha));
    ((color * 255 + alpha / 2) / alpha).min(255) as u8
}

/// Scans `SoundBank` (`0x6668`) lazily into offset-indexed entries. Only the name at the start of
/// each payload is decompressed.
pub fn index_sound_bank(bank_bytes: &[u8], ctx: &ParseContext) -> Result<Vec<SoundEntry>> {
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
        let handle = reference_handle(r.read_u32()?, ctx);
        let checksum = r.read_u32()?;
        let references = r.read_u32()?;
        let decompressed_size = r.read_u32()? as usize;
        let flags = r.read_u32()?;
        let _reserved = r.read_u32()?;
        let name_len = r.read_u32()?;
        let comp_size = r.read_u32()? as usize;
        if comp_size > r.remaining() {
            break;
        }
        let payload = r.read_bytes(comp_size)?;
        let name = read_sound_name(payload, name_len as usize, ctx)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("sound_{handle}"));

        entries.push(SoundEntry {
            index,
            handle,
            name,
            checksum,
            references,
            flags,
            name_len,
            decompressed_size,
            offset: entry_start,
            raw_size: 32 + comp_size,
        });
    }

    Ok(entries)
}

fn read_sound_name(payload: &[u8], name_len: usize, ctx: &ParseContext) -> Option<String> {
    const MAX_NAME: usize = 1024;
    if name_len > MAX_NAME {
        return None;
    }
    let len = name_len * if ctx.unicode { 2 } else { 1 };
    let mut bytes = vec![0; len];
    if looks_like_zlib(payload) {
        ZlibDecoder::new(payload).read_exact(&mut bytes).ok()?;
    } else {
        bytes.copy_from_slice(payload.get(..len)?);
    }
    ByteReader::new(&bytes)
        .read_fixed_str(name_len, ctx.unicode)
        .ok()
}

/// A font that text objects and counters refer to by handle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FontEntry {
    pub handle: u32,
    pub face: String,
    /// Character height in pixels.
    pub height: u32,
    /// Weight from 100 to 900, where 400 is regular and 700 is bold.
    pub weight: u32,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
}

/// Reads `FontBank` (`0x6667`), whose entries wrap a Windows `LOGFONT`.
pub fn parse_font_bank(bank_bytes: &[u8], ctx: &ParseContext) -> Result<Vec<FontEntry>> {
    let mut r = ByteReader::new(bank_bytes);
    let count = r.read_u32()? as usize;
    let mut fonts = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let handle = reference_handle(r.read_u32()?, ctx);
        let size = r.read_u32()? as usize;
        let compressed = r.read_u32()? as usize;
        let data = zlib_decompress(r.read_bytes(compressed)?, Some(size))?;
        fonts.push(parse_log_font(&data, handle, ctx)?);
    }
    Ok(fonts)
}

fn parse_log_font(data: &[u8], handle: u32, ctx: &ParseContext) -> Result<FontEntry> {
    const FACE_CHARS: usize = 32;
    let mut r = ByteReader::new(data);
    r.skip(12)?; // checksum, reference count, size
    let height = r.read_i32()?.unsigned_abs();
    r.skip(12)?; // width, escapement, orientation
    let weight = r.read_u32()?;
    let italic = r.read_u8()? != 0;
    let underline = r.read_u8()? != 0;
    let strikeout = r.read_u8()? != 0;
    r.skip(5)?; // charset, precision, quality, pitch
    let face = r.read_fixed_str(FACE_CHARS, ctx.unicode)?;
    Ok(FontEntry {
        handle,
        face: face.split('\0').next().unwrap_or_default().to_owned(),
        height,
        weight,
        italic,
        underline,
        strikeout,
    })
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

    let name_bytes = entry.name_len as usize * if ctx.unicode { 2 } else { 1 };
    let audio_data = decoded.get(name_bytes..).unwrap_or(&decoded).to_vec();

    let extension = detect_audio_extension(&audio_data);
    Ok(DecodedSound {
        handle: entry.handle,
        name: entry.name.clone(),
        extension,
        data: audio_data,
    })
}

/// Some encoders pad the first MPEG frame with a few zero bytes.
fn starts_with_mpeg_frame(data: &[u8]) -> bool {
    const MAX_PADDING: usize = 64;
    let padding = data
        .iter()
        .take(MAX_PADDING)
        .take_while(|b| **b == 0)
        .count();
    matches!(data.get(padding..padding + 2), Some([0xFF, b]) if b & 0xE0 == 0xE0)
}

/// File extension for audio data, or `bin` when the format is not recognized.
#[must_use]
pub fn detect_audio_extension(data: &[u8]) -> &'static str {
    if data.starts_with(b"RIFF") {
        "wav"
    } else if data.starts_with(b"OggS") {
        "ogg"
    } else if data.starts_with(b"ID3") || starts_with_mpeg_frame(data) {
        "mp3"
    } else if data.starts_with(b"fLaC") {
        "flac"
    } else if data.starts_with(b"MThd") {
        "mid"
    } else {
        "bin"
    }
}

#[cfg(test)]
mod tests {
    use super::{ImageHeader, PixelLayout, StoredImage, detect_audio_extension, expand_runs};

    #[test]
    fn padded_mpeg_frames_are_mp3() {
        assert_eq!(detect_audio_extension(&[0xFF, 0xFB, 0xB0]), "mp3");
        assert_eq!(detect_audio_extension(&[0, 0, 0, 0xFF, 0xFB, 0xB0]), "mp3");
        assert_eq!(detect_audio_extension(&[0; 80]), "bin");
        assert_eq!(detect_audio_extension(&[]), "bin");
    }

    /// Every layout stores two rows of three pixels, the last of which is transparent.
    fn decode(mode: u8, flags: u8, pixels: &[u8], premultiplied: bool) -> Vec<u8> {
        let layout = PixelLayout::new(3, 2, mode, flags).unwrap();
        assert_eq!(layout.size(), pixels.len());
        layout.to_rgba(pixels, [9, 8, 7], premultiplied).unwrap()
    }

    #[test]
    fn keyed_colors_are_transparent_and_only_24_bit_rows_are_padded() {
        let row = [3, 2, 1, 6, 5, 4, 7, 8, 9, 0xEE, 0xEE, 0xEE];
        let expected = [1, 2, 3, 255, 4, 5, 6, 255, 9, 8, 7, 0];
        assert_eq!(decode(4, 0, &row.repeat(2), false), expected.repeat(2));

        // Rows of 16-bit pixels are not padded.
        let row = [0x00, 0xF8, 0xE0, 0x07, 0x1F, 0x00];
        let primaries = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255];
        assert_eq!(decode(7, 0, &row.repeat(2), false), primaries.repeat(2));

        let row = [3, 2, 1, 0, 6, 5, 4, 0, 7, 8, 9, 0];
        assert_eq!(decode(8, 0x08, &row.repeat(2), true), expected.repeat(2));
    }

    #[test]
    fn alpha_planes_follow_the_colors() {
        let expected = [1, 2, 3, 255, 4, 5, 6, 128, 9, 8, 7, 0];
        let alpha = [255, 128, 0, 0xEE].repeat(2);

        let row = [3, 2, 1, 6, 5, 4, 7, 8, 9, 0xEE, 0xEE, 0xEE];
        let pixels = [row.repeat(2), alpha.clone()].concat();
        assert_eq!(decode(4, 0x10, &pixels, false), expected.repeat(2));

        let row = [3, 2, 1, 0, 6, 5, 4, 0, 7, 8, 9, 0];
        let pixels = [row.repeat(2), alpha].concat();
        assert_eq!(decode(8, 0x18, &pixels, true), expected.repeat(2));
    }

    #[test]
    fn inline_alpha_can_be_premultiplied() {
        let pixels = [3, 2, 1, 255, 0, 64, 128, 128, 0, 0, 0, 0].repeat(2);
        let straight = [1, 2, 3, 255, 128, 64, 0, 128, 0, 0, 0, 0].repeat(2);
        let restored = [1, 2, 3, 255, 255, 128, 0, 128, 0, 0, 0, 0].repeat(2);
        assert_eq!(decode(8, 0x98, &pixels, false), straight);
        assert_eq!(decode(8, 0x98, &pixels, true), restored);
    }

    #[test]
    fn converts_to_24_bit() {
        let convert = |flags, premultiplied, row: [u8; 12]| {
            let image = StoredImage {
                handle: 5,
                header: ImageHeader {
                    checksum: 1,
                    references: 2,
                    width: 3,
                    height: 2,
                    graphic_mode: 8,
                    flags,
                    hotspot: [1, 2],
                    action_point: [3, 4],
                    transparent_color: 0x0007_0809,
                },
                premultiplied,
                pixels: row.repeat(2),
            };
            let before = image.decode().unwrap().rgba;
            let converted = image.into_24_bit().unwrap();
            assert_eq!(converted.header.graphic_mode, 4);
            assert_eq!(converted.decode().unwrap().rgba, before);
            converted
        };
        let keyed = convert(0x08, true, [3, 2, 1, 0, 6, 5, 4, 0, 7, 8, 9, 0]);
        assert_eq!(keyed.header.flags, 0x08);
        assert_eq!(keyed.pixels.len(), 24);
        let inline = convert(0x98, true, [3, 2, 1, 255, 0, 64, 128, 128, 0, 0, 0, 0]);
        assert_eq!(inline.header.flags, 0x18);
        assert_eq!(inline.pixels.len(), 32);
    }

    #[test]
    fn compressed_and_bare_pixels_are_told_apart() {
        let layout = PixelLayout::new(3, 2, 8, 0x08).unwrap();
        let pixels = [5; 24];
        let packed = lz4_flex::block::compress_prepend_size(&pixels);
        assert_eq!(*layout.unpack(&packed).unwrap(), pixels);
        assert_eq!(*layout.unpack(&pixels).unwrap(), pixels);
        assert!(layout.to_rgba(&pixels[..20], [0; 3], false).is_err());
    }

    /// Projects store a magenta key as `F8 00 F8` along with 16-bit pixels.
    #[test]
    fn color_keys_match_16_bit_pixels() {
        let layout = PixelLayout::new(2, 1, 7, 0).unwrap();
        let rgba = layout
            .to_rgba(&[0x1F, 0xF8, 0x1F, 0xF0], [0xF8, 0, 0xF8], false)
            .unwrap();
        assert_eq!(rgba, [255, 0, 255, 0, 246, 0, 255, 255]);
    }

    #[test]
    fn expands_runs_and_literals() {
        let runs = [3, 1, 2, 0x82, 3, 4, 5, 6, 0];
        assert_eq!(
            expand_runs(&runs, 2, 10).unwrap(),
            [1, 2, 1, 2, 1, 2, 3, 4, 5, 6]
        );
        // The end marker is missing.
        assert!(expand_runs(&runs[..3], 2, 10).is_err());
    }
}
