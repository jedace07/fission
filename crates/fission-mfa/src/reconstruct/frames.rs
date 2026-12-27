// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Converts frames.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use fission_core::Project;
use fission_core::ast::{Frame as GameFrame, FrameInstance};
use fission_core::chunks::{ChunkEntry, ParseContext, chunk_id, decode_chunk_payload, scan_chunks};
use fission_core::error::Result;
use fission_core::reader::ByteReader;

use super::Notes;
use super::events::{Lookup, convert};
use super::objects::{transition, write_shader};
use crate::codec::{Binary, Blob, OptionEntry, Options, Text};
use crate::frame::{Folder, Frame, Instance, Layer};
use crate::object::{Object, Transition};

/// Lazily-decoded sub-chunks of a frame, indexed by chunk ID without decompressing unused ones.
struct Chunks<'a> {
    frame: &'a [u8],
    ctx: &'a ParseContext,
    entries: HashMap<u16, ChunkEntry>,
}

impl<'a> Chunks<'a> {
    fn scan(project: &'a Project, frame: &'a [u8]) -> Result<Self> {
        let entries = scan_chunks(frame, 0)?
            .into_iter()
            .filter(|c| c.id != chunk_id::LAST)
            .map(|c| (c.id, c))
            .collect();
        Ok(Self {
            frame,
            ctx: project.package().context(),
            entries,
        })
    }

    fn get(&self, id: u16) -> Result<Option<Cow<'a, [u8]>>> {
        let Some(entry) = self.entries.get(&id) else {
            return Ok(None);
        };
        Ok(Some(decode_chunk_payload(self.frame, entry, self.ctx)?))
    }

    fn transition(&self, id: u16) -> Result<Option<Transition>> {
        self.get(id)?.as_deref().map(transition).transpose()
    }

    /// Copies a chunk that has the same content in projects.
    fn copy(&self, id: u16, default: &[u8]) -> Result<Vec<u8>> {
        Ok(self
            .get(id)?
            .map_or_else(|| default.to_vec(), Cow::into_owned))
    }

    fn palette(&self) -> Result<Vec<u32>> {
        let Some(data) = self.get(chunk_id::FRAME_PALETTE)? else {
            return Ok(vec![0; 256]);
        };
        let mut r = ByteReader::new(&data);
        r.skip(4)?; // version, number of colors
        (0..256).map(|_| r.read_u32()).collect()
    }
}

/// The color table of a frame.
pub(super) fn palette(project: &Project, frame: &[u8]) -> Result<Vec<u32>> {
    Chunks::scan(project, frame)?.palette()
}

pub(super) struct FrameConverter<'a> {
    pub(super) project: &'a Project,
    pub(super) objects: &'a BTreeMap<u16, Object>,
    /// What the event editor calls each object type.
    pub(super) type_names: &'a HashMap<i16, Text>,
    pub(super) sounds: &'a HashMap<u16, String>,
    /// Icon with the picture of a frame, by background color.
    pub(super) stamps: &'a HashMap<u32, u32>,
}

