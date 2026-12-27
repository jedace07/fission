// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::fs;
use std::path::Path;

use fission_core::export::{sanitize_file_stem, write_file_atomic};
use fission_core::{Package, Project};
use fission_mfa::view::ProjectView;

use super::{CliResult, mfa, package_protected_paths};

pub fn info(path: &Path, json: bool) -> CliResult {
    if ProjectView::matches(path) {
        return mfa::info(path, json);
    }
    let summary = Package::open(path)?.summary();
    if json {
        println!("{}", serde_json::to_string_pretty(&summary)?);
        return Ok(());
    }
    println!("Source:          {}", summary.source_path);
    if summary.data_path != summary.source_path {
        println!("Data file:       {}", summary.data_path);
    }
    let h = &summary.ccn_header;
    println!("Container:       {:?}", summary.container_kind);
    println!(
        "CCN Header:      {} (build {}, product_ver {}, runtime {}.{}, unicode={}, 2.5+={})",
        h.magic,
        h.product_build,
        h.product_version,
        h.runtime_version,
        h.runtime_subversion,
        h.unicode,
        summary.plus,
    );
    for (label, value) in [
        ("App Name:", summary.app_name.as_deref()),
        ("Author:", summary.author.as_deref()),
        ("Copyright:", summary.copyright.as_deref()),
        ("Editor Filename:", summary.editor_filename.as_deref()),
        ("Target Filename:", summary.target_filename.as_deref()),
    ] {
        if let Some(v) = value {
            println!("{label:<16} {v}");
        }
    }
    println!("Packed files:    {}", summary.packed_file_count);
    println!(
        "Top chunks:      {} ({} encrypted)",
        summary.top_level_chunk_count, summary.encrypted_chunk_count
    );
    println!("Frames:          {}", summary.frame_count);
    Ok(())
}

pub fn chunks(path: &Path, json: bool, id: Option<&str>, dump: Option<&Path>) -> CliResult {
    let pkg = Package::open(path)?;
    let filter_id = id
        .map(|s| u16::from_str_radix(s.trim_start_matches("0x").trim_start_matches("0X"), 16))
        .transpose()?;
    let chunks: Vec<_> = pkg
        .chunks()
        .iter()
        .filter(|c| filter_id.is_none_or(|f| c.id == f))
        .collect();

    if let Some(out_dir) = dump {
        let protected = package_protected_paths(&pkg);
        fs::create_dir_all(out_dir)?;
        for ch in &chunks {
            let data = pkg.read_chunk(ch)?;
            let name = sanitize_file_stem(ch.name);
            let filename = format!("{:04}_{:#06x}_{name}.bin", ch.index, ch.id);
            write_file_atomic(&out_dir.join(filename), &data, &protected, true)?;
        }
        println!("Dumped {} chunk(s) to {}", chunks.len(), out_dir.display());
    } else if json {
        println!("{}", serde_json::to_string_pretty(&chunks)?);
    } else {
        println!(
            "{:<5} {:<8} {:<22} {:<5} {:<12} {:>12}",
            "IDX", "ID", "NAME", "FLAG", "OFFSET", "RAW_SIZE"
        );
        for ch in chunks {
            println!(
                "{:<5} {:#06x}   {:<22} {:<5} {:#010x}   {:>12}",
                ch.index, ch.id, ch.name, ch.flag, ch.header_offset, ch.raw_size
            );
        }
    }
    Ok(())
}

pub fn unpack(path: &Path, output: &Path) -> CliResult {
    let pkg = Package::open(path)?;
    let protected = package_protected_paths(&pkg);
    fs::create_dir_all(output)?;
    for entry in pkg.packed_files() {
        let data = pkg.container().extract_packed_file(entry)?;
        let safe_name = sanitize_file_stem(&entry.name);
        write_file_atomic(&output.join(&safe_name), &data, &protected, true)?;
        println!(
            "  {safe_name} ({} bytes, compressed={})",
            data.len(),
            entry.compressed
        );
    }
    println!(
        "Unpacked {} file(s) to {}",
        pkg.packed_files().len(),
        output.display()
    );
    Ok(())
}

