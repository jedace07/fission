use std::collections::HashMap;

use pelite::PeFile;
use serde::Serialize;

use crate::ast::ExtensionInfo;
use crate::container::Container;

/// Resolved ACE (Action / Condition / Expression) schemas for a single `.mfx` extension.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ExtensionAceSchema {
    pub extension_name: String,
    pub source: String,
    pub conditions: HashMap<i16, String>,
    pub actions: HashMap<i16, String>,
    pub expressions: HashMap<i16, String>,
}

/// Registry resolving numeric `(object_type, num)` pairs to human-readable ACE names,
/// combining built-in Clickteam Fusion tables with PE-extracted `.mfx` metadata.
#[derive(Debug, Clone, Default)]
pub struct AceDatabase {
    /// Keyed by `ExtensionInfo::object_type` (`32 + handle`).
    extensions: HashMap<i16, ExtensionAceSchema>,
}

impl AceDatabase {
    /// Builds an `AceDatabase` by scanning any bundled `.mfx` DLLs in `PackData`
    /// using pure-Rust PE inspection (`pelite`) — never executing any Windows code.
    #[must_use]
    pub fn from_container(container: &Container, extensions: &[ExtensionInfo]) -> Self {
        let mut db = Self::default();
        for ext in extensions {
            let mfx_name = if ext.name.to_ascii_lowercase().ends_with(".mfx") {
                ext.name.clone()
            } else {
                format!("{}.mfx", ext.name)
            };

            if let Some(packed) = container.find_packed_file(&mfx_name)
                && let Ok(bytes) = container.extract_packed_file(packed)
                && let Some(schema) = extract_mfx_schema(&mfx_name, &bytes)
            {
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
    pub fn condition_name(&self, object_type: i16, num: i16) -> Option<String> {
        if object_type >= 32
            && let Some(ext) = self.extensions.get(&object_type)
            && let Some(name) = ext.conditions.get(&num)
        {
            return Some(name.clone());
        }
        builtin_condition_name(object_type, num).map(ToString::to_string)
    }

    #[must_use]
    pub fn action_name(&self, object_type: i16, num: i16) -> Option<String> {
        if object_type >= 32
            && let Some(ext) = self.extensions.get(&object_type)
            && let Some(name) = ext.actions.get(&num)
        {
            return Some(name.clone());
        }
        builtin_action_name(object_type, num).map(ToString::to_string)
    }

    #[must_use]
    pub fn expression_name(&self, object_type: i16, num: i16) -> Option<String> {
        if object_type >= 32
            && let Some(ext) = self.extensions.get(&object_type)
            && let Some(name) = ext.expressions.get(&num)
        {
            return Some(name.clone());
        }
        builtin_expression_name(object_type, num).map(ToString::to_string)
    }
}

/// Extracts Edif/DarkEdif JSON metadata from a PE `.mfx` binary safely via `pelite`
/// (with a fallback scan for embedded JSON resource payloads).
fn extract_mfx_schema(name: &str, pe_bytes: &[u8]) -> Option<ExtensionAceSchema> {
    if let Ok(pe) = PeFile::from_bytes(pe_bytes)
        && let Ok(resources) = pe.resources()
    {
        // Search custom PE resources (e.g., EDIF JSON stored in `EXT_JSON` or `RCDATA`).
        if let Some(schema) = scan_pe_resources_for_edif(name, resources) {
            return Some(schema);
        }
    }

    // Fallback: look for an embedded Edif JSON object containing `"Actions"` / `"Conditions"`.
    if let Some(json_slice) = find_embedded_edif_json(pe_bytes)
        && let Some(schema) = parse_edif_json(name, "embedded-edif-json", json_slice)
    {
        return Some(schema);
    }

    None
}

fn scan_pe_resources_for_edif(
    name: &str,
    resources: pelite::resources::Resources<'_>,
) -> Option<ExtensionAceSchema> {
    let root = resources.root().ok()?;
    for entry in root.entries() {
        let Ok(pelite::resources::Entry::Directory(type_dir)) = entry.entry() else {
            continue;
        };
        for item in type_dir.entries() {
            let Ok(pelite::resources::Entry::Directory(id_dir)) = item.entry() else {
                continue;
            };
            for lang in id_dir.entries() {
                let Ok(pelite::resources::Entry::DataEntry(data_entry)) = lang.entry() else {
                    continue;
                };
                let Ok(bytes) = data_entry.bytes() else {
                    continue;
                };
                if bytes.len() > 32
                    && bytes.len() < 4 * 1024 * 1024
                    && bytes.windows(12).any(|w| w == b"\"Conditions\"")
                    && let Some(schema) = parse_edif_json(name, "pe-resource-edif-json", bytes)
                {
                    return Some(schema);
                }
            }
        }
    }
    None
}

fn find_embedded_edif_json(bytes: &[u8]) -> Option<&[u8]> {
    let marker = bytes.windows(12).position(|w| w == b"\"Conditions\"")?;
    // Walk backward up to 128 KB looking for the root `{` that starts an Edif schema
    // (typically contains `"About"` or `"Identifier"` before `"Actions"` / `"Conditions"`).
    let search_start = marker.saturating_sub(128 * 1024);
    let window = &bytes[search_start..marker];

    // Prefer a `{` shortly before `"About"` or `"Identifier"`, otherwise try enclosing `{` candidates.
    let anchor = window
        .windows(7)
        .rposition(|w| w == b"\"About\"")
        .or_else(|| window.windows(12).rposition(|w| w == b"\"Identifier\""))
        .map_or(marker, |rel| search_start + rel);

    let open = bytes[search_start..anchor]
        .iter()
        .rposition(|&b| b == b'{')?
        + search_start;

    // Brace-match forward respecting JSON strings.
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    for (rel, &b) in bytes[open..].iter().enumerate() {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&bytes[open..=open + rel]);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_edif_json(name: &str, source: &str, bytes: &[u8]) -> Option<ExtensionAceSchema> {
    let text = std::str::from_utf8(bytes).ok()?.trim_matches('\0').trim();
    let cleaned = strip_relaxed_json(text);

    let mut schema = ExtensionAceSchema {
        extension_name: name.to_string(),
        source: source.to_string(),
        ..Default::default()
    };

    if let Ok(root) = serde_json::from_str::<serde_json::Value>(&cleaned)
        && let Some(obj) = root.as_object()
    {
        if let Some(arr) = obj.get("Conditions").and_then(serde_json::Value::as_array) {
            for (i, item) in arr.iter().enumerate() {
                if let Some(title) = item.get("Title").and_then(serde_json::Value::as_str) {
                    let idx = i as i16;
                    schema.conditions.insert(80 + idx, title.to_string());
                    schema.conditions.insert(-81 - idx, title.to_string());
                }
            }
        }
        if let Some(arr) = obj.get("Actions").and_then(serde_json::Value::as_array) {
            for (i, item) in arr.iter().enumerate() {
                if let Some(title) = item.get("Title").and_then(serde_json::Value::as_str) {
                    schema.actions.insert(80 + i as i16, title.to_string());
                }
            }
        }
        if let Some(arr) = obj.get("Expressions").and_then(serde_json::Value::as_array) {
            for (i, item) in arr.iter().enumerate() {
                if let Some(title) = item.get("Title").and_then(serde_json::Value::as_str) {
                    schema.expressions.insert(80 + i as i16, title.to_string());
                }
            }
        }
    } else {
        // Fallback tolerant extractor for Edif JSON files with hand-edited syntax quirks
        // (missing commas between objects, trailing commas, comments).
        for (i, title) in extract_section_titles(&cleaned, "\"Conditions\"")
            .into_iter()
            .enumerate()
        {
            let idx = i as i16;
            schema.conditions.insert(80 + idx, title.clone());
            schema.conditions.insert(-81 - idx, title);
        }
        for (i, title) in extract_section_titles(&cleaned, "\"Actions\"")
            .into_iter()
            .enumerate()
        {
            schema.actions.insert(80 + i as i16, title);
        }
        for (i, title) in extract_section_titles(&cleaned, "\"Expressions\"")
            .into_iter()
            .enumerate()
        {
            schema.expressions.insert(80 + i as i16, title);
        }
    }

    if schema.conditions.is_empty() && schema.actions.is_empty() && schema.expressions.is_empty() {
        return None;
    }
    Some(schema)
}

fn strip_relaxed_json(input: &str) -> String {
    // Strip // and /* */ comments while preserving string contents.
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_str = false;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            out.push(b as char);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
            out.push('"');
            i += 1;
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            out.push(b as char);
            i += 1;
        }
    }
    out
}

fn extract_section_titles(text: &str, section_key: &str) -> Vec<String> {
    let Some(pos) = text.find(section_key) else {
        return Vec::new();
    };
    let rest = &text[pos + section_key.len()..];
    let Some(arr_start) = rest.find('[') else {
        return Vec::new();
    };
    let arr_slice = &rest[arr_start..];

    // Match top-level array `[ ... ]` respecting strings.
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    let mut end = arr_slice.len();
    for (idx, b) in arr_slice.bytes().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    end = idx + 1;
                    break;
                }
            }
            _ => {}
        }
    }

    let body = &arr_slice[..end];
    let mut titles = Vec::new();
    let mut cursor = body;
    while let Some(tpos) = cursor.find("\"Title\"") {
        let after = &cursor[tpos + 7..];
        let Some(colon) = after.find(':') else {
            break;
        };
        let after_colon = after[colon + 1..].trim_start();
        if let Some(stripped) = after_colon.strip_prefix('"') {
            let mut val = String::new();
            let mut esc_c = false;
            let mut consumed = 0;
            for (ci, ch) in stripped.char_indices() {
                consumed = ci + ch.len_utf8();
                if esc_c {
                    val.push(ch);
                    esc_c = false;
                } else if ch == '\\' {
                    esc_c = true;
                } else if ch == '"' {
                    break;
                } else {
                    val.push(ch);
                }
            }
            titles.push(val);
            cursor = &stripped[consumed..];
        } else {
            cursor = after_colon;
        }
    }
    titles
}

