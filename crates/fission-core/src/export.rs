// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Safe file-export helpers shared by CLI, MCP, GUI, and MFA reconstruction.

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::assets::DecodedImage;
use crate::error::{FissionError, Result};

/// Replaces path separators, Windows-reserved characters, control characters, and leading dots so
/// a name taken from an opened file cannot escape its target directory.
#[must_use]
pub fn sanitize_file_stem(name: &str) -> String {
    let stem: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let stem = stem.trim().trim_start_matches('.');
    if stem.is_empty() {
        "unnamed".into()
    } else {
        stem.into()
    }
}

/// Export filename for a sound entry (`0001_boom.wav`).
#[must_use]
pub fn sound_export_name(handle: u32, name: &str, extension: &str) -> String {
    format!("{handle:04}_{}.{extension}", sanitize_file_stem(name))
}

/// Writes `bytes` to `output` atomically via a sibling temporary file, refusing to overwrite any
/// path in `protected_inputs` (such as an actively memory-mapped `.exe` or `.dat`).
///
/// When `replace` is `false`, refuses to overwrite an existing file or dangling symlink.
pub fn write_file_atomic(
    output: &Path,
    bytes: &[u8],
    protected_inputs: &[&Path],
    replace: bool,
) -> Result<()> {
    if output.try_exists()? {
        let target = output.canonicalize()?;
        for input in protected_inputs {
            if let Ok(protected) = input.canonicalize()
                && target == protected
            {
                return Err(FissionError::Unsupported(
                    "the output can't replace the open game or its data file".into(),
                ));
            }
        }
    }

    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    if replace {
        file.persist(output)
    } else {
        file.persist_noclobber(output)
    }
    .map_err(|e| e.error)?;
    Ok(())
}

/// Union canvas dimensions and origin offset for a sequence of hotspot-aligned frames.
struct SpriteCanvas {
    width: u32,
    height: u32,
    min_x: i64,
    min_y: i64,
}

impl SpriteCanvas {
    fn from_frames(frames: &[DecodedImage]) -> Result<Self> {
        if frames.is_empty() {
            return Err(FissionError::NotFound(
                "the animation has no decodable frames".into(),
            ));
        }
        let mut min_x = i64::MAX;
        let mut min_y = i64::MAX;
        let mut max_x = i64::MIN;
        let mut max_y = i64::MIN;
        for frame in frames {
            let x0 = -i64::from(frame.hotspot_x);
            let y0 = -i64::from(frame.hotspot_y);
            min_x = min_x.min(x0);
            min_y = min_y.min(y0);
            max_x = max_x.max(x0 + i64::from(frame.width));
            max_y = max_y.max(y0 + i64::from(frame.height));
        }
        let width = u32::try_from((max_x - min_x).max(1))
            .map_err(|_| FissionError::Unsupported("animation canvas is too wide".into()))?;
        let height = u32::try_from((max_y - min_y).max(1))
            .map_err(|_| FissionError::Unsupported("animation canvas is too tall".into()))?;
        Ok(Self {
            width,
            height,
            min_x,
            min_y,
        })
    }

    fn blit(&self, frame: &DecodedImage, dst: &mut [u8], dst_stride_px: usize, x_offset_px: usize) {
        let dx = (-i64::from(frame.hotspot_x) - self.min_x) as usize + x_offset_px;
        let dy = (-i64::from(frame.hotspot_y) - self.min_y) as usize;
        let fw = frame.width as usize;
        let fh = frame.height as usize;
        for row in 0..fh {
            let src_start = row * fw * 4;
            let dst_start = ((dy + row) * dst_stride_px + dx) * 4;
            dst[dst_start..dst_start + fw * 4]
                .copy_from_slice(&frame.rgba[src_start..src_start + fw * 4]);
        }
    }
}

/// Encodes hotspot-aligned animation frames into an animated GIF using Fusion's tick timing.
pub fn encode_animation_gif(
    frames: &[DecodedImage],
    max_speed: u8,
    repeat: u16,
    frame_rate: f32,
) -> Result<Vec<u8>> {
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame, RgbaImage};

    let canvas = SpriteCanvas::from_frames(frames)?;
    let speed = f32::from(max_speed.max(1));
    let rate = frame_rate.max(1.0);
    // Fusion advances a frame every 100 ticks at `speed` ticks per game frame.
    let delay_ms = (100_000.0 / (speed * rate)).round().clamp(20.0, 65_530.0) as u32;
    let delay = Delay::from_numer_denom_ms(delay_ms, 1);

    let mut out = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut out, 10);
        let repeat_mode = if repeat == 0 {
            Repeat::Infinite
        } else {
            Repeat::Finite(repeat)
        };
        encoder
            .set_repeat(repeat_mode)
            .map_err(|e| FissionError::Decompression(format!("GIF encode failed: {e}")))?;

        let frame_bytes = canvas.width as usize * canvas.height as usize * 4;
        for src in frames {
            let mut rgba = vec![0u8; frame_bytes];
            canvas.blit(src, &mut rgba, canvas.width as usize, 0);
            let buffer = RgbaImage::from_raw(canvas.width, canvas.height, rgba)
                .ok_or_else(|| FissionError::Decompression("invalid RGBA canvas size".into()))?;
            encoder
                .encode_frame(Frame::from_parts(buffer, 0, 0, delay))
                .map_err(|e| FissionError::Decompression(format!("GIF encode failed: {e}")))?;
        }
    }
    Ok(out)
}

