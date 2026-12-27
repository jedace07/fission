// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Presents a project in the terms of `fission-core`.

use std::collections::HashMap;
use std::path::Path;

use fission_core::ace::{AceDatabase, FIRST_EXTENSION_TYPE};
use fission_core::ast::{
    AlterableString, AlterableValue, ExtensionInfo, Frame as CoreFrame, FrameEvents, FrameInstance,
    FrameLayer, ObjectInfo, QUALIFIER_BIT, ScalarValue, builtin_object_type_name, is_qualifier,
};
use fission_core::chunks::ParseContext;
use fission_core::error::{FissionError, Result};
use fission_core::format::{Names, format_sheet, frame_heading};
use fission_core::parse::events::parse_event_block;

use crate::events::{Comment, EventBlock, EventObject, EventTarget};
use crate::frame::Frame;
use crate::object::{Object, ObjectBody, Variable, VariableValue};
use crate::{FrameEntry, Mfa};

/// A `.mfa` project with its metadata and decoded event sheets.
#[derive(Debug)]
pub struct ProjectView {
    pub name: String,
    pub build: u32,
    pub frame_count: usize,
    ace_db: AceDatabase,
    global_values: Vec<Option<String>>,
    global_strings: Vec<Option<String>>,
    /// `(handle, name)` of every readable frame, by position in the project.
    frame_names: Vec<Option<(u32, String)>>,
    sounds: HashMap<u32, String>,
    frames: Vec<FrameView>,
    global_events: Option<Result<SheetView>>,
}

/// A frame together with the objects and behaviors it uses.
///
/// [`frame.events`](CoreFrame::events) holds the decoded frame event sheet directly.
#[derive(Debug)]
pub struct FrameView {
    pub frame: CoreFrame,
    /// Sorted by handle.
    pub objects: Vec<ObjectInfo>,
    /// Objects referenced only inside events, plus comment texts.
    pub sheet: SheetMeta,
    pub behaviors: Vec<BehaviorView>,
}

impl FrameView {
    #[must_use]
    pub fn object(&self, handle: u16) -> Option<&ObjectInfo> {
        find_object(&self.objects, handle)
    }
}

/// Events that belong to an object.
#[derive(Debug)]
pub struct BehaviorView {
    /// Handle of the object.
    pub object: u16,
    pub name: String,
    pub sheet: Result<SheetView>,
}

/// Side-table metadata for an event sheet (event-only objects and comments).
#[derive(Debug, Default)]
pub struct SheetMeta {
    /// Objects that only the events know, by name and type. Sorted by handle, and none of the
    /// handles occurs in the frame.
    pub event_objects: Vec<ObjectInfo>,
    /// Texts of the comment lines by the number that events use.
    pub comments: HashMap<u16, String>,
}

#[derive(Debug, Default)]
pub struct SheetView {
    pub events: FrameEvents,
    pub meta: SheetMeta,
}

impl ProjectView {
    /// True when `path` has an `.mfa` extension (case-insensitive).
    #[must_use]
    pub fn matches(path: &Path) -> bool {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mfa"))
    }

    /// Opens an `.mfa` file and decodes its readable frames and event sheets.
    pub fn open(path: &Path) -> Result<Self> {
        let mfa = Mfa::open(path)?;
        Self::new(&mfa, None)
    }

