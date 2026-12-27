// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Where the user is in a project, and how they got there.

use eframe::egui::Key;

use crate::icons::Icon;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Overview,
    Frames,
    Objects,
    Globals,
    Extensions,
    Images,
    Animations,
    Sounds,
    Shaders,
    References,
    Chunks,
}

impl Section {
    pub const ALL: [Self; 11] = [
        Self::Overview,
        Self::Frames,
        Self::Objects,
        Self::Globals,
        Self::Extensions,
        Self::Images,
        Self::Animations,
        Self::Sounds,
        Self::Shaders,
        Self::References,
        Self::Chunks,
    ];

    /// Key pressed with Ctrl to open this section.
    pub const fn key(self) -> Key {
        match self {
            Self::Overview => Key::Num1,
            Self::Frames => Key::Num2,
            Self::Objects => Key::Num3,
            Self::Globals => Key::Num4,
            Self::Extensions => Key::Num5,
            Self::Images => Key::Num6,
            Self::Animations => Key::Num7,
            Self::Sounds => Key::Num8,
            Self::Shaders => Key::Num9,
            Self::References => Key::Num0,
            Self::Chunks => Key::B,
        }
    }

    /// Group caption rendered above the first item of each sidebar group.
    pub const fn group_heading(self) -> Option<&'static str> {
        match self {
            Self::Overview => Some("Project"),
            Self::Images => Some("Assets"),
            Self::References => Some("Inspect"),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Frames => "Frames",
            Self::Objects => "Objects",
            Self::Globals => "Globals",
            Self::Extensions => "Extensions",
            Self::Images => "Images",
            Self::Animations => "Animations",
            Self::Sounds => "Sounds",
            Self::Shaders => "Shaders",
            Self::References => "References",
            Self::Chunks => "Chunks",
        }
    }

    pub const fn icon(self) -> Icon {
        match self {
            Self::Overview => Icon::Overview,
            Self::Frames => Icon::Frame,
            Self::Objects => Icon::Object,
            Self::Globals => Icon::Variable,
            Self::Extensions => Icon::Extension,
            Self::Images => Icon::Image,
            Self::Animations => Icon::Play,
            Self::Sounds => Icon::Sound,
            Self::Shaders => Icon::Shader,
            Self::References => Icon::References,
            Self::Chunks => Icon::Binary,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FrameTab {
    #[default]
    Layout,
    Events,
}

/// What the References section looks for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QueryKind {
    #[default]
    Text,
    Object,
    GlobalValue,
    GlobalString,
    Loop,
    Sound,
}

impl QueryKind {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::Text, "Text"),
        (Self::Object, "Object"),
        (Self::GlobalValue, "Global value"),
        (Self::GlobalString, "Global string"),
        (Self::Loop, "Fast loop"),
        (Self::Sound, "Sound"),
    ];
}

/// The open section and what is selected in every section.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    pub section: Section,
    pub frame: usize,
    pub tab: FrameTab,
    /// Event to scroll to and highlight in the open frame.
    pub event: Option<usize>,
    /// Position in the open frame's instance list.
    pub instance: Option<usize>,
    /// Object handle.
    pub object: Option<u16>,
    /// Active object handle selected in the Animations section.
    pub animation_object: Option<u16>,
    /// Position in the image bank.
    pub image: Option<usize>,
    /// Position in the sound bank.
    pub sound: Option<usize>,
    pub shader: Option<usize>,
    pub chunk: Option<usize>,
    pub query_kind: QueryKind,
    pub query: String,
}

impl Place {
    pub fn with_event(&self, frame: usize, event: usize) -> Self {
        Self {
            section: Section::Frames,
            tab: FrameTab::Events,
            frame,
            event: Some(event),
            instance: None,
            ..self.clone()
        }
    }

    pub fn with_instance(&self, frame: usize, instance: usize) -> Self {
        Self {
            section: Section::Frames,
            tab: FrameTab::Layout,
            frame,
            event: None,
            instance: Some(instance),
            ..self.clone()
        }
    }

    pub fn with_object(&self, handle: u16) -> Self {
        Self {
            section: Section::Objects,
            object: Some(handle),
            ..self.clone()
        }
    }

    pub fn with_animation(&self, handle: u16) -> Self {
        Self {
            section: Section::Animations,
            animation_object: Some(handle),
            ..self.clone()
        }
    }

    pub fn with_image(&self, index: usize) -> Self {
        Self {
            section: Section::Images,
            image: Some(index),
            ..self.clone()
        }
    }

    pub fn with_query(&self, kind: QueryKind, query: impl Into<String>) -> Self {
        Self {
            section: Section::References,
            query_kind: kind,
            query: query.into(),
            ..self.clone()
        }
    }
}

/// The current place with browser-style back and forward history.
#[derive(Debug, Default)]
pub struct History {
    pub current: Place,
    back: Vec<Place>,
    forward: Vec<Place>,
}

impl History {
    const LIMIT: usize = 200;

    pub fn go(&mut self, place: Place) {
        if place == self.current {
            return;
        }
        let previous = std::mem::replace(&mut self.current, place);
        self.back.push(previous);
        self.forward.clear();
        if self.back.len() > Self::LIMIT {
            self.back.remove(0);
        }
    }

    pub fn back(&mut self) {
        if let Some(place) = self.back.pop() {
            self.forward
                .push(std::mem::replace(&mut self.current, place));
        }
    }

    pub fn forward(&mut self) {
        if let Some(place) = self.forward.pop() {
            self.back.push(std::mem::replace(&mut self.current, place));
        }
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{History, Place, Section};

    #[test]
    fn history_returns_to_earlier_places() {
        let mut history = History::default();
        history.go(Place::default().with_object(4));
        history.go(history.current.with_event(2, 90));
        history.back();
        assert_eq!(history.current.object, Some(4));
        assert_eq!(history.current.section, Section::Objects);
        history.forward();
        assert_eq!(history.current.event, Some(90));

        history.back();
        history.back();
        assert!(!history.can_go_back());
        history.go(Place::default().with_image(1));
        assert!(!history.can_go_forward());
    }
}
