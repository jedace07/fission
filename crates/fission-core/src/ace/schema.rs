// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! TOML schemas for extensions whose binaries carry no titles.
//!
//! ```toml
//! extension = "kcini.mfx"
//!
//! [actions]
//! 0 = "Set current group to %0"
//! ```
//!
//! Keys are the extension's own zero-based numbers. Titles use the same placeholders as [`AceTitle`]
//! (`%0` is the first parameter). User schemas are read from `$FISSION_EXTENSIONS_DIR`, or from
//! `fission/extensions` inside the user data directory, as `<extension name>.toml`.
//!
//! [`AceTitle`]: super::AceTitle

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::LazyLock;

use serde::Deserialize;

use super::{ExtensionAceSchema, action_key, condition_key, expression_key};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SchemaFile {
    extension: String,
    /// Set when names were deduced from how games use the extension.
    #[serde(default)]
    inferred: bool,
    #[serde(default)]
    conditions: BTreeMap<String, String>,
    #[serde(default)]
    actions: BTreeMap<String, String>,
    #[serde(default)]
    expressions: BTreeMap<String, String>,
}

macro_rules! bundled {
    ($($file:literal),* $(,)?) => {
        &[$(($file, include_str!(concat!("../../data/extensions/", $file)))),*]
    };
}

const BUNDLED: &[(&str, &str)] = bundled![
    "android.toml",
    "chromasdk.toml",
    "darkscript.toml",
    "fontembed.toml",
    "ini++15.toml",
    "internallist.toml",
    "kcclock.toml",
    "kcedit.toml",
    "kcfile.toml",
    "kchisc.toml",
    "kcini.toml",
    "kclist.toml",
    "kcmouse.toml",
    "kcpica.toml",
    "kcwctrl.toml",
    "objresize.toml",
    "parser.toml",
];

static SCHEMAS: LazyLock<HashMap<String, ExtensionAceSchema>> = LazyLock::new(|| {
    BUNDLED
        .iter()
        .filter_map(|(_, text)| parse(text, "bundled").ok())
        .map(|s| (s.extension_name.to_ascii_lowercase(), s))
        .collect()
});

pub(super) fn bundled_schema(mfx_name: &str) -> Option<ExtensionAceSchema> {
    SCHEMAS.get(&mfx_name.to_ascii_lowercase()).cloned()
}

pub(super) fn user_schema(mfx_name: &str) -> Option<ExtensionAceSchema> {
    let stem = mfx_name.to_ascii_lowercase();
    let stem = stem.strip_suffix(".mfx").unwrap_or(&stem);
    // Extension names come from the opened file, so never let one address another directory.
    if stem.contains(['/', '\\']) || stem.starts_with('.') {
        return None;
    }
    let text = std::fs::read_to_string(user_directory()?.join(format!("{stem}.toml"))).ok()?;
    parse(&text, "user").ok()
}

fn user_directory() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("FISSION_EXTENSIONS_DIR") {
        return Some(dir.into());
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))?;
    Some(data.join("fission/extensions"))
}

fn parse(text: &str, origin: &str) -> Result<ExtensionAceSchema, String> {
    let file: SchemaFile = toml::from_str(text).map_err(|e| e.to_string())?;
    let keyed = |section: BTreeMap<String, String>, key: fn(usize) -> i16| {
        section
            .into_iter()
            .map(|(index, title)| {
                let index: u8 = index
                    .parse()
                    .map_err(|_| format!("bad ACE number {index}"))?;
                Ok((key(usize::from(index)), title))
            })
            .collect::<Result<HashMap<_, _>, String>>()
    };
    Ok(ExtensionAceSchema {
        extension_name: file.extension,
        source: if file.inferred {
            format!("{origin} (inferred)")
        } else {
            origin.to_string()
        },
        conditions: keyed(file.conditions, condition_key)?,
        actions: keyed(file.actions, action_key)?,
        expressions: keyed(file.expressions, expression_key)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_schema_parses_and_matches_its_file_name() {
        for (file, text) in BUNDLED {
            let schema = parse(text, "bundled").unwrap_or_else(|e| panic!("{file}: {e}"));
            let expected = file.replace(".toml", ".mfx");
            assert_eq!(schema.extension_name.to_ascii_lowercase(), expected);
            assert!(!schema.is_empty(), "{file} is empty");
        }
    }

    #[test]
    fn maps_numbers_to_event_keys() {
        let text = "extension = \"x.mfx\"\n[conditions]\n2 = \"Ready\"\n[actions]\n0 = \"Go %0\"\n";
        let schema = parse(text, "user").unwrap();
        assert_eq!(schema.conditions[&-83], "Ready");
        assert_eq!(schema.actions[&80], "Go %0");
    }
}