    /// Extensions are named by the schemas that `fission-core` knows and, because projects only
    /// refer to their extensions, by the `.mfx` files in `extension_folder`.
    pub fn new(mfa: &Mfa, extension_folder: Option<&Path>) -> Result<Self> {
        let extensions: Vec<_> = mfa
            .settings
            .extensions
            .iter()
            .map(|e| {
                let object_type = i16::try_from(e.handle)
                    .ok()
                    .and_then(|h| FIRST_EXTENSION_TYPE.checked_add(h))
                    .ok_or_else(|| {
                        FissionError::Unsupported(format!(
                            "extension handle {} is out of range",
                            e.handle
                        ))
                    })?;
                Ok(ExtensionInfo {
                    handle: e.handle as i16,
                    object_type,
                    magic_number: e.magic as i32,
                    version_ls: 0,
                    version_ms: 0,
                    name: e.file.to_string(),
                    sub_type: e.sub_type.to_string(),
                })
            })
            .collect::<Result<_>>()?;
        let names = |variables: &[Variable]| {
            variables
                .iter()
                .map(|v| v.name.to_option())
                .collect::<Vec<_>>()
        };
        Ok(Self {
            name: mfa.header.name.to_string(),
            build: mfa.header.build,
            frame_count: mfa.frames.len(),
            ace_db: AceDatabase::from_folder(&extensions, extension_folder)?,
            global_values: names(&mfa.settings.global_values),
            global_strings: names(&mfa.settings.global_strings),
            frame_names: mfa
                .frames
                .iter()
                .map(|f| f.frame().map(|f| (f.handle, f.name.to_string())))
                .collect(),
            sounds: (mfa.sounds.iter().chain(&mfa.music))
                .map(|s| (s.handle, s.name()))
                .collect(),
            frames: mfa
                .frames
                .iter()
                .enumerate()
                .filter_map(|(index, entry)| match entry {
                    FrameEntry::Frame(frame) => Some(FrameView::new(index, frame)),
                    FrameEntry::Unread { .. } => None,
                })
                .collect(),
            global_events: mfa
                .global_events()
                .map(|block| Some(SheetView::from_block(&block?, 0, None)))
                .transpose(),
        })
    }

    /// The events that run in every frame.
    #[must_use]
    pub const fn global_events(&self) -> Option<&Result<SheetView>> {
        self.global_events.as_ref()
    }

    /// Resolves names in the global events sheet.
    #[must_use]
    pub fn global_names<'a>(&'a self, sheet: &'a SheetView) -> impl Names + 'a {
        SheetNames {
            project: self,
            objects: &[],
            meta: &sheet.meta,
        }
    }

    /// Decompiles the events that run in every frame.
    #[must_use]
    pub fn format_global_events(&self) -> Option<String> {
        let sheet = self.global_events.as_ref()?;
        Some(self.format_block("Global events", &[], sheet))
    }

    /// Frames that could be read. [`CoreFrame::index`] is their position in the project.
    #[must_use]
    pub fn frames(&self) -> &[FrameView] {
        &self.frames
    }

    /// Finds a readable frame by its zero-based position in the project.
    #[must_use]
    pub fn frame(&self, index: usize) -> Option<&FrameView> {
        self.frames.iter().find(|f| f.frame.index == index)
    }

    /// Resolves names in a frame's event sheet.
    #[must_use]
    pub fn names<'a>(&'a self, frame: &'a FrameView) -> impl Names + 'a {
        SheetNames {
            project: self,
            objects: &frame.objects,
            meta: &frame.sheet,
        }
    }

    /// Resolves names in an object behavior's event sheet.
    #[must_use]
    pub fn behavior_names<'a>(
        &'a self,
        frame: &'a FrameView,
        sheet: &'a SheetView,
    ) -> impl Names + 'a {
        SheetNames {
            project: self,
            objects: &frame.objects,
            meta: &sheet.meta,
        }
    }

    /// Decompiles a single behavior event sheet.
    #[must_use]
    pub fn format_behavior(&self, frame: &FrameView, behavior: &BehaviorView) -> String {
        let owner = frame.object(behavior.object);
        let title = format!(
            "Behavior {:?} of {:?}",
            behavior.name,
            owner.map_or("", |o| o.name.as_str())
        );
        self.format_block(&title, &frame.objects, &behavior.sheet)
    }

    /// Decompiles the event sheet of `frame` and the behaviors of its objects.
    #[must_use]
    pub fn format_events(&self, frame: &FrameView) -> String {
        let mut out = frame_heading(&frame.frame, frame.frame.events.events.len());
        out += &self.format_sheet(&frame.objects, &frame.sheet, &frame.frame.events);
        for behavior in &frame.behaviors {
            let owner = frame.object(behavior.object);
            let title = format!(
                "Behavior {:?} of {:?}",
                behavior.name,
                owner.map_or("", |o| o.name.as_str())
            );
            out += "\n";
            out += &self.format_block(&title, &frame.objects, &behavior.sheet);
        }
        out
    }

    fn format_block(
        &self,
        title: &str,
        objects: &[ObjectInfo],
        sheet: &Result<SheetView>,
    ) -> String {
        match sheet {
            Ok(sheet) => format!(
                "// {title} ({} events)\n{}",
                sheet.events.events.len(),
                self.format_sheet(objects, &sheet.meta, &sheet.events)
            ),
            Err(e) => format!("// {title} (unreadable: {e})\n"),
        }
    }

    fn format_sheet(
        &self,
        objects: &[ObjectInfo],
        meta: &SheetMeta,
        events: &FrameEvents,
    ) -> String {
        let names = SheetNames {
            project: self,
            objects,
            meta,
        };
        format_sheet(&names, events)
    }
}

