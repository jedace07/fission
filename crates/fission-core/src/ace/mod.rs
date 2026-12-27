// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Names for actions, conditions, and expressions (ACEs).

mod builtin;
mod classic;
mod edif;
mod schema;
mod title;

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;

use builtin::{
    builtin_action_title, builtin_condition_title, builtin_expression_name, is_builtin_function,
};
pub use title::AceTitle;

use crate::ast::ExtensionInfo;
use crate::container::Container;
use crate::error::Result;

/// Object types from here on are extensions.
pub const FIRST_EXTENSION_TYPE: i16 = 32;
/// Extension-specific ACE numbers start here; lower ones are shared by every object.
const EXTENSION_BASE: i16 = 80;

const fn action_key(index: usize) -> i16 {
    EXTENSION_BASE + index as i16
}

const fn condition_key(index: usize) -> i16 {
    -EXTENSION_BASE - 1 - index as i16
}

const fn expression_key(index: usize) -> i16 {
    action_key(index)
}

/// Titles of one extension's ACEs, keyed by the number stored in events.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ExtensionAceSchema {
    pub extension_name: String,
    /// Where the titles came from; several origins are joined with ` + `.
    pub source: String,
    pub conditions: HashMap<i16, String>,
    pub actions: HashMap<i16, String>,
    pub expressions: HashMap<i16, String>,
}

impl ExtensionAceSchema {
    fn is_empty(&self) -> bool {
        self.conditions.is_empty() && self.actions.is_empty() && self.expressions.is_empty()
    }

    /// Adds entries this schema is missing.
    fn fill_from(&mut self, other: Self) {
        let before = self.len();
        let had_entries = !self.is_empty();
        for (mine, theirs) in [
            (&mut self.conditions, other.conditions),
            (&mut self.actions, other.actions),
            (&mut self.expressions, other.expressions),
        ] {
            for (num, title) in theirs {
                mine.entry(num).or_insert(title);
            }
        }
        if !had_entries {
            self.source = other.source;
        } else if self.len() > before {
            self.source = format!("{} + {}", self.source, other.source);
        }
    }

    fn len(&self) -> usize {
        self.conditions.len() + self.actions.len() + self.expressions.len()
    }
}

/// Resolves `(object_type, num)` pairs to names, combining the built-in tables with titles for the
/// project's extensions.
#[derive(Debug, Clone, Default)]
pub struct AceDatabase {
    /// Keyed by `ExtensionInfo::object_type` (`32 + handle`).
    extensions: HashMap<i16, ExtensionAceSchema>,
    /// Pre-parsed extension titles so event-sheet rendering avoids re-parsing on every lookup.
    parsed_conditions: HashMap<(i16, i16), AceTitle>,
    parsed_actions: HashMap<(i16, i16), AceTitle>,
    parsed_expressions: HashMap<(i16, i16), String>,
}

impl AceDatabase {
    /// Collects titles for every extension the project uses, without executing any Windows code.
    ///
    /// User-supplied TOML schemas win, then titles recovered from the extension binary itself, then
    /// the schemas bundled with Fission.
    #[must_use]
    pub fn from_container(container: &Container, extensions: &[ExtensionInfo]) -> Self {
        Self::build(extensions, |name| {
            schema_from_module(name, &container.find_module(name)?)
        })
    }

    /// Like [`from_container`](Self::from_container) for projects that come without their
    /// extension binaries. Those in `folder` are used when there is one.
    pub fn from_folder(extensions: &[ExtensionInfo], folder: Option<&Path>) -> Result<Self> {
        let mut modules = HashMap::new();
        if let Some(folder) = folder {
            for entry in std::fs::read_dir(folder)? {
                let path = entry?.path();
                if let Some(name) = path.file_name() {
                    modules.insert(name.to_string_lossy().to_lowercase(), path);
                }
            }
        }
        Ok(Self::build(extensions, |name| {
            let bytes = std::fs::read(modules.get(&name.to_lowercase())?).ok()?;
            schema_from_module(name, &bytes)
        }))
    }

    fn build(
        extensions: &[ExtensionInfo],
        extract: impl Fn(&str) -> Option<ExtensionAceSchema>,
    ) -> Self {
        let mut db = Self::default();
        for ext in extensions {
            let mfx_name = ext.module_name();
            let mut schema = schema::user_schema(&mfx_name).unwrap_or_default();
            schema.extension_name.clone_from(&mfx_name);
            let extracted = extract(&mfx_name);
            for source in [extracted, schema::bundled_schema(&mfx_name)]
                .into_iter()
                .flatten()
            {
                schema.fill_from(source);
            }
            if !schema.is_empty() {
                for (&num, title) in &schema.conditions {
                    db.parsed_conditions
                        .insert((ext.object_type, num), AceTitle::parse(title));
                }
                for (&num, title) in &schema.actions {
                    db.parsed_actions
                        .insert((ext.object_type, num), AceTitle::parse(title));
                }
                for (&num, title) in &schema.expressions {
                    db.parsed_expressions
                        .insert((ext.object_type, num), AceTitle::parse(title).label());
                }
                db.extensions.insert(ext.object_type, schema);
            }
        }
        db
    }

    #[must_use]
    pub fn extension_schemas(&self) -> &HashMap<i16, ExtensionAceSchema> {
        &self.extensions
    }

    #[must_use]
    pub fn condition_title(&self, object_type: i16, num: i16) -> Option<Cow<'_, AceTitle>> {
        if let Some(title) = self.parsed_conditions.get(&(object_type, num)) {
            return Some(Cow::Borrowed(title));
        }
        builtin_condition_title(object_type, num).map(|raw| Cow::Owned(AceTitle::parse(raw)))
    }

    #[must_use]
    pub fn action_title(&self, object_type: i16, num: i16) -> Option<Cow<'_, AceTitle>> {
        if let Some(title) = self.parsed_actions.get(&(object_type, num)) {
            return Some(Cow::Borrowed(title));
        }
        builtin_action_title(object_type, num).map(|raw| Cow::Owned(AceTitle::parse(raw)))
    }

    #[must_use]
    pub fn condition_name(&self, object_type: i16, num: i16) -> Option<String> {
        Some(self.condition_title(object_type, num)?.label())
    }

    #[must_use]
    pub fn action_name(&self, object_type: i16, num: i16) -> Option<String> {
        Some(self.action_title(object_type, num)?.label())
    }

    #[must_use]
    pub fn expression_name(&self, object_type: i16, num: i16) -> Option<&str> {
        self.parsed_expressions
            .get(&(object_type, num))
            .map(String::as_str)
            .or_else(|| builtin_expression_name(object_type, num))
    }

    /// Whether an expression takes arguments, or `None` when it is unknown.
    #[must_use]
    pub fn is_function(&self, object_type: i16, num: i16) -> Option<bool> {
        if let Some(schema) = self.extensions.get(&object_type)
            && let Some(title) = schema.expressions.get(&num)
        {
            return Some(title.trim_end().ends_with('('));
        }
        builtin_expression_name(object_type, num)?;
        Some(is_builtin_function(object_type, num))
    }
}

fn schema_from_module(name: &str, bytes: &[u8]) -> Option<ExtensionAceSchema> {
    edif::schema_from_bytes(name, bytes).or_else(|| classic::schema_from_pe(name, bytes))
}