/// Built-in Clickteam Fusion condition names.
#[must_use]
pub fn builtin_condition_name(object_type: i16, num: i16) -> Option<&'static str> {
    match (object_type, num) {
        // Special (-1)
        (-1, -1) => Some("Always"),
        (-1, -2) => Some("Never"),
        (-1, -3) => Some("Compare Two General Values"),
        (-1, -4) => Some("Restrict Actions"),
        (-1, -5) => Some("Repeat While"),
        (-1, -6) => Some("Only One Action When Event Loops"),
        (-1, -7) => Some("Run This Event Once"),
        (-1, -8) => Some("Compare Global Value"),
        (-1, -9) => Some("Compare Global String"),
        (-1, -10) => Some("Group Start"),
        (-1, -11) => Some("Group End"),
        (-1, -12) => Some("Group Is Activated"),
        (-1, -16) => Some("On Loop"),
        (-1, -24) => Some("OR (Filtered)"),
        (-1, -25) => Some("OR (Logical)"),
        (-1, -26) => Some("Chance (X out of Y)"),
        (-1, -39..=-28) => Some("Compare Global Value (Optimized)"),
        (-1, -43) => Some("Child Event"),

        // Sound (-2)
        (-2, -1) => Some("Specific Sample Is Not Playing"),
        (-2, -2) => Some("Specific Music Is Not Playing"),
        (-2, -3) => Some("No Sample Is Playing"),
        (-2, -4) => Some("No Music Is Playing"),
        (-2, -6) => Some("Channel Is Not Playing"),

        // Storyboard (-3)
        (-3, -1) => Some("Start of Frame"),
        (-3, -2) => Some("End of Frame"),
        (-3, -3) => Some("End of Application"),
        (-3, -4) => Some("Previous Frame"),
        (-3, -7) => Some("Is Ladder"),
        (-3, -8) => Some("Is Obstacle"),

        // Timer (-4)
        (-4, -1) => Some("Timer Equals"),
        (-4, -2) => Some("Timer Is Greater Than"),
        (-4, -3) => Some("Timer Is Less Than"),
        (-4, -4) => Some("Every"),
        (-4, -7) => Some("Every (Expression)"),
        (-4, -8) => Some("On Timer Event"),

        // Keyboard / Mouse (-6)
        (-6, -1) => Some("Upon Pressing a Key"),
        (-6, -2) => Some("Repeat While Key Is Pressed"),
        (-6, -3) => Some("Upon Pressing Any Key"),
        (-6, -4) => Some("Mouse Pointer Is Over Object"),
        (-6, -5) => Some("User Clicks"),
        (-6, -6) => Some("User Clicks Within Zone"),
        (-6, -7) => Some("User Clicks On Object"),
        (-6, -8) => Some("Repeat While Mouse Key Is Pressed"),
        (-6, -9) => Some("On Mouse Wheel Up"),
        (-6, -10) => Some("On Mouse Wheel Down"),

        // Player (-7)
        (-7, -1) => Some("Compare Score"),
        (-7, -2) => Some("Compare Number of Lives"),
        (-7, -3) => Some("Joystick Moved"),
        (-7, -4) => Some("Button Pressed"),

        // Common object conditions (type >= 2)
        (t, -1) if t >= 2 => Some("Compare X Position"),
        (t, -2) if t >= 2 => Some("Compare Y Position"),
        (t, -4) if t >= 2 => Some("Is Overlapping Object"),
        (t, -7) if t >= 2 => Some("Compare Speed"),
        (t, -10) if t >= 2 => Some("Object Enters Play Area"),
        (t, -11) if t >= 2 => Some("Object Leaves Play Area"),
        (t, -12) if t >= 2 => Some("Position Test"),
        (t, -14) if t >= 2 => Some("Collision With Object"),
        (t, -17) if t >= 2 => Some("Animation Has Finished"),
        (t, -18) if t >= 2 => Some("Compare Current Frame"),
        (t, -20) if t >= 2 => Some("Is Visible"),
        (t, -23) if t >= 2 => Some("Collision With Backdrop"),
        (t, -24) if t >= 2 => Some("Flag Is Off"),
        (t, -25) if t >= 2 => Some("Flag Is On"),
        (t, -26) if t >= 2 => Some("Compare Fixed Value"),
        (t, -27) if t >= 2 => Some("Compare Alterable Value"),
        (t, -28) if t >= 2 => Some("Is Facing Direction"),
        (t, -29) if t >= 2 => Some("Is Visible"),
        (t, -30) if t >= 2 => Some("Animation Is Playing"),
        (t, -32) if t >= 2 => Some("Compare Number of Objects"),
        (t, -34) if t >= 2 => Some("Pick Random Object"),
        (t, -36) if t >= 2 => Some("Compare Alterable String"),
        (t, -41) if t >= 2 => Some("On Each Object (ForEach)"),
        (t, -42 | -43) if t >= 2 => Some("Compare Alterable Value (Optimized)"),

        // Counter (7)
        (7, -81) => Some("Compare Counter to Value"),

        _ => None,
    }
}