impl FrameView {
    fn new(index: usize, frame: &Frame) -> Self {
        let mut objects: Vec<_> = frame.objects.iter().map(object_info).collect();
        objects.sort_by_key(|o| o.handle);
        let first_free = objects
            .last()
            .and_then(|o| o.handle.checked_add(1))
            .filter(|&h| !is_qualifier(h))
            .unwrap_or(0);
        let sheet_data = &frame.events;
        let behaviors = frame
            .objects
            .iter()
            .flat_map(|object| {
                let behaviors = object.body.common().map(|c| &c.behaviors);
                behaviors.into_iter().flatten().filter_map(move |behavior| {
                    let owner = object.handle as u16;
                    let block = EventBlock::from_blob(&behavior.events).transpose()?;
                    Some(BehaviorView {
                        object: owner,
                        name: behavior.name.to_string(),
                        sheet: block
                            .map(|block| SheetView::from_block(&block, first_free, Some(owner))),
                    })
                })
            })
            .collect();
        let sheet = SheetView::new(
            sheet_data.events(),
            sheet_data.objects(),
            sheet_data.comments(),
            first_free,
            None,
        );
        Self {
            frame: CoreFrame {
                index,
                handle: frame.handle as u16,
                name: frame.name.to_string(),
                width: frame.width,
                height: frame.height,
                background_color: frame.background_color,
                flags: frame.flags,
                layers: frame
                    .layers
                    .iter()
                    .enumerate()
                    .map(|(index, layer)| FrameLayer {
                        index,
                        name: layer.name.to_string(),
                        flags: layer.flags,
                        x_coeff: layer.x_coefficient,
                        y_coeff: layer.y_coefficient,
                    })
                    .collect(),
                instances: frame
                    .instances
                    .iter()
                    .map(|i| FrameInstance {
                        handle: i.handle as u16,
                        object_info: i.object as u16,
                        x: i.x,
                        y: i.y,
                        parent_type: i.parent_type as i16,
                        instance_value: 0,
                        layer: i.layer as i16,
                        parent_handle: i.parent as i16,
                    })
                    .collect(),
                events: sheet.events,
            },
            objects,
            sheet: sheet.meta,
            behaviors,
        }
    }
}

impl SheetView {
    fn from_block(block: &EventBlock, first_free: u16, owner: Option<u16>) -> Self {
        Self::new(
            block.events(),
            block.objects(),
            block.comments(),
            first_free,
            owner,
        )
    }

    /// Decodes events, replacing the sheet's own object numbers with object handles and
    /// qualifiers.
    ///
    /// Objects that the frame does not have get handles from `first_free` on.
    fn new(
        events: &[u8],
        objects: &[EventObject],
        comments: &[Comment],
        first_free: u16,
        owner: Option<u16>,
    ) -> Self {
        let mut sheet = Self {
            events: FrameEvents::default(),
            meta: SheetMeta {
                event_objects: Vec::new(),
                comments: comments
                    .iter()
                    .map(|c| (c.id as u16, c.text.to_string()))
                    .collect(),
            },
        };
        parse_event_block(
            events,
            &ParseContext::for_project_files(),
            &mut sheet.events,
        );

        let event_objects = &mut sheet.meta.event_objects;
        let mut unlisted = |object| {
            let offset = u16::try_from(event_objects.len()).ok()?;
            let handle = first_free
                .checked_add(offset)
                .filter(|&h| !is_qualifier(h))?;
            event_objects.push(event_object_info(object, handle));
            Some(handle)
        };
        let handles: HashMap<u16, u16> = objects
            .iter()
            .filter_map(|object| {
                let handle = match object.target {
                    EventTarget::Object { object, .. } => Some(object as u16),
                    EventTarget::Qualifier(number) => Some(QUALIFIER_BIT | number),
                    EventTarget::Icon(_) => unlisted(object),
                    EventTarget::Owner => owner.or_else(|| unlisted(object)),
                }?;
                Some((object.handle as u16, handle))
            })
            .collect();
        let renumber = |handle| handles.get(&handle).copied().unwrap_or(handle);
        sheet.events.renumber_objects(renumber);
        sheet
    }
}

