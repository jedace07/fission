// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Turns a compiled game into a project.
//!
//! What goes where was worked out by comparing projects with the games built from them. Compiling a
//! project loses information, so the result can't be the original project. Everything that is known
//! to be missing or changed is listed in [`Reconstruction::notes`].

mod banks;
mod events;
mod frames;
mod objects;
mod settings;

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use fission_core::Project;
use fission_core::assets::DecodedImage;
use fission_core::ast::ShaderAlias;
use fission_core::chunks::chunk_id;
use fission_core::error::{FissionError, Result};
use fission_core::export::write_file_atomic;
use fission_core::parse::objects::{RawObject, read_objects};
use fission_core::reader::ByteReader;

use crate::codec::Text;
use crate::object::Object;
use crate::{FrameEntry, Mfa};
use banks::Icons;
use frames::{FrameConverter, frame_chunks, used_objects};
use objects::ObjectConverter;

/// Unique reconstruction notes in the order they were recorded.
#[derive(Default)]
pub(super) struct Notes(Vec<String>);

impl Notes {
    pub(super) fn add(&mut self, note: &str) {
        if !self.0.iter().any(|existing| existing == note) {
            self.0.push(note.to_owned());
        }
    }

    pub(super) fn into_vec(self) -> Vec<String> {
        self.0
    }
}

pub(super) fn missing(what: &str) -> FissionError {
    FissionError::NotFound(what.to_owned())
}

#[derive(Debug)]
pub struct Reconstruction {
    pub mfa: Mfa,
    /// What was lost or changed, as sentences without a period.
    pub notes: Vec<String>,
}

/// Saves a rebuilt project, replacing an existing destination after confirmation.
pub fn reconstruct_to_file(project: &Project, output: &Path) -> Result<Vec<String>> {
    save(project, output, true)
}

/// Saves a rebuilt project only if the destination is still free at the end of the build.
pub fn reconstruct_to_new_file(project: &Project, output: &Path) -> Result<Vec<String>> {
    save(project, output, false)
}

fn save(project: &Project, output: &Path, replace: bool) -> Result<Vec<String>> {
    let protected = project.protected_paths();
    // Fail fast before doing the reconstruction work if the destination is a protected input.
    if output.try_exists()? {
        let target = output.canonicalize()?;
        for input in protected {
            if let Ok(input_path) = input.canonicalize()
                && target == input_path
            {
                return Err(FissionError::Unsupported(
                    "the output can't replace the game or its data file".into(),
                ));
            }
        }
    }
    let Reconstruction { mfa, notes } = reconstruct(project)?;
    let bytes = mfa.to_bytes();
    if u32::try_from(bytes.len()).is_err() {
        return Err(FissionError::Unsupported(
            "the project would be larger than 4 GiB".into(),
        ));
    }
    write_file_atomic(output, &bytes, &protected, replace)?;
    Ok(notes)
}

