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

/// Structural diff between an original author `.mfa` and a reconstructed `.mfa` from its compiled
/// game:
///
/// `FISSION_ORIG_MFA=/abs/orig.mfa FISSION_GAME=/abs/game.exe cargo test -p fission-mfa --release compare_original_and_rebuilt -- --ignored --nocapture`
#[test]
#[ignore = "needs FISSION_ORIG_MFA and FISSION_GAME"]
fn compare_original_and_rebuilt() {
    let orig_path = std::env::var_os("FISSION_ORIG_MFA").expect("FISSION_ORIG_MFA");
    let game_path = std::env::var_os("FISSION_GAME").expect("FISSION_GAME");
    let orig = Mfa::open(&orig_path).expect("open orig mfa");
    let project = Project::open(&game_path).expect("open compiled game");
    let rebuilt = reconstruct(&project).expect("reconstruct mfa").mfa;

    assert_eq!(orig.header.format_version, rebuilt.header.format_version);
    assert_eq!(orig.header.product_version, rebuilt.header.product_version);
    assert_eq!(orig.header.build, rebuilt.header.build);
    assert_eq!(orig.fonts, rebuilt.fonts);
    assert_eq!(orig.sounds.len(), rebuilt.sounds.len());
    assert_eq!(orig.frames.len(), rebuilt.frames.len());

    let o_img: BTreeMap<u32, _> = orig.images.images.iter().map(|i| (i.handle, i)).collect();
    let r_img: BTreeMap<u32, _> = rebuilt
        .images
        .images
        .iter()
        .map(|i| (i.handle, i))
        .collect();
    let hdr_diffs = o_img
        .iter()
        .filter(|(h, a)| r_img.get(h).is_some_and(|b| a.header != b.header))
        .count();
    let aa_diffs: usize = orig
        .frames
        .iter()
        .zip(&rebuilt.frames)
        .filter_map(|(a, b)| Some((a.frame()?, b.frame()?)))
        .map(|(fo, fr)| {
            fo.objects
                .iter()
                .filter(|o| {
                    fr.objects
                        .iter()
                        .find(|r| r.object_type == o.object_type && r.name == o.name)
                        .is_some_and(|r| r.anti_aliasing != o.anti_aliasing)
                })
                .count()
        })
        .sum();
    eprintln!(
        "images: orig={}, rebuilt={}, hdr_diffs={hdr_diffs}; aa_diffs={aa_diffs}",
        orig.images.images.len(),
        rebuilt.images.images.len(),
    );
    assert_eq!(hdr_diffs, 0, "image headers should match original MFA");
}
