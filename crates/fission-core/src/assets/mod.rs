// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Asset bank indexing and lazy decoding for images, sounds, and fonts.

mod fonts;
mod images;
mod sounds;

use crate::chunks::ParseContext;

pub use fonts::{FontEntry, parse_font_bank};
pub use images::{
    DecodedImage, ImageEntry, ImageHeader, ImageStorageKind, StoredImage, decode_project_image,
    index_image_bank, read_image,
};
pub use sounds::{
    DecodedSound, SoundEntry, decode_sound, detect_audio_extension, index_sound_bank,
};

/// Converts a handle stored in a bank to the one objects and events refer to it by.
///
/// From build 284 on, bank handles count from one while references count from zero.
#[must_use]
pub const fn reference_handle(bank_handle: u32, ctx: &ParseContext) -> u32 {
    if ctx.product_build >= 284 {
        bank_handle.wrapping_sub(1)
    } else {
        bank_handle
    }
}