/// Builds a project that has the contents of a compiled game.
pub fn reconstruct(project: &Project) -> Result<Reconstruction> {
    let package = project.package();
    if !package.context().unicode {
        return Err(FissionError::Unsupported(
            "games made with the non-Unicode version of Fusion".into(),
        ));
    }
    let mut notes = Notes::default();
    for note in ALWAYS_LOST {
        notes.add(note);
    }

    let mut icons = Icons::default();
    let mut settings = settings::settings(project, &mut notes)?;
    settings.application_icons = application_icons(project, &mut icons)?;

    let raw_objects = read_objects(package)?;
    let objects = convert_objects(project, &raw_objects, &mut icons, &mut notes);
    let sounds = banks::sounds(project, &mut notes);

    let mut stamps = HashMap::new();
    for frame in project.frames() {
        let color = frame.background_color;
        if let Entry::Vacant(stamp) = stamps.entry(color) {
            stamp.insert(icons.add_solid(64, 48, color)?);
        }
    }

    let converter = FrameConverter {
        project,
        objects: &objects,
        type_names: &type_names(&raw_objects),
        sounds: &sounds.iter().map(|s| (s.handle as u16, s.name())).collect(),
        stamps: &stamps,
    };
    let chunks = frame_chunks(project);
    let first = chunks
        .first()
        .ok_or_else(|| missing("the game has no frames"))?;
    let palette = frames::palette(project, &package.read_chunk(first)?)?;
    let frames: Vec<_> = project
        .frames()
        .iter()
        .zip(chunks)
        .map(|(frame, chunk)| converter.convert(frame, &package.read_chunk(chunk)?, &mut notes))
        .collect::<Result<_>>()?;
    let unused = objects.len().saturating_sub(used_objects(&frames).len());
    if unused > 0 {
        notes.add(&format!(
            "objects that no frame uses were left out ({unused}), since projects store objects in \
             frames"
        ));
    }
    if has_music(project)? {
        notes.add("music was left out, because the way games store it is not known");
    }
    list_requirements(project, &mut notes);

    Ok(Reconstruction {
        mfa: Mfa {
            header: settings::header(project)?,
            fonts: banks::fonts(project)?,
            sounds,
            music: Vec::new(),
            images: banks::images(project, &palette, &mut notes),
            icons: icons.into_bank(&palette),
            settings,
            frames: frames
                .into_iter()
                .map(|frame| FrameEntry::Frame(Box::new(frame)))
                .collect(),
            options: settings::options(project),
        },
        notes: notes.into_vec(),
    })
}

const ALWAYS_LOST: [&str; 5] = [
    "names of Alterable Values, Strings, and Flags, comments, folders, and debugger output are not \
     in the game",
    "global events and behaviors were compiled into the events of the frames and stay there",
    "company, version, and description are not in the game's data",
    "some window and frame settings have default values, because the way projects store them is not \
     known. Check the properties of the application and of each frame",
    "the pictures of frames in the storyboard only show the background color",
];

/// Names the files that a project uses but does not contain.
fn list_requirements(project: &Project, notes: &mut Notes) {
    let mut list = |label: &str, names: Vec<String>| {
        if !names.is_empty() {
            notes.add(&format!("{label}: {}", names.join(", ")));
        }
    };
    list(
        "the editor needs these extensions",
        project
            .extensions()
            .iter()
            .map(fission_core::ast::ExtensionInfo::module_name)
            .collect(),
    );
    list(
        "the editor needs these shaders",
        project
            .shaders()
            .iter()
            .filter(|s| !s.name.is_empty())
            .map(|s| s.name.clone())
            .collect(),
    );
    let mut matched = Vec::new();
    let mut generated = Vec::new();
    let mut compiled_only = Vec::new();
    for shader in project.shaders() {
        match &shader.alias {
            Some(ShaderAlias::Matched(name)) => matched.push((*name).to_owned()),
            Some(ShaderAlias::Generated(name)) => {
                if shader.source.is_none() {
                    compiled_only.push(name.clone());
                }
                generated.push(name.clone());
            }
            None => {}
        }
    }
    list(
        "these shader names were inferred from identical code. Check them in the editor",
        matched,
    );
    list(
        "these shaders lost their names. Supply the effects and their editor definitions under these replacement names",
        generated,
    );
    list(
        "the game only contains compiled code for these shaders. There is no source to export",
        compiled_only,
    );
}

fn has_music(project: &Project) -> Result<bool> {
    let bank = project.package().read_chunk_by_id(chunk_id::MUSIC_BANK)?;
    let count = bank.and_then(|b| ByteReader::new(&b).read_u32().ok());
    Ok(count.is_some_and(|count| count > 0))
}

fn convert_objects(
    project: &Project,
    raw_objects: &[RawObject],
    icons: &mut Icons,
    notes: &mut Notes,
) -> BTreeMap<u16, Object> {
    let mut converter = ObjectConverter {
        project,
        icons,
        notes,
    };
    let mut objects = BTreeMap::new();
    for raw in raw_objects {
        match converter.convert(raw) {
            Ok(Some(object)) => {
                objects.insert(raw.handle, object);
            }
            Ok(None) => {}
            Err(e) => converter.notes.add(&format!(
                "the object {:?} was left out because it could not be read: {e}",
                raw.display_name()
            )),
        }
    }
    objects
}

