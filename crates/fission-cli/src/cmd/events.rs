// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::path::Path;

use fission_core::Project;
use fission_core::format::format_frame_events;
use fission_mfa::view::{FrameView, ProjectView};

use super::{CliResult, open_mfa_view};

pub fn events(path: &Path, frame: Option<usize>, json: bool) -> CliResult {
    if ProjectView::matches(path) {
        return events_mfa(path, frame, None, json);
    }
    let proj = Project::open(path)?;
    let selected: Vec<_> = match frame {
        Some(idx) => {
            let f = proj
                .frames()
                .get(idx)
                .ok_or_else(|| format!("frame index {idx} out of range"))?;
            vec![f]
        }
        None => proj.frames().iter().collect(),
    };

    if json {
        let rows: Vec<_> = selected
            .iter()
            .map(|f| {
                serde_json::json!({
                    "frame_index": f.index,
                    "frame_name": f.name,
                    "events": f.events.events,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
    } else {
        for f in selected {
            if let Some(text) = format_frame_events(&proj, f.index) {
                println!("{text}");
            }
        }
    }
    Ok(())
}

pub fn events_mfa(
    path: &Path,
    frame: Option<usize>,
    extensions: Option<&Path>,
    json: bool,
) -> CliResult {
    let view = open_mfa_view(path, extensions)?;
    let selected: Vec<&FrameView> = match frame {
        Some(idx) => {
            let fv = view
                .frame(idx)
                .ok_or_else(|| format!("frame index {idx} out of range"))?;
            vec![fv]
        }
        None => view.frames().iter().collect(),
    };

    if json {
        let rows: Vec<_> = selected
            .iter()
            .map(|fv| {
                serde_json::json!({
                    "frame_index": fv.frame.index,
                    "frame_name": fv.frame.name,
                    "events": fv.frame.events.events,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
    } else {
        if frame.is_none()
            && let Some(text) = view.format_global_events()
        {
            println!("{text}");
        }
        for fv in selected {
            println!("{}", view.format_events(fv));
        }
    }
    Ok(())
}
