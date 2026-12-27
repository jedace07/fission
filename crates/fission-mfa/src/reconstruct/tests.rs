// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::*;

#[test]
fn application_icons_are_stored_upside_down_with_a_mask() {
    let mut data = vec![0; 40];
    data[0..4].copy_from_slice(&40u32.to_le_bytes());
    data[4..8].copy_from_slice(&16i32.to_le_bytes());
    data[8..12].copy_from_slice(&32i32.to_le_bytes());
    data[12..14].copy_from_slice(&1u16.to_le_bytes());
    data[14..16].copy_from_slice(&8u16.to_le_bytes());
    let mut colors = vec![0; 1024];
    colors[4..8].copy_from_slice(&[10, 20, 30, 0]);
    data.extend(colors);
    let mut pixels = vec![0; 256];
    pixels[0] = 1;
    data.extend(pixels);
    let mut mask = vec![0; 32];
    mask[31] = 1;
    data.extend(mask);

    let icon = decode_app_icon(&data).unwrap();

    let pixel = |x: usize, y: usize| &icon.rgba[(y * 16 + x) * 4..][..4];
    assert_eq!(pixel(0, 15), [30, 20, 10, 255]);
    assert_eq!(pixel(15, 0), [0, 0, 0, 0]);
    assert_eq!(pixel(1, 0), [0, 0, 0, 255]);
}

#[test]
fn extension_types_are_named_by_their_tag() {
    let mut common = vec![0; 0x2E];
    common.extend(b"INI5");
    let object = RawObject {
        object_type: 33,
        common,
        ..RawObject::default()
    };
    let names = type_names(&[object]);
    assert_eq!(names[&33].to_string(), "INI5");
    assert_eq!(names[&2].to_string(), "Sprite");
}
