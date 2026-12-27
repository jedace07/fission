// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

pub mod dump;
pub mod events;
pub mod inspect;
pub mod mfa;
pub mod xrefs;

use std::error::Error;
use std::path::Path;

use fission_core::Package;
use fission_mfa::view::ProjectView;
use fission_mfa::{FrameEntry, Mfa};

pub type CliResult = Result<(), Box<dyn Error>>;

/// Opens a `.mfa` project and warns about frames kept raw because they could not be decoded.
pub fn open_mfa(path: &Path) -> Result<Mfa, Box<dyn Error>> {
    let project = Mfa::open(path)?;
    for (index, frame) in project.frames.iter().enumerate() {
        if let FrameEntry::Unread { reason, .. } = frame {
            eprintln!("warning: frame {index} is left out: {reason}");
        }
    }
    Ok(project)
}

/// Opens a `.mfa` project view, warning on unread frames and optionally loading `.mfx` schemas.
pub fn open_mfa_view(
    path: &Path,
    extensions: Option<&Path>,
) -> Result<ProjectView, Box<dyn Error>> {
    let project = open_mfa(path)?;
    Ok(ProjectView::new(&project, extensions)?)
}

/// Returns the source and data paths backed by an opened `Package`.
pub fn package_protected_paths(pkg: &Package) -> [&Path; 2] {
    let container = pkg.container();
    [container.source_path(), container.data_path()]
}
