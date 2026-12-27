// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Converts the application's settings.

use fission_core::Project;
use fission_core::ast::ScalarValue;
use fission_core::chunks::chunk_id;
use fission_core::error::Result;
use fission_core::reader::ByteReader;

use super::objects::extension_display_name;
use super::{Notes, missing};
use crate::codec::{Binary, Blob, OptionEntry, Options, Text};
use crate::object::{Variable, VariableValue};
use crate::{Extension, Header, PlayerControls, Settings};

/// `product_version` of projects made with Fusion 2.5 and 2.5+.
const PRODUCTS: [u32; 2] = [2, 3];

pub(super) fn header(project: &Project) -> Result<Header> {
    /// Format that every editor since 2.5 has written.
    const FORMAT: u32 = 6;
    const ENGLISH: u32 = 0x0409;
    let package = project.package();
    let summary = project.summary();
    let language = package
        .read_chunk_by_id(chunk_id::APP_LANGUAGE)?
        .and_then(|b| ByteReader::new(&b).read_u32().ok());
    Ok(Header {
        format_version: FORMAT,
        product_version: PRODUCTS[usize::from(summary.plus)],
        build: package.context().product_build,
        language: language.unwrap_or(ENGLISH),
        name: optional(summary.app_name.as_deref()),
        description: Text::default(),
        path: optional(summary.editor_filename.as_deref()),
        thumbnail: thumbnail(project.frames().first().map_or(0, |f| f.background_color)),
    })
}

fn optional(text: Option<&str>) -> Text {
    text.unwrap_or_default().into()
}

/// Unpacked Fusion 2.5+ builds record the `.dat` path in `TARGET_FILE`; projects build an `.exe`.
fn build_file(target: Option<&str>) -> Text {
    let Some(target) = target else {
        return Text::default();
    };
    if let Some(stem) = target
        .len()
        .checked_sub(4)
        .filter(|&n| target.is_char_boundary(n) && target[n..].eq_ignore_ascii_case(".dat"))
        .map(|n| &target[..n])
    {
        format!("{stem}.exe").as_str().into()
    } else {
        target.into()
    }
}

/// A 16-bit bitmap of 64 by 48 pixels in the first frame's background color.
fn thumbnail(color: u32) -> Blob {
    const PIXELS: u32 = 64 * 48;
    const BIT_FIELDS: u32 = 3;
    let [r, g, b, _] = color.to_le_bytes();
    let pixel = u16::from(r >> 3) << 11 | u16::from(g >> 2) << 5 | u16::from(b >> 3);
    let mut data = Vec::new();
    [40u32, 64, 48].write(&mut data);
    [1u16, 16].write(&mut data);
    [BIT_FIELDS, PIXELS * 2, 0, 0, 0, 0].write(&mut data);
    [0xF800u32, 0x07E0, 0x001F].write(&mut data);
    for _ in 0..PIXELS {
        pixel.write(&mut data);
    }
    Blob(data)
}