/// Built-in Clickteam Fusion action names.
#[must_use]
pub fn builtin_action_name(object_type: i16, num: i16) -> Option<&'static str> {
    match (object_type, num) {
        // Special (-1)
        (-1, 3) => Some("Set Global Value"),
        (-1, 4) => Some("Subtract From Global Value"),
        (-1, 5) => Some("Add To Global Value"),
        (-1, 6) => Some("Activate Group"),
        (-1, 7) => Some("Deactivate Group"),
        (-1, 14) => Some("Start Loop"),
        (-1, 15) => Some("Stop Loop"),
        (-1, 16) => Some("Set Loop Index"),
        (-1, 17) => Some("Set Random Generator Seed"),
        (-1, 19) => Some("Set Global String"),
        (-1, 20) => Some("Copy Text To Clipboard"),
        (-1, 21) => Some("Execute External Program"),
        (-1, 26) => Some("Set Global Value (Int)"),
        (-1, 27) => Some("Add To Global Value (Int)"),
        (-1, 28) => Some("Subtract From Global Value (Int)"),
        (-1, 44) => Some("Break"),

        // Sound (-2)
        (-2, 0) => Some("Play Sample"),
        (-2, 1) => Some("Stop All Samples"),
        (-2, 2) => Some("Play Music"),
        (-2, 3) => Some("Stop Music"),
        (-2, 4) => Some("Play and Loop Sample"),
        (-2, 6) => Some("Stop Specific Sample"),
        (-2, 7) => Some("Pause Specific Sample"),
        (-2, 8) => Some("Resume Specific Sample"),
        (-2, 13) => Some("Play Sample On Specific Channel"),
        (-2, 14) => Some("Play and Loop Sample On Specific Channel"),
        (-2, 17) => Some("Stop Channel"),
        (-2, 20) => Some("Set Channel Volume"),
        (-2, 21) => Some("Set Channel Pan"),
        (-2, 22) => Some("Set Sample Volume"),
        (-2, 24) => Some("Set Main Volume"),
        (-2, 27) => Some("Set Channel Frequency"),
        (-2, 28) => Some("Set Sample Frequency"),
        (-2, 33) => Some("Play Sample File On Channel"),
        (-2, 34) => Some("Play and Loop Sample File On Channel"),

        // Storyboard (-3)
        (-3, 0) => Some("Next Frame"),
        (-3, 1) => Some("Previous Frame"),
        (-3, 2) => Some("Jump To Frame"),
        (-3, 4) => Some("End Application"),
        (-3, 5) => Some("Restart Application"),
        (-3, 6) => Some("Restart Current Frame"),
        (-3, 7) => Some("Center Display At"),
        (-3, 8) => Some("Center Horizontal Position"),
        (-3, 9) => Some("Center Vertical Position"),
        (-3, 18) => Some("Set Frame Rate"),
        (-3, 22) => Some("Set Frame Effect"),
        (-3, 24) => Some("Set Frame Effect Parameter"),

        // Timer (-4)
        (-4, 0) => Some("Set Timer"),
        (-4, 2) => Some("Fire Event After Delay"),
        (-4, 3) => Some("Fire Event Every"),

        // Create (-5)
        (-5, 0) => Some("Create Object"),
        (-5, 1) => Some("Create Object At"),
        (-5, 2) => Some("Create Object By Name"),

        // Keyboard / Mouse (-6)
        (-6, 0) => Some("Hide Mouse Pointer"),
        (-6, 1) => Some("Show Mouse Pointer"),

        // Common object actions (type >= 2)
        (t, 1) if t >= 2 => Some("Set Position"),
        (t, 2) if t >= 2 => Some("Set X Coordinate"),
        (t, 3) if t >= 2 => Some("Set Y Coordinate"),
        (t, 4) if t >= 2 => Some("Stop Movement"),
        (t, 5) if t >= 2 => Some("Start Movement"),
        (t, 6) if t >= 2 => Some("Set Speed"),
        (t, 9) if t >= 2 => Some("Bounce"),
        (t, 14) if t >= 2 => Some("Set Direction"),
        (t, 16) if t >= 2 => Some("Look In Direction Of"),
        (t, 17) if t >= 2 => Some("Change Animation Sequence"),
        (t, 18) if t >= 2 => Some("Change Animation Direction"),
        (t, 19) if t >= 2 => Some("Change Animation Speed"),
        (t, 20) if t >= 2 => Some("Restore Animation Sequence"),
        (t, 23) if t >= 2 => Some("Force Animation Frame"),
        (t, 24) if t >= 2 => Some("Destroy"),
        (t, 26) if t >= 2 => Some("Make Invisible"),
        (t, 27) if t >= 2 => Some("Reappear"),
        (t, 31) if t >= 2 => Some("Set Alterable Value"),
        (t, 32) if t >= 2 => Some("Add To Alterable Value"),
        (t, 33) if t >= 2 => Some("Subtract From Alterable Value"),
        (t, 34) if t >= 2 => Some("Spread Value"),
        (t, 35) if t >= 2 => Some("Set Flag On"),
        (t, 36) if t >= 2 => Some("Set Flag Off"),
        (t, 37) if t >= 2 => Some("Toggle Flag"),
        (t, 38) if t >= 2 => Some("Set Semi-Transparency"),
        (t, 39) if t >= 2 => Some("Set Alterable String"),
        (t, 40) if t >= 2 => Some("Bring To Front"),
        (t, 41) if t >= 2 => Some("Bring To Back"),
        (t, 42) if t >= 2 => Some("Move Behind Object"),
        (t, 43) if t >= 2 => Some("Move In Front Of Object"),
        (t, 44) if t >= 2 => Some("Move To Layer"),
        (t, 45) if t >= 2 => Some("Set Effect"),
        (t, 46) if t >= 2 => Some("Set Effect Parameter"),
        (t, 47) if t >= 2 => Some("Set Alpha Blending Coefficient"),
        (t, 48) if t >= 2 => Some("Set RGB Coefficient"),
        (t, 52) if t >= 2 => Some("Start ForEach Loop"),

        // Active (2) specific
        (2, 64) => Some("Set Effect Parameter"),
        (2, 80 | 85) => Some("Set Scale"),
        (2, 81 | 86) => Some("Set X Scale"),
        (2, 82 | 87) => Some("Set Y Scale"),
        (2, 83) => Some("Set Angle"),

        // String (3)
        (3, 80) => Some("Erase Text"),
        (3, 81) => Some("Display Text"),
        (3, 84 | 88) => Some("Set Alterable String (Text)"),

        // Counter (7)
        (7, 80) => Some("Set Counter"),
        (7, 81) => Some("Add To Counter"),
        (7, 82) => Some("Subtract From Counter"),
        (7, 83) => Some("Set Minimum Value"),
        (7, 84) => Some("Set Maximum Value"),

        _ => None,
    }
}