impl FrameConverter<'_> {
    pub(super) fn convert(
        &self,
        frame: &GameFrame,
        data: &[u8],
        notes: &mut Notes,
    ) -> Result<Frame> {
        /// Flags of a new frame. How the settings of a frame are stored is not known.
        const FLAGS: u32 = 0x0104;
        let chunks = Chunks::scan(self.project, data)?;
        let first_free = self.objects.keys().last().map_or(0, |handle| handle + 1);
        let events_chunk = chunks.get(chunk_id::FRAME_EVENTS)?;
        let events = convert(
            events_chunk.as_deref().unwrap_or_default(),
            self.project.package().context(),
            self,
            first_free,
            notes,
        )?;

        let mut used = events.objects;
        let present_objects: HashSet<u16> = frame.instances.iter().map(|i| i.object_info).collect();
        let instances: Vec<_> = frame
            .instances
            .iter()
            .filter(|i| self.objects.contains_key(&i.object_info))
            .map(|i| {
                used.insert(i.object_info);
                let (parent_type, parent) = parent(i, &present_objects, &events.created_at);
                used.extend(parent);
                Instance {
                    x: i.x,
                    y: i.y,
                    layer: i.layer as u32,
                    handle: i.handle.into(),
                    flags: if parent_type == PLACED { 0 } else { CREATED },
                    parent_type,
                    object: i.object_info.into(),
                    parent: parent.map_or(-1, i32::from),
                }
            })
            .collect();
        if instances.len() != frame.instances.len() {
            notes.add("some frames contain instances of objects that were left out");
        }

        let objects: Vec<_> = used
            .iter()
            .filter_map(|handle| self.objects.get(handle))
            .cloned()
            .collect();
        Ok(Frame {
            handle: frame.handle.into(),
            name: frame.name.as_str().into(),
            width: frame.width,
            height: frame.height,
            background_color: frame.background_color,
            flags: FLAGS,
            max_objects: events.max_objects.into(),
            password: Text::default(),
            demo: Text::default(),
            view_position: [frame.width / 2, frame.height / 2],
            palette: chunks.palette()?,
            stamp_handle: self
                .stamps
                .get(&frame.background_color)
                .copied()
                .unwrap_or_default(),
            active_layer: 0,
            layers: frame
                .layers
                .iter()
                .map(|layer| Layer {
                    name: layer.name.as_str().into(),
                    flags: layer_flags(layer.flags),
                    x_coefficient: layer.x_coeff,
                    y_coefficient: layer.y_coeff,
                })
                .collect(),
            fade_in: chunks.transition(chunk_id::FRAME_TRANSITION_IN)?,
            fade_out: chunks.transition(chunk_id::FRAME_TRANSITION_OUT)?,
            folders: objects.iter().map(|o| Folder::Object(o.handle)).collect(),
            objects,
            instances,
            events: events.sheet,
            options: self.options(frame, &chunks, notes)?,
        })
    }

    fn options(
        &self,
        frame: &GameFrame,
        chunks: &Chunks<'_>,
        notes: &mut Notes,
    ) -> Result<Options> {
        const DEFAULT_MOVEMENT_TIMER: u32 = 60;
        let layer_effects_chunk = chunks.get(chunk_id::FRAME_LAYER_EFFECTS)?;
        let mut layer_effects = Vec::new();
        for index in 0..frame.layers.len() {
            self.layer_effect(
                layer_effects_chunk.as_deref(),
                index,
                notes,
                &mut layer_effects,
            )?;
        }
        let frame_effects_chunk = chunks.get(chunk_id::FRAME_EFFECTS)?;
        let mut frame_effect = Vec::new();
        self.frame_effect(frame_effects_chunk.as_deref(), notes, &mut frame_effect)?;

        let mut rect = Vec::new();
        [0, 0, frame.width, frame.height].write(&mut rect);
        let entries = [
            (0x21, chunks.copy(chunk_id::FRAME_RECT, &rect)?),
            (0x23, vec![0xFF; 4]),
            (0x25, layer_effects),
            (0x28, frame_effect),
            (0x26, vec![0, 0, 0, 0, 0xF4, 1, 0, 0]),
            (
                0x27,
                chunks.copy(
                    chunk_id::FRAME_MOVE_TIMER,
                    &DEFAULT_MOVEMENT_TIMER.to_le_bytes(),
                )?,
            ),
            (0x2A, vec![0; 4]),
            (0x2B, vec![0; 4]),
            (0x2C, vec![0; 4]),
            (0x2E, vec![0; 4]),
            (0x2F, vec![0; 4]),
            (0x30, vec![0; 4]),
        ];
        let entries = entries.map(|(id, data)| OptionEntry {
            id,
            data: Blob(data),
        });
        Ok(Options(entries.into()))
    }

    /// Effects of layers: ink effect, blend color, shader, and the number and offset of the
    /// shader's parameters.
    fn layer_effect(
        &self,
        effects: Option<&[u8]>,
        index: usize,
        notes: &mut Notes,
        out: &mut Vec<u8>,
    ) -> Result<()> {
        const RECORD: usize = 20;
        let Some(effects) = effects.filter(|e| e.len() >= (index + 1) * RECORD) else {
            write_no_effect(out);
            return Ok(());
        };
        let mut r = ByteReader::new(effects);
        r.seek(index * RECORD)?;
        let header = EffectHeader::read(&mut r)?;
        let offset = r.read_u32()? as usize;
        if header.parameters > 0 {
            r.seek(offset)?;
        }
        header.write(self.project, &mut r, notes, out)
    }

    /// Effect of the frame: ink effect, blend color, shader, and the shader's parameters.
    fn frame_effect(
        &self,
        effect: Option<&[u8]>,
        notes: &mut Notes,
        out: &mut Vec<u8>,
    ) -> Result<()> {
        let Some(effect) = effect else {
            write_no_effect(out);
            return Ok(());
        };
        let mut r = ByteReader::new(effect);
        EffectHeader::read(&mut r)?.write(self.project, &mut r, notes, out)
    }
}

/// Parent type of the instances that are part of the frame.
const PLACED: u32 = 0;
/// Parent type of the instances that events create at a position in the frame.
const RELATIVE_TO_FRAME: u32 = 1;
/// Parent type of the instances that events create next to another object.
const RELATIVE_TO_OBJECT: u32 = 2;
/// Flag of the instances that events create.
const CREATED: u32 = 0x08;

/// How an instance is placed, and the object it is relative to.
///
/// Games often have object 0 as the parent instead of the right one. The event that creates the
/// instance is more reliable then.
fn parent(
    instance: &FrameInstance,
    present_objects: &HashSet<u16>,
    created_at: &BTreeMap<u16, u16>,
) -> (u32, Option<u16>) {
    if instance.parent_type != RELATIVE_TO_OBJECT as i16 {
        return (instance.parent_type as u32, None);
    }
    let stored = instance.instance_value as u16;
    let parent = match created_at.get(&instance.handle) {
        Some(&parent) if stored == 0 => Some(parent),
        _ => Some(stored),
    };
    let parent = parent.filter(|p| present_objects.contains(p));
    match parent {
        Some(_) => (RELATIVE_TO_OBJECT, parent),
        None => (RELATIVE_TO_FRAME, None),
    }
}

