// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! What every view gets to work with.

use std::collections::HashMap;

use fission_core::Project;
use fission_core::ast::{BackdropFill, ObjectInfo, ObjectVisual};

use crate::audio::Player;
use crate::command::{Command, ViewInput};
use crate::icons::Icon;
use crate::images::ImageStore;
use crate::place::Place;
use crate::theme::Colors;

pub struct Cx<'a> {
    pub building: bool,
    pub exporting: bool,
    pub project: &'a Project,
    pub usage: &'a Usage,
    pub images: &'a mut ImageStore,
    pub place: &'a mut Place,
    pub player: &'a Player,
    pub colors: Colors,
    pub input: &'a mut ViewInput,
    pub commands: &'a mut Vec<Command>,
}

impl Cx<'_> {
    pub fn go(&mut self, place: Place) {
        self.commands.push(Command::Go(place));
    }
}

/// Reverse lookups the project itself doesn't keep.
#[derive(Default)]
pub struct Usage {
    /// Objects showing each image, by position in the image bank.
    images: HashMap<usize, Vec<u16>>,
    /// `(frame, instance)` of every placement of an object.
    instances: HashMap<u16, Vec<(usize, usize)>>,
}

impl Usage {
    pub fn new(project: &Project) -> Self {
        let mut usage = Self::default();
        for object in project.objects() {
            let mut images: Vec<usize> = image_handles(object)
                .into_iter()
                .filter_map(|h| project.image_index(u32::from(h)))
                .collect();
            images.sort_unstable();
            images.dedup();
            for image in images {
                usage.images.entry(image).or_default().push(object.handle);
            }
        }
        for frame in project.frames() {
            for (index, instance) in frame.instances.iter().enumerate() {
                usage
                    .instances
                    .entry(instance.object_info)
                    .or_default()
                    .push((frame.index, index));
            }
        }
        usage
    }

    pub fn objects_showing(&self, image: usize) -> &[u16] {
        self.images.get(&image).map_or(&[], Vec::as_slice)
    }

    pub fn instances_of(&self, object: u16) -> &[(usize, usize)] {
        self.instances.get(&object).map_or(&[], Vec::as_slice)
    }
}

/// Every image an object can show.
fn image_handles(object: &ObjectInfo) -> Vec<u16> {
    match &object.visual {
        Some(ObjectVisual::Active { animations }) => animations
            .iter()
            .flat_map(|a| &a.directions)
            .flat_map(|d| d.frames.iter().copied())
            .collect(),
        Some(ObjectVisual::Counter { images, .. }) => images.clone(),
        Some(
            ObjectVisual::Backdrop { image, .. }
            | ObjectVisual::QuickBackdrop {
                fill: BackdropFill::Image { image },
                ..
            },
        ) => vec![*image],
        _ => Vec::new(),
    }
}

pub const fn object_icon(object: &ObjectInfo) -> Icon {
    match (&object.visual, object.object_type) {
        (Some(ObjectVisual::Active { .. }), _) => Icon::Image,
        (Some(ObjectVisual::Backdrop { .. } | ObjectVisual::QuickBackdrop { .. }), _) => {
            Icon::Backdrop
        }
        (Some(ObjectVisual::Text { .. }), _) => Icon::Text,
        (Some(ObjectVisual::Counter { .. }), _) => Icon::Counter,
        (None, 32..) => Icon::Extension,
        (None, _) => Icon::Object,
    }
}