/// Settings other than the application icons.
pub(super) fn settings(project: &Project, notes: &mut Notes) -> Result<Settings> {
    let package = project.package();
    let summary = project.summary();
    let app = project
        .app_header()
        .ok_or_else(|| missing("the game has no application header"))?;
    let string = |id| -> Result<Text> {
        let data = package.read_chunk_by_id(id)?;
        let text = data.and_then(|b| ByteReader::new(&b).read_cstr(true).ok());
        Ok(optional(text.as_deref()))
    };
    let (display_flags, graphic_flags) = window_flags(project);
    if !project.binary_files().is_empty() {
        notes.add(
            "embedded files are only listed. The editor looks for them where they were on the \
             author's computer",
        );
    }
    Ok(Settings {
        name: optional(summary.app_name.as_deref()),
        author: optional(summary.author.as_deref()),
        copyright: optional(summary.copyright.as_deref()),
        width: app.window_width.into(),
        height: app.window_height.into(),
        border_color: app.border_color,
        display_flags,
        graphic_flags,
        menu_images: vec![NO_MENU_IMAGE],
        help_file: string(chunk_id::HELP_FILE)?,
        initial_score: app.initial_score,
        initial_lives: app.initial_lives,
        frame_rate: app.frame_rate as u32,
        build_file: build_file(summary.target_filename.as_deref()),
        // The text of the About box.
        unknown_text4: string(chunk_id::ABOUT)?,
        binary_files: project
            .binary_files()
            .iter()
            .map(|file| file.name.as_str().into())
            .collect(),
        players: players(app),
        menu: Blob(
            package
                .read_chunk_by_id(chunk_id::MENU_BAR)?
                .unwrap_or_default()
                .into_owned(),
        ),
        global_values: project
            .global_values()
            .iter()
            .map(|global| Variable {
                name: optional(global.name.as_deref()),
                value: VariableValue::Int(match global.value {
                    ScalarValue::Int(value) => value,
                    ScalarValue::Double(value) => {
                        if value.fract() != 0.0 {
                            notes.add(
                                "global values that start with a fraction were rounded, because \
                                 the way projects store them is not known",
                            );
                        }
                        value.round() as i32
                    }
                }),
            })
            .collect(),
        global_strings: project
            .global_strings()
            .iter()
            .map(|global| Variable {
                name: optional(global.name.as_deref()),
                value: VariableValue::Text(global.value.as_str().into()),
            })
            .collect(),
        graphic_mode: app.graphic_mode.into(),
        extensions: project
            .extensions()
            .iter()
            .map(|extension| Extension {
                handle: extension.handle as u32,
                file: extension.module_name().as_str().into(),
                name: extension_display_name(project, extension).into(),
                magic: extension.magic_number as u32,
                sub_type: extension.sub_type.as_str().into(),
                reserved: 1,
            })
            .collect(),
        ..Settings::default()
    })
}

/// The entry that every project has, also those without menu images.
const NO_MENU_IMAGE: [u32; 2] = [0xFFFE, 0];

/// The display and graphic flags. Only the bits that are known from comparing projects with their
/// games depend on the game.
fn window_flags(project: &Project) -> (u32, u32) {
    const DISPLAY: u32 = 0x30;
    const GRAPHIC: u32 = 0x0021_4880;
    let Some(app) = project.app_header() else {
        return (DISPLAY, GRAPHIC);
    };
    let bit = |set: bool, flag: u32| if set { flag } else { 0 };
    let display = DISPLAY
        | bit(app.flags & 0x0010 != 0, 0x02)
        | bit(app.flags & 0x0100 != 0, 0x40)
        | bit(app.flags & 0x0080 == 0, 0x80)
        | bit(app.new_flags & 0x0020 != 0, 0x0200);
    let options = project.extended_header().map_or(0, |[options, ..]| options);
    let graphic = GRAPHIC
        | bit(app.flags & 0x0400 != 0, 0x01)
        | bit(app.flags & 0x0008 != 0, 0x02)
        | bit(options & 0x0800_0000 != 0, 0x0040_0000)
        | bit(app.other_flags & 0x8000 != 0, 0x1000_0000)
        | bit(project.summary().plus, 0x2000_0000);
    (display, graphic)
}

/// Settings that the project stores after its frames.
pub(super) fn options(project: &Project) -> Options {
    /// Set by the compiler.
    const GAME_ONLY: u32 = 0x0280;
    let entry = project
        .extended_header()
        .map(|[_, _, options]| OptionEntry {
            id: 0x30,
            data: Blob((options & !GAME_ONLY).to_le_bytes().to_vec()),
        });
    Options(entry.into_iter().collect())
}

/// The keys of the four players, read from `AppHeader`.
fn players(app: &fission_core::ast::AppHeader) -> Vec<PlayerControls> {
    const PROJECT_KEYS: usize = 16;
    app.player_controls
        .iter()
        .map(|control| {
            let mut keys: Vec<_> = control.keys.map(u32::from).into();
            keys.resize(PROJECT_KEYS, 0);
            PlayerControls {
                control_type: control.control_type.into(),
                keys,
            }
        })
        .collect()
}