/// What the event editor calls each object type. For extensions, the name is a tag of four
/// characters that their objects have in the game.
fn type_names(objects: &[RawObject]) -> HashMap<i16, Text> {
    const TAG: usize = 0x2E;
    let built_in = [
        (2, "Sprite"),
        (3, "Text"),
        (5, "Score"),
        (6, "Lives"),
        (7, "Counter"),
    ];
    let mut names: HashMap<i16, Text> = built_in
        .into_iter()
        .map(|(object_type, name)| (object_type, name.into()))
        .collect();
    for object in objects.iter().filter(|o| o.object_type >= 32) {
        if let Some(tag) = object.common.get(TAG..TAG + 4) {
            let tag: Vec<u16> = tag.iter().map(|&b| b.into()).collect();
            names.entry(object.object_type).or_insert(Text::Wide(tag));
        }
    }
    names
}

/// Adds the application's icon in the sizes and color depths that the editor wants.
fn application_icons(project: &Project, icons: &mut Icons) -> Result<Vec<u32>> {
    const SIZES: [u32; 3] = [48, 32, 16];
    const COLOR_DEPTHS: usize = 3;
    let icon = project
        .package()
        .read_chunk_by_id(chunk_id::APP_ICON)?
        .and_then(|data| decode_app_icon(&data).ok());
    let handles = SIZES
        .iter()
        .map(|&size| match &icon {
            Some(icon) => icons.add_scaled(icon, size),
            None => icons.add_solid(size, size, 0x0080_8080),
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(handles.repeat(COLOR_DEPTHS))
}

/// Decodes the icon in the game's data: a bitmap header, 256 colors, 16 by 16 pixels from the
/// bottom up, and a mask with a bit for every invisible pixel.
fn decode_app_icon(data: &[u8]) -> Result<DecodedImage> {
    const SIZE: usize = 16;
    let mut r = ByteReader::new(data);
    let header_size = r.read_u32()?;
    let width = r.read_i32()?;
    let height = r.read_i32()?;
    let _planes = r.read_u16()?;
    let bpp = r.read_u16()?;
    if header_size < 40 || width != SIZE as i32 || !matches!(height, 16 | 32) || bpp != 8 {
        return Err(FissionError::Unsupported(
            "unexpected application icon bitmap format".into(),
        ));
    }
    r.seek(header_size as usize)?;
    let colors = r.read_bytes(1024)?;
    let pixels = r.read_bytes(SIZE * SIZE)?;
    let mask = r.read_bytes(SIZE * 2).unwrap_or(&[0; SIZE * 2]);
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in (0..SIZE).rev() {
        for x in 0..SIZE {
            let [b, g, r] = [0, 1, 2].map(|i| colors[usize::from(pixels[y * SIZE + x]) * 4 + i]);
            let hidden = mask[y * 2 + x / 8] >> (7 - x % 8) & 1 != 0;
            rgba.extend_from_slice(&[r, g, b, if hidden { 0 } else { 255 }]);
        }
    }
    Ok(DecodedImage {
        handle: 0,
        width: SIZE as u32,
        height: SIZE as u32,
        hotspot_x: 0,
        hotspot_y: 0,
        action_x: 0,
        action_y: 0,
        rgba,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod save_tests {
    use fission_core::export::write_file_atomic;
    use std::fs;

    #[test]
    fn output_created_during_reconstruction_survives() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("new.mfa");
        fs::write(&output, b"another writer").unwrap();
        assert!(write_file_atomic(&output, b"rebuilt", &[], false).is_err());
        assert_eq!(fs::read(&output).unwrap(), b"another writer");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        write_file_atomic(&output, b"rebuilt", &[], true).unwrap();
        assert_eq!(fs::read(output).unwrap(), b"rebuilt");
    }

    #[cfg(unix)]
    #[test]
    fn new_file_preserves_dangling_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("link.mfa");
        std::os::unix::fs::symlink("missing.mfa", &link).unwrap();
        assert!(write_file_atomic(&link, b"rebuilt", &[], false).is_err());
        assert!(link.is_symlink());
    }
}