/// Encodes hotspot-aligned animation frames into a horizontal RGBA8 PNG sprite sheet.
pub fn encode_sprite_sheet_png(frames: &[DecodedImage]) -> Result<Vec<u8>> {
    let canvas = SpriteCanvas::from_frames(frames)?;
    let total_width = canvas
        .width
        .checked_mul(frames.len() as u32)
        .ok_or_else(|| FissionError::Unsupported("sprite sheet is too wide".into()))?;
    let mut rgba = vec![0u8; total_width as usize * canvas.height as usize * 4];
    for (i, frame) in frames.iter().enumerate() {
        canvas.blit(
            frame,
            &mut rgba,
            total_width as usize,
            i * canvas.width as usize,
        );
    }
    let mut buf = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut buf);
    image::ImageEncoder::write_image(
        encoder,
        &rgba,
        total_width,
        canvas.height,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| FissionError::Decompression(format!("PNG encode failed: {e}")))?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::{
        encode_animation_gif, encode_sprite_sheet_png, sanitize_file_stem, sound_export_name,
        write_file_atomic,
    };
    use crate::assets::DecodedImage;

    fn solid_frame(w: u32, h: u32, hx: i16, hy: i16, color: [u8; 4]) -> DecodedImage {
        DecodedImage {
            handle: 0,
            width: w,
            height: h,
            hotspot_x: hx,
            hotspot_y: hy,
            action_x: 0,
            action_y: 0,
            rgba: color.repeat((w * h) as usize),
        }
    }

    #[test]
    fn encodes_hotspot_aligned_gif_and_sprite_sheet() {
        let frames = [
            solid_frame(2, 2, 0, 0, [255, 0, 0, 255]),
            solid_frame(2, 2, 1, 1, [0, 255, 0, 255]),
        ];
        // Union spans [-1..2] x [-1..2] => 3x3 canvas per frame.
        let gif = encode_animation_gif(&frames, 50, 0, 60.0).unwrap();
        assert!(gif.starts_with(b"GIF89a"));

        let sheet = encode_sprite_sheet_png(&frames).unwrap();
        assert!(sheet.starts_with(&[0x89, b'P', b'N', b'G']));
        // IHDR width = 3 * 2 = 6, height = 3.
        assert_eq!(u32::from_be_bytes(sheet[16..20].try_into().unwrap()), 6);
        assert_eq!(u32::from_be_bytes(sheet[20..24].try_into().unwrap()), 3);
    }

    #[test]
    fn exported_names_cannot_leave_the_folder() {
        assert_eq!(sanitize_file_stem("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(sanitize_file_stem("  a:b\n "), "a_b");
        assert_eq!(sanitize_file_stem("..."), "unnamed");
        assert_eq!(sound_export_name(7, "../hit?", "wav"), "0007__hit_.wav");
    }

    #[test]
    fn atomic_write_guards_protected_inputs_and_respects_noclobber() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("game.exe");
        fs::write(&input, b"game").unwrap();

        assert!(write_file_atomic(&input, b"nope", &[&input], true).is_err());
        assert_eq!(fs::read(&input).unwrap(), b"game");

        let out = dir.path().join("nested").join("out.bin");
        write_file_atomic(&out, b"first", &[&input], false).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"first");
        assert!(write_file_atomic(&out, b"second", &[&input], false).is_err());
        assert_eq!(fs::read(&out).unwrap(), b"first");
        write_file_atomic(&out, b"second", &[&input], true).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"second");
    }

    #[test]
    fn bare_relative_parent_resolves_to_dot() {
        let bare = Path::new("out.mfa");
        let parent = bare
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        assert_eq!(parent, Path::new("."));
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_honors_replace_flag() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("link.mfa");
        std::os::unix::fs::symlink("missing.mfa", &link).unwrap();

        assert!(write_file_atomic(&link, b"data", &[], false).is_err());
        assert!(link.is_symlink());

        write_file_atomic(&link, b"data", &[], true).unwrap();
        assert_eq!(fs::read(&link).unwrap(), b"data");
    }
}
