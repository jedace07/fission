//! ACE titles from the JSON description that Edif and `DarkEdif` extensions embed.

use super::{ExtensionAceSchema, action_key, condition_key, expression_key};

/// Finds and parses an Edif JSON description inside a resource or a whole binary.
pub(super) fn schema_from_bytes(name: &str, bytes: &[u8]) -> Option<ExtensionAceSchema> {
    if !bytes.windows(12).any(|w| w == b"\"Conditions\"") {
        return None;
    }
    parse_edif_json(name, bytes).or_else(|| parse_edif_json(name, find_embedded_edif_json(bytes)?))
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

fn parse_edif_json(name: &str, bytes: &[u8]) -> Option<ExtensionAceSchema> {
    let text = std::str::from_utf8(bytes).ok()?;
    let cleaned = strip_relaxed_json(text.trim_matches(['\0', '\u{feff}']).trim());
    let parsed = serde_json::from_str::<serde_json::Value>(&cleaned).ok();
    // DarkEdif nests one description per language below the root.
    let root = parsed.as_ref().and_then(|root| {
        if root.get("Conditions").is_some() || root.get("Actions").is_some() {
            Some(root)
        } else {
            root.as_object()?
                .values()
                .find(|v| v.get("Conditions").is_some() || v.get("Actions").is_some())
        }
    });
    // Hand-edited descriptions are not always valid JSON, so fall back to scanning for titles.
    let titles = |section: &str| -> Vec<Option<String>> {
        if let Some(root) = root {
            root.get(section)
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|i| i.get("Title")?.as_str().map(ToString::to_string))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            extract_section_titles(&cleaned, &format!("\"{section}\""))
                .into_iter()
                .map(Some)
                .collect()
        }
    };
    let keyed = |section: &str, key: fn(usize) -> i16| {
        titles(section)
            .into_iter()
            .enumerate()
            .filter_map(|(i, title)| Some((key(i), title?)))
            .collect()
    };

    let schema = ExtensionAceSchema {
        extension_name: name.to_string(),
        source: "edif-json".to_string(),
        conditions: keyed("Conditions", condition_key),
        actions: keyed("Actions", action_key),
        expressions: keyed("Expressions", expression_key),
    };
    (!schema.is_empty()).then_some(schema)
}

/// Removes comments and trailing commas while leaving string contents untouched.
fn strip_relaxed_json(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_str = false;
    while let Some(c) = chars.next() {
        if in_str {
            out.push(c);
            match c {
                '\\' => out.extend(chars.next()),
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match (c, chars.peek()) {
            ('/', Some('/')) => while chars.next_if(|&c| c != '\n').is_some() {},
            ('/', Some('*')) => {
                chars.next();
                let mut prev = ' ';
                for c in chars.by_ref() {
                    if prev == '*' && c == '/' {
                        break;
                    }
                    prev = c;
                }
            }
            (']' | '}', _) => {
                out.truncate(out.trim_end().trim_end_matches(',').len());
                out.push(c);
            }
            _ => {
                in_str = c == '"';
                out.push(c);
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nested_language_and_relaxed_syntax() {
        let json = r#"{ // comment
            "English": {
                "About": { "Name": "caf\u00e9 // not a comment", },
                "Actions": [ { "Title": "Set %0 to %1" }, { "Title": "Clear" }, ],
                "Conditions": [ { "Title": "%o: Is ready" } ],
                "Expressions": [ { "Title": "Value(" } ] /* end */
            }
        }"#;
        let schema = schema_from_bytes("x.mfx", json.as_bytes()).unwrap();
        assert_eq!(schema.actions[&81], "Clear");
        assert_eq!(schema.conditions[&-81], "%o: Is ready");
        assert_eq!(schema.expressions[&80], "Value(");
    }

    #[test]
    fn finds_json_embedded_in_a_binary() {
        let mut blob = vec![0x90; 64];
        blob.extend(br#"{"About":{"Name":"x"},"Actions":[{"Title":"Go"}],"Conditions":[]}"#);
        blob.extend([0xCC; 16]);
        let schema = schema_from_bytes("x.mfx", &blob).unwrap();
        assert_eq!(schema.actions[&80], "Go");
    }
}