/// Built-in Clickteam Fusion expression names & operators.
#[must_use]
pub fn builtin_expression_name(object_type: i16, num: i16) -> Option<&'static str> {
    match (object_type, num) {
        // Expression punctuation & operators
        (-1 | 0, -1) => Some("("),
        (-1 | 0, -2) => Some(")"),
        (-1 | 0, -3) => Some(","),
        (0, 2) => Some("+"),
        (0, 4) => Some("-"),
        (0, 6) => Some("*"),
        (0, 8) => Some("/"),
        (0, 10) => Some("mod"),
        (0, 12) => Some("pow"),
        (0, 14) => Some("AND"),
        (0, 16) => Some("OR"),
        (0, 18) => Some("XOR"),

        // Special (-1)
        (-1, 1) => Some("Random("),
        (-1, 2) => Some("GlobalValue("),
        (-1, 4) => Some("Str$("),
        (-1, 5) => Some("Val("),
        (-1, 6) => Some("Appdrive$"),
        (-1, 7) => Some("Appdir$"),
        (-1, 8) => Some("Apppath$"),
        (-1, 9) => Some("Appname$"),
        (-1, 10) => Some("Sin("),
        (-1, 11) => Some("Cos("),
        (-1, 12) => Some("Tan("),
        (-1, 13) => Some("Sqr("),
        (-1, 14) => Some("Log("),
        (-1, 15) => Some("Ln("),
        (-1, 16) => Some("Hex$("),
        (-1, 17) => Some("Bin$("),
        (-1, 18) => Some("Exp("),
        (-1, 19) => Some("Left$("),
        (-1, 20) => Some("Right$("),
        (-1, 21) => Some("Mid$("),
        (-1, 22) => Some("Len("),
        (-1, 24) => Some("GlobalValue"),
        (-1, 28) => Some("Int("),
        (-1, 29) => Some("Abs("),
        (-1, 30) => Some("Ceil("),
        (-1, 31) => Some("Floor("),
        (-1, 32) => Some("Round("),
        (-1, 33) => Some("GetRGB("),
        (-1, 34) => Some("GetRed("),
        (-1, 35) => Some("GetGreen("),
        (-1, 36) => Some("GetBlue("),
        (-1, 37) => Some("LoopIndex("),
        (-1, 38) => Some("NewLine$"),
        (-1, 40) => Some("Min("),
        (-1, 41) => Some("Max("),
        (-1, 46) => Some("LoopIndex"),
        (-1, 48) => Some("GlobalValueByIdx("),
        (-1, 49) => Some("GlobalStringByIdx("),
        (-1, 50) => Some("GlobalString"),
        (-1, 51) => Some("Lower$("),
        (-1, 52) => Some("Upper$("),
        (-1, 53) => Some("Find("),
        (-1, 54) => Some("ReverseFind("),
        (-1, 61 | 65) => Some("RRandom("),
        (-1, 62) => Some("Range("),

        // Sound (-2)
        (-2, 0) => Some("MainVolume"),
        (-2, 2) => Some("ChannelVolume("),
        (-2, 3) => Some("ChannelPan("),
        (-2, 4) => Some("ChannelPosition("),
        (-2, 5) => Some("ChannelDuration("),
        (-2, 6) => Some("ChannelFrequency("),

        // Storyboard (-3)
        (-3, 0) => Some("Frame"),
        (-3, 1) => Some("FrameWidth"),
        (-3, 2) => Some("FrameHeight"),
        (-3, 4) => Some("XLeftFrame"),
        (-3, 5) => Some("XRightFrame"),
        (-3, 6) => Some("YTopFrame"),
        (-3, 7) => Some("YBottomFrame"),
        (-3, 10) => Some("FrameRate"),

        // Timer (-4)
        (-4, 0) => Some("timer"),
        (-4, 1) => Some("hundredths"),
        (-4, 2) => Some("seconds"),
        (-4, 3) => Some("minutes"),
        (-4, 4) => Some("hours"),

        // Keyboard / Mouse (-6)
        (-6, 0) => Some("XMouse"),
        (-6, 1) => Some("YMouse"),

        // Common object expressions (type >= 2)
        (t, 1) if t >= 2 => Some("Y"),
        (t, 2) if t >= 2 => Some("ImageFrame"),
        (t, 3) if t >= 2 => Some("Speed"),
        (t, 6) if t >= 2 => Some("Dir"),
        (t, 11) if t >= 2 => Some("X"),
        (t, 14) if t >= 2 => Some("AnimNumber"),
        (t, 16) if t >= 2 => Some("AltVal"),
        (t, 17) if t >= 2 => Some("AltStr"),
        (t, 18) if t >= 2 => Some("Fixed"),
        (t, 19) if t >= 2 => Some("Flag"),
        (t, 20) if t >= 2 => Some("AlphaCoef"),
        (t, 21) if t >= 2 => Some("RGBCoef"),
        (t, 22) if t >= 2 => Some("Layer"),
        (t, 27) if t >= 2 => Some("XScale"),
        (t, 28) if t >= 2 => Some("YScale"),
        (t, 29) if t >= 2 => Some("Angle"),
        (t, 34) if t >= 2 => Some("NObjects"),
        (t, 44) if t >= 2 => Some("AltValN("),
        (t, 45) if t >= 2 => Some("AltStrN("),

        // Counter (7)
        (7, 80) => Some("value"),
        (7, 81) => Some("min"),
        (7, 82) => Some("max"),

        // String (3)
        (3, 80) => Some("string$"),

        _ => None,
    }
}
