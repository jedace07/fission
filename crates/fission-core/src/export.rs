// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Safe file-export helpers shared by CLI, MCP, GUI, and MFA reconstruction.

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::error::{FissionError, Result};

/// Replaces path separators, Windows-reserved characters, control characters, and leading dots so
/// a name taken from an opened file cannot escape its target directory.
#[must_use]
pub fn sanitize_file_stem(name: &str) -> String {
    let stem: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let stem = stem.trim().trim_start_matches('.');
    if stem.is_empty() {
        "unnamed".into()
    } else {
        stem.into()
    }
}

/// Export filename for a sound entry (`0001_boom.wav`).
#[must_use]
pub fn sound_export_name(handle: u32, name: &str, extension: &str) -> String {
    format!("{handle:04}_{}.{extension}", sanitize_file_stem(name))
}

/// Writes `bytes` to `output` atomically via a sibling temporary file, refusing to overwrite any
/// path in `protected_inputs` (such as an actively memory-mapped `.exe` or `.dat`).
///
/// When `replace` is `false`, refuses to overwrite an existing file or dangling symlink.
pub fn write_file_atomic(
    output: &Path,
    bytes: &[u8],
    protected_inputs: &[&Path],
    replace: bool,
) -> Result<()> {
    if output.try_exists()? {
        let target = output.canonicalize()?;
        for input in protected_inputs {
            if let Ok(protected) = input.canonicalize()
                && target == protected
            {
                return Err(FissionError::Unsupported(
                    "the output can't replace the open game or its data file".into(),
                ));
            }
        }
    }

    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    if replace {
        file.persist(output)
    } else {
        file.persist_noclobber(output)
    }
    .map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::{sanitize_file_stem, sound_export_name, write_file_atomic};

    #[test]
    fn exported_names_cannot_leave_the_folder() {
        assert_eq!(sanitize_file_stem("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(sanitize_file_stem("  a:b\n "), "a_b");
        assert_eq!(sanitize_file_stem("..."), "unnamed");
        assert_eq!(sound_export_name(7, "../hit?", "wav"), "0007__hit_.wav");
    }

    #[test]
    fn atomic_write_guards_protected_inputs_and_respects_noclobber() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("game.exe");
        fs::write(&input, b"game").unwrap();

        assert!(write_file_atomic(&input, b"nope", &[&input], true).is_err());
        assert_eq!(fs::read(&input).unwrap(), b"game");

        let out = dir.path().join("nested").join("out.bin");
        write_file_atomic(&out, b"first", &[&input], false).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"first");
        assert!(write_file_atomic(&out, b"second", &[&input], false).is_err());
        assert_eq!(fs::read(&out).unwrap(), b"first");
        write_file_atomic(&out, b"second", &[&input], true).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"second");
    }

    #[test]
    fn bare_relative_parent_resolves_to_dot() {
        let bare = Path::new("out.mfa");
        let parent = bare
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        assert_eq!(parent, Path::new("."));
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_honors_replace_flag() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("link.mfa");
        std::os::unix::fs::symlink("missing.mfa", &link).unwrap();

        assert!(write_file_atomic(&link, b"data", &[], false).is_err());
        assert!(link.is_symlink());

        write_file_atomic(&link, b"data", &[], true).unwrap();
        assert_eq!(fs::read(&link).unwrap(), b"data");
    }
}