struct EffectHeader {
    ink_effect: u32,
    blend_color: u32,
    shader: i32,
    parameters: u32,
}

impl EffectHeader {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        Ok(Self {
            ink_effect: r.read_u32()?,
            blend_color: r.read_u32()?,
            shader: r.read_i32()?,
            parameters: r.read_u32()?,
        })
    }

    /// Writes the effect with the parameters that `r` is at.
    fn write(
        &self,
        project: &Project,
        r: &mut ByteReader<'_>,
        notes: &mut Notes,
        out: &mut Vec<u8>,
    ) -> Result<()> {
        [self.ink_effect & 0x0FFF, self.blend_color].write(out);
        let size = (self.parameters as usize).saturating_mul(4);
        let (parameters, _) = r.read_bytes(size)?.as_chunks::<4>();
        let shader = (self.shader >= 0).then_some((self.shader, parameters));
        write_shader(project.shaders(), shader, notes, out);
        Ok(())
    }
}

fn write_no_effect(out: &mut Vec<u8>) {
    [0, u32::MAX, 0].write(out);
}

/// Layer flags of the editor. Its first flag shows the layer while editing.
fn layer_flags(game: u32) -> u32 {
    const WRAP: u32 = 0x60;
    const PAIRS: [(u32, u32); 3] = [(0x10, 0x01), (0x0002_0000, 0x08), (0x04, 0x10)];
    let translated = PAIRS.iter().filter(|(flag, _)| game & flag != 0);
    translated.fold(game & WRAP, |flags, (_, flag)| flags | flag)
}

impl Lookup for FrameConverter<'_> {
    fn object(&self, handle: u16) -> Option<(String, i16)> {
        let object = self.objects.get(&handle)?;
        Some((object.name.to_string(), object.object_type as i16))
    }

    fn type_name(&self, object_type: i16) -> Text {
        self.type_names
            .get(&object_type)
            .cloned()
            .unwrap_or_default()
    }

    fn sound_name(&self, handle: u16) -> Option<&str> {
        self.sounds.get(&handle).map(String::as_str)
    }

    fn effect_name(&self, effect: u16) -> Option<String> {
        const SHADER: u16 = 0x1000;
        if effect & SHADER != 0 {
            let shader = self.project.shaders().get(usize::from(effect & 0x0FFF))?;
            return shader.file_name().map(str::to_owned);
        }
        fission_core::format::project_ink_effect(effect).map(str::to_owned)
    }
}

/// The frames' chunks in the order of [`Project::frames`].
pub(super) fn frame_chunks(project: &Project) -> Vec<&ChunkEntry> {
    let chunks = project.package().chunks().iter();
    chunks.filter(|c| c.id == chunk_id::FRAME).collect()
}

/// All objects that a set of frames uses.
pub(super) fn used_objects(frames: &[Frame]) -> BTreeSet<u32> {
    let objects = frames.iter().flat_map(|f| &f.objects);
    objects.map(|o| o.handle).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(object_info: u16, parent_type: i16, instance_value: i16) -> FrameInstance {
        FrameInstance {
            handle: object_info + 100,
            object_info,
            x: 0,
            y: 0,
            parent_type,
            instance_value,
            layer: 0,
            parent_handle: 0,
        }
    }

    #[test]
    fn parents_missing_from_the_frame_come_from_the_events() {
        let frame = GameFrame {
            instances: vec![
                instance(5, 0, 0),
                instance(6, 2, 5),
                instance(7, 2, 0),
                instance(8, 2, 0),
                instance(9, 1, 0),
            ],
            ..GameFrame::default()
        };
        let present: HashSet<u16> = frame.instances.iter().map(|i| i.object_info).collect();
        let created_at = BTreeMap::from([(106, 9), (107, 5), (108, 0xFFFF)]);

        let parents = frame
            .instances
            .iter()
            .map(|i| parent(i, &present, &created_at));

        assert_eq!(
            parents.collect::<Vec<_>>(),
            [
                (PLACED, None),
                (RELATIVE_TO_OBJECT, Some(5)),
                (RELATIVE_TO_OBJECT, Some(5)),
                (RELATIVE_TO_FRAME, None),
                (RELATIVE_TO_FRAME, None),
            ]
        );
    }

    #[test]
    fn layer_flags_are_renumbered() {
        assert_eq!(layer_flags(0x10), 0x01);
        assert_eq!(layer_flags(0x0002_0004), 0x18);
        assert_eq!(layer_flags(0x70), 0x61);
        assert_eq!(layer_flags(0x8000), 0);
    }
}
