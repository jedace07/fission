// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use fission_core::Project;
use fission_core::ast::{Event, Frame, FrameEvents, ObjectInfo};
use fission_core::format::format_event;
use fission_mfa::view::{FrameView, ProjectView};
use rmcp::ErrorData as McpError;
use serde_json::{Value, json};

use crate::error::{internal, invalid};

#[derive(Clone)]
pub struct SessionStore {
    projects: Arc<RwLock<HashMap<String, Arc<Session>>>>,
    next_id: Arc<AtomicU64>,
}

impl SessionStore {
    pub fn new() -> Self {
        Self {
            projects: Arc::new(RwLock::new(HashMap::new())),
            next_id: Arc::new(AtomicU64::new(1)),
        }
    }

    /// Inserts an already-opened session, allocating its ID only after opening succeeded.
    pub fn insert(&self, session: Session) -> Result<(String, Arc<Session>), McpError> {
        let mut guard = self
            .projects
            .write()
            .map_err(|_| internal("project lock poisoned"))?;
        let id_num = self.next_id.fetch_add(1, Ordering::Relaxed);
        let project_id = format!("proj-{id_num}");
        let session = Arc::new(session);
        guard.insert(project_id.clone(), Arc::clone(&session));
        Ok((project_id, session))
    }

    pub fn get(&self, project_id: &str) -> Result<Arc<Session>, McpError> {
        let guard = self
            .projects
            .read()
            .map_err(|_| internal("project lock poisoned"))?;
        guard.get(project_id).cloned().ok_or_else(|| {
            invalid(format!(
                "unknown project_id '{project_id}'; call open_project first"
            ))
        })
    }

    pub fn game(&self, project_id: &str) -> Result<Arc<Project>, McpError> {
        match self.get(project_id)?.as_ref() {
            Session::Game(p) => Ok(Arc::clone(p)),
            Session::Source(..) => Err(invalid(
                "This tool requires a compiled game. For .mfa files use list_frames, get_frame, get_events, search_events or get_project_sheet.",
            )),
        }
    }

    pub fn remove(&self, project_id: &str) -> Result<bool, McpError> {
        let mut guard = self
            .projects
            .write()
            .map_err(|_| internal("project lock poisoned"))?;
        Ok(guard.remove(project_id).is_some())
    }

    pub fn list_summaries(&self) -> Result<Vec<Value>, McpError> {
        let guard = self
            .projects
            .read()
            .map_err(|_| internal("project lock poisoned"))?;
        Ok(guard
            .iter()
            .map(|(id, session)| session.list_summary(id))
            .collect())
    }
}

pub enum Session {
    Game(Arc<Project>),
    Source(String, Box<ProjectView>),
}

pub enum Sheet<'a> {
    Game(&'a Project, &'a Frame),
    Source(&'a ProjectView, &'a FrameView),
}

impl Session {
    pub fn open(path_str: &str) -> Result<Self, McpError> {
        let path = Path::new(path_str);
        if ProjectView::matches(path) {
            let source = ProjectView::open(path).map_err(|e| invalid(e.to_string()))?;
            Ok(Self::Source(path_str.to_owned(), Box::new(source)))
        } else {
            let project = Project::open(path)
                .map_err(|e| invalid(format!("failed to open '{path_str}': {e}")))?;
            Ok(Self::Game(Arc::new(project)))
        }
    }

    pub fn open_summary(&self, id: &str) -> Value {
        match self {
            Self::Source(path, source) => {
                let total: usize = source
                    .frames()
                    .iter()
                    .map(|f| f.frame.events.events.len())
                    .sum();
                json!({
                    "project_id": id,
                    "format": "mfa",
                    "summary": {
                        "app_name": source.name,
                        "source_path": path,
                        "build": source.build,
                        "frame_count": source.frame_count,
                        "readable_frames": source.frames().len(),
                    },
                    "total_event_count": total,
                })
            }
            Self::Game(project) => {
                let total_events: usize =
                    project.frames().iter().map(|f| f.events.events.len()).sum();
                json!({
                    "project_id": id,
                    "summary": project.summary(),
                    "app_header": project.app_header(),
                    "object_count": project.objects().len(),
                    "extension_count": project.extensions().len(),
                    "extracted_ace_schema_count": project.ace_db().extension_schemas().len(),
                    "global_value_count": project.global_values().len(),
                    "global_string_count": project.global_strings().len(),
                    "shader_count": project.shaders().len(),
                    "image_count": project.image_entries().len(),
                    "sound_count": project.sound_entries().len(),
                    "binary_file_count": project.binary_files().len(),
                    "total_event_count": total_events,
                    "fastloop_count": project.xrefs().fastloop_names().len(),
                })
            }
        }
    }

    pub fn list_summary(&self, id: &str) -> Value {
        match self {
            Self::Source(path, source) => json!({
                "project_id": id,
                "source_path": path,
                "app_name": source.name,
                "build": source.build,
                "frames": source.frame_count,
                "format": "mfa",
            }),
            Self::Game(project) => {
                let s = project.summary();
                json!({
                    "project_id": id,
                    "source_path": s.source_path,
                    "app_name": s.app_name,
                    "build": s.ccn_header.product_build,
                    "frames": s.frame_count,
                })
            }
        }
    }

    pub fn source(&self) -> Result<&ProjectView, McpError> {
        match self {
            Self::Source(_, source) => Ok(source),
            Self::Game(_) => Err(invalid("This tool requires an .mfa project")),
        }
    }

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
                    .flat_map(|p| p.frames().iter().map(move |f| Sheet::Source(p, f))),
            )
    }

    pub fn frame(&self, index: usize) -> Result<Sheet<'_>, McpError> {
        self.frames()
            .find(|f| f.frame().index == index)
            .ok_or_else(|| invalid(format!("frame {index} is missing or unreadable")))
    }
}

impl<'a> Sheet<'a> {
    pub const fn frame(&self) -> &'a Frame {
        match self {
            Self::Game(_, f) => f,
            Self::Source(_, f) => &f.frame,
        }
    }

    pub const fn events(&self) -> &'a FrameEvents {
        &self.frame().events
    }

    pub fn object(&self, handle: u16) -> Option<&'a ObjectInfo> {
        match self {
            Self::Game(p, _) => p.object_by_handle(handle),
            Self::Source(_, f) => f.object(handle),
        }
    }

    pub fn render(&self, event: &Event) -> String {
        match self {
            Self::Game(p, _) => format_event(*p, event),
            Self::Source(p, f) => format_event(&p.names(f), event),
        }
    }
}
