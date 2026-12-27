// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::path::PathBuf;

use clap::{ArgGroup, Args};
use fission_core::Project;
use fission_core::xref::XrefTarget;

use super::CliResult;

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("target").required(true).multiple(false))]
pub struct XrefArgs {
    pub path: PathBuf,
    #[arg(long, group = "target")]
    pub global_value: Option<usize>,
    #[arg(long, group = "target")]
    pub global_string: Option<usize>,
    #[arg(long, group = "target")]
    pub object: Option<u16>,
    #[arg(long, group = "target")]
    pub fastloop: Option<String>,
    #[arg(long, group = "target")]
    pub string: Option<String>,
    #[arg(long, group = "target")]
    pub sample: Option<u16>,
    /// Extension ACE as `OBJECT_TYPE:NUM` (e.g. `32:0`)
    #[arg(long, group = "target", value_name = "OTYPE:NUM")]
    pub extension_ace: Option<String>,
    /// Also print matching event text
    #[arg(long)]
    pub show_events: bool,
    #[arg(long)]
    pub json: bool,
}

pub fn resolve_target(args: &XrefArgs) -> Result<XrefTarget, String> {
    if let Some(i) = args.global_value {
        Ok(XrefTarget::GlobalValue(i))
    } else if let Some(i) = args.global_string {
        Ok(XrefTarget::GlobalString(i))
    } else if let Some(oi) = args.object {
        Ok(XrefTarget::Object(oi))
    } else if let Some(fl) = &args.fastloop {
        Ok(XrefTarget::Fastloop(fl.clone()))
    } else if let Some(s) = &args.string {
        Ok(XrefTarget::StringContains(s.clone()))
    } else if let Some(sample) = args.sample {
        Ok(XrefTarget::Sample(sample))
    } else if let Some(ace) = &args.extension_ace {
        XrefTarget::parse("extension_ace", ace)
    } else {
        Err("specify a cross-reference target".into())
    }
}

pub fn xrefs(args: &XrefArgs) -> CliResult {
    let target = resolve_target(args)?;
    let proj = Project::open(&args.path)?;
    let hits = proj.xrefs().find(&target);

    if args.json {
        println!("{}", serde_json::to_string_pretty(&hits)?);
        return Ok(());
    }

    println!("Found {} cross-reference(s):", hits.len());
    for hit in &hits {
        println!(
            "  [Frame {:>2} {:?}] Event #{:<4} ({:?}) {}",
            hit.frame_index, hit.frame_name, hit.event_index, hit.role, hit.detail
        );
        if args.show_events
            && let Some(text) = proj.format_xref_hit(hit)
        {
            for line in text.lines() {
                println!("      {line}");
            }
        }
    }
    Ok(())
}