/// Describes an object of which only the name and type are known.
fn event_object_info(object: &EventObject, handle: u16) -> ObjectInfo {
    let object_type = object.object_type as i16;
    ObjectInfo {
        handle,
        object_type,
        type_name: if object_type < FIRST_EXTENSION_TYPE {
            builtin_object_type_name(object_type).to_string()
        } else {
            object.type_name.to_string()
        },
        name: object.name.to_string(),
        visible_at_start: true,
        ..ObjectInfo::default()
    }
}

fn object_info(object: &Object) -> ObjectInfo {
    let object_type = object.object_type as i16;
    let common = object.body.common();
    let variables = |list: fn(&crate::object::Common) -> &Vec<Variable>| {
        common.map(list).into_iter().flatten().enumerate()
    };
    ObjectInfo {
        handle: object.handle as u16,
        object_type,
        type_name: match &object.body {
            ObjectBody::Extension(_, extension) => extension.module.name.to_string(),
            _ => builtin_object_type_name(object_type).to_string(),
        },
        name: object.name.to_string(),
        flags: object.flags as u16,
        ink_effect: object.ink_effect,
        ink_effect_param: object.ink_effect_param,
        qualifiers: common
            .into_iter()
            .flat_map(|c| c.qualifiers)
            .map_while(|q| u16::try_from(q).ok())
            .collect(),
        alterable_values: variables(|c| &c.values)
            .map(|(index, v)| AlterableValue {
                index,
                name: v.name.to_option(),
                initial: ScalarValue::Int(match v.value {
                    VariableValue::Int(value) => value,
                    VariableValue::Text(_) => 0,
                }),
            })
            .collect(),
        alterable_strings: variables(|c| &c.strings)
            .map(|(index, v)| AlterableString {
                index,
                name: v.name.to_option(),
                initial: match &v.value {
                    VariableValue::Text(text) => text.to_string(),
                    VariableValue::Int(value) => value.to_string(),
                },
            })
            .collect(),
        initial_flags: 0,
        initial_paragraphs: match &object.body {
            ObjectBody::Text(_, text) => {
                text.paragraphs.iter().map(|p| p.text.to_string()).collect()
            }
            _ => Vec::new(),
        },
        counter_initial: match &object.body {
            ObjectBody::Counter(_, counter) => Some(counter.initial),
            _ => None,
        },
        shader_index: None,
        visible_at_start: true,
        visual: None,
        common_size: 0,
    }
}

fn find_object(objects: &[ObjectInfo], handle: u16) -> Option<&ObjectInfo> {
    let position = objects.binary_search_by_key(&handle, |o| o.handle).ok()?;
    Some(&objects[position])
}

/// Resolves names from the point of view of one sheet.
struct SheetNames<'a> {
    project: &'a ProjectView,
    objects: &'a [ObjectInfo],
    meta: &'a SheetMeta,
}

impl Names for SheetNames<'_> {
    fn ace_db(&self) -> &AceDatabase {
        &self.project.ace_db
    }

    fn object(&self, handle: u16) -> Option<&ObjectInfo> {
        find_object(self.objects, handle).or_else(|| find_object(&self.meta.event_objects, handle))
    }

    fn global_value(&self, index: usize) -> Option<&str> {
        self.project.global_values.get(index)?.as_deref()
    }

    fn global_string(&self, index: usize) -> Option<&str> {
        self.project.global_strings.get(index)?.as_deref()
    }

    fn frame_name(&self, handle: u16) -> Option<String> {
        let mut frames = self.project.frame_names.iter().enumerate();
        frames.find_map(|(index, frame)| {
            let (_, name) = frame.as_ref().filter(|(h, _)| *h == u32::from(handle))?;
            Some(format!("{index} {name:?}"))
        })
    }

    fn shader_name(&self, _index: usize) -> Option<&str> {
        None
    }

    fn sound_name(&self, handle: u32) -> Option<&str> {
        self.project.sounds.get(&handle).map(String::as_str)
    }

    fn comment(&self, id: u16) -> Option<&str> {
        self.meta.comments.get(&id).map(String::as_str)
    }
}
