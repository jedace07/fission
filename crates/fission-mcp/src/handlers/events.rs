// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use fission_core::xref::XrefTarget;
use rmcp::ErrorData as McpError;
use rmcp::model::CallToolResult;
use serde_json::{Value, json};

use crate::args::{EventsFormat, FindXrefsArgs, GetEventsArgs, SearchEventsArgs};
use crate::error::{blocking, invalid, json_ok};
use crate::session::SessionStore;

pub fn get_events(store: &SessionStore, args: &GetEventsArgs) -> Result<CallToolResult, McpError> {
    let proj = store.get(&args.project_id)?;
    let sheet = proj.frame(args.frame_index)?;
    let frame = sheet.frame();

    let total = sheet.events().events.len();
    let slice = args.page.slice(&sheet.events().events, 50, 200);

    match args.format {
        EventsFormat::Json => json_ok(&json!({
            "frame_index": frame.index,
            "frame_name": frame.name,
            "total_events": total,
            "offset": args.page.offset,
            "events": slice,
        })),
        EventsFormat::Text => {
            let mut text = String::new();
            for ev in slice {
                text.push_str(&sheet.render(ev));
            }
            json_ok(&json!({
                "frame_index": frame.index,
                "frame_name": frame.name,
                "total_events": total,
                "offset": args.page.offset,
                "returned": slice.len(),
                "pseudocode": text,
            }))
        }
    }
}

pub async fn search_events(
    store: &SessionStore,
    args: SearchEventsArgs,
) -> Result<CallToolResult, McpError> {
    let proj = store.get(&args.project_id)?;
    blocking(move || {
        if let Some(index) = args.frame_index {
            proj.frame(index)?;
        }
        let limit = args.limit.min(200);
        if limit == 0 {
            return json_ok(&json!({
                "query": args.query,
                "match_count": 0,
                "matches": [],
            }));
        }

        let needle = args.query.to_lowercase();
        let mut matches = Vec::new();
        'outer: for sheet in proj
            .frames()
            .filter(|s| args.frame_index.is_none_or(|i| i == s.frame().index))
        {
            let frame = sheet.frame();
            for ev in &sheet.events().events {
                let rendered = sheet.render(ev);
                if rendered.to_lowercase().contains(&needle) {
                    matches.push(json!({
                        "frame_index": frame.index,
                        "frame_name": frame.name,
                        "event_index": ev.index,
                        "pseudocode": rendered,
                    }));
                    if matches.len() >= limit {
                        break 'outer;
                    }
                }
            }
        }

        json_ok(&json!({
            "query": args.query,
            "match_count": matches.len(),
            "matches": matches,
        }))
    })
    .await
}

pub fn find_xrefs(store: &SessionStore, args: &FindXrefsArgs) -> Result<CallToolResult, McpError> {
    let proj = store.game(&args.project_id)?;
    let target = XrefTarget::parse(args.kind.as_str(), &args.target).map_err(invalid)?;

    let hits = proj.xrefs().find(&target);
    let total = hits.len();
    let rows: Vec<Value> = hits
        .into_iter()
        .take(args.limit.min(200))
        .map(|h| {
            let event_text = args
                .include_events
                .then(|| proj.format_xref_hit(&h))
                .flatten();
            json!({
                "frame_index": h.frame_index,
                "frame_name": h.frame_name,
                "event_index": h.event_index,
                "role": h.role,
                "detail": h.detail,
                "pseudocode": event_text,
            })
        })
        .collect();

    json_ok(&json!({ "total_hits": total, "hits": rows }))
}
