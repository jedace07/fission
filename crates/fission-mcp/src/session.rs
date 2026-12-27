use fission_core::{
    Project,
    ast::{Frame, FrameEvents, ObjectInfo},
    format::format_event,
};
use fission_mfa::view::{FrameView, SourceProject};
use rmcp::ErrorData as McpError;
use std::sync::Arc;

pub enum Session {
    Game(Arc<Project>),
    Source(String, Box<SourceProject>),
}

pub enum Sheet<'a> {
    Game(&'a Project, &'a Frame),
    Source(&'a SourceProject, &'a FrameView),
}

impl Session {
    pub fn frames(&self) -> impl Iterator<Item = Sheet<'_>> {
        let (game, source) = match self {
            Self::Game(p) => (Some(p), None),
            Self::Source(_, p) => (None, Some(p)),
        };
        game.into_iter()
            .flat_map(|p| p.frames().iter().map(move |f| Sheet::Game(p, f)))
            .chain(
                source
                    .into_iter()
                    .flat_map(|p| p.view.frames().iter().map(move |f| Sheet::Source(p, f))),
            )
    }

    pub fn frame(&self, index: usize) -> Result<Sheet<'_>, McpError> {
        self.frames()
            .find(|f| f.frame().index == index)
            .ok_or_else(|| {
                McpError::invalid_params(format!("frame {index} is missing or unreadable"), None)
            })
    }
}

impl<'a> Sheet<'a> {
    pub fn frame(&self) -> &'a Frame {
        match self {
            Self::Game(_, f) => f,
            Self::Source(_, f) => &f.frame,
        }
    }
    pub fn events(&self) -> &'a FrameEvents {
        match self {
            Self::Game(_, f) => &f.events,
            Self::Source(_, f) => &f.sheet.events,
        }
    }
    pub fn object(&self, handle: u16) -> Option<&'a ObjectInfo> {
        match self {
            Self::Game(p, _) => p.object_by_handle(handle),
            Self::Source(_, f) => f
                .objects
                .binary_search_by_key(&handle, |o| o.handle)
                .ok()
                .map(|i| &f.objects[i]),
        }
    }
    pub fn render(&self, event: &fission_core::ast::Event) -> String {
        match self {
            Self::Game(p, _) => format_event(*p, event),
            Self::Source(p, f) => format_event(&p.view.names(f), event),
        }
    }
}