pub fn frames(path: &Path, json: bool) -> CliResult {
    if ProjectView::matches(path) {
        return mfa::frames(path, json);
    }
    let proj = Project::open(path)?;
    if json {
        let rows: Vec<_> = proj
            .frames()
            .iter()
            .map(|f| {
                serde_json::json!({
                    "index": f.index, "handle": f.handle, "name": f.name,
                    "width": f.width, "height": f.height,
                    "layers": f.layers.len(), "instances": f.instances.len(),
                    "events": f.events.events.len(), "qualifiers": f.events.qualifiers.len(),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    println!(
        "{:<4} {:<6} {:<11} {:>6} {:>9} {:>7}  NAME",
        "IDX", "HANDLE", "SIZE", "LAYERS", "INSTANCES", "EVENTS"
    );
    for f in proj.frames() {
        println!(
            "{:<4} {:<6} {:>4}x{:<6} {:>6} {:>9} {:>7}  {}",
            f.index,
            f.handle,
            f.width,
            f.height,
            f.layers.len(),
            f.instances.len(),
            f.events.events.len(),
            f.name
        );
    }
    Ok(())
}

pub fn objects(path: &Path, filter: Option<&str>, json: bool) -> CliResult {
    if ProjectView::matches(path) {
        return mfa::objects(path, filter, json);
    }
    let proj = Project::open(path)?;
    let needle = filter.unwrap_or_default().to_lowercase();
    let objs: Vec<_> = proj
        .objects()
        .iter()
        .filter(|o| o.matches_query(&needle))
        .collect();
    if json {
        println!("{}", serde_json::to_string_pretty(&objs)?);
        return Ok(());
    }
    println!(
        "{:<6} {:<5} {:<24} {:>4} {:>4}  NAME",
        "HANDLE", "TYPE", "TYPE_NAME", "VALS", "STRS"
    );
    for o in objs {
        println!(
            "{:<6} {:<5} {:<24} {:>4} {:>4}  {}",
            o.handle,
            o.object_type,
            o.type_name,
            o.alterable_values.len(),
            o.alterable_strings.len(),
            o.name
        );
    }
    Ok(())
}

pub fn globals(path: &Path, json: bool) -> CliResult {
    let proj = Project::open(path)?;
    if json {
        let out = serde_json::json!({
            "global_values": proj.global_values(),
            "global_strings": proj.global_strings(),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    println!("=== Global Values ({}) ===", proj.global_values().len());
    for gv in proj.global_values() {
        let name = gv.name.as_deref().unwrap_or("<unnamed>");
        println!("  [{:>3}] {name:<28} = {:?}", gv.index, gv.value);
    }
    println!("\n=== Global Strings ({}) ===", proj.global_strings().len());
    for gs in proj.global_strings() {
        let name = gs.name.as_deref().unwrap_or("<unnamed>");
        println!("  [{:>3}] {name:<28} = {:?}", gs.index, gs.value);
    }
    Ok(())
}

pub fn extensions(path: &Path, json: bool) -> CliResult {
    let proj = Project::open(path)?;
    if json {
        let out = serde_json::json!({
            "extensions": proj.extensions(),
            "extracted_schemas": proj.ace_db().extension_schemas(),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    println!(
        "{:<6} {:<6} {:<28} {:<10} ACE_EXTRACTED",
        "HANDLE", "OTYPE", "NAME", "PACKED"
    );
    for r in proj.extension_reports() {
        let ace = r.schema_source.map_or_else(
            || "-".to_string(),
            |src| {
                format!(
                    "{src} (C:{} A:{} E:{})",
                    r.conditions, r.actions, r.expressions
                )
            },
        );
        println!(
            "{:<6} {:<6} {:<28} {:<10} {ace}",
            r.extension.handle, r.extension.object_type, r.extension.name, r.packed_in_exe
        );
    }
    Ok(())
}
