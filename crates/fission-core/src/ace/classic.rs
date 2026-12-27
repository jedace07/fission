// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! ACE titles from classic SDK extensions, recovered statically from the PE file.
//!
//! The Fusion extension SDK keeps one `short` array per ACE kind, with titles in the module's
//! `RT_STRING` table. Two record layouts exist, both starting with
//! `menu id, title string id, code, flags`:
//!
//! - Current: a parameter count, the parameter types, then the parameter title ids. Codes count up
//!   from zero.
//! - Older: always two parameter types and two title ids. Codes start at zero but may be reordered.
//!
//! Runtime builds usually make the accessor functions return nothing, but the arrays and strings are
//! still there, so this scans the data sections for them instead of following exports.

use std::collections::{HashMap, HashSet};

use pelite::PeFile;
use pelite::image::IMAGE_SCN_MEM_EXECUTE;
use pelite::resources::{Entry, Name};

use super::{ExtensionAceSchema, action_key, condition_key, expression_key};

const RT_STRING: u32 = 6;
const RECORD_HEADER: usize = 10;
const MAX_PARAMETERS: usize = 16;
const FIXED_RECORD: usize = 16;

pub(super) fn schema_from_pe(name: &str, pe_bytes: &[u8]) -> Option<ExtensionAceSchema> {
    let pe = PeFile::from_bytes(pe_bytes).ok()?;
    let strings = read_string_table(pe)?;
    let mut tables = Vec::new();
    for section in pe.section_headers() {
        if (section.Characteristics & IMAGE_SCN_MEM_EXECUTE) != 0 {
            continue;
        }
        if let Ok(data) = pe.get_section_bytes(section) {
            find_tables(data, &strings, &mut tables);
        }
    }
    let schema = assign_tables(name, tables);
    (!schema.is_empty()).then_some(schema)
}

/// Reads every `RT_STRING` block into a map keyed by string id.
fn read_string_table(pe: PeFile<'_>) -> Option<HashMap<u16, String>> {
    let root = pe.resources().ok()?.root().ok()?;
    let mut strings = HashMap::new();
    for kind in root.entries() {
        if !matches!(kind.name(), Ok(Name::Id(RT_STRING))) {
            continue;
        }
        let Ok(Entry::Directory(blocks)) = kind.entry() else {
            continue;
        };
        for block in blocks.entries() {
            let (Ok(Name::Id(block_id)), Ok(Entry::Directory(languages))) =
                (block.name(), block.entry())
            else {
                continue;
            };
            let Some(Ok(Entry::DataEntry(data))) = languages.entries().next().map(|l| l.entry())
            else {
                continue;
            };
            if let Ok(bytes) = data.bytes() {
                read_string_block(block_id, bytes, &mut strings);
            }
        }
    }
    (!strings.is_empty()).then_some(strings)
}

/// A string block holds 16 length-prefixed UTF-16 strings starting at id `(block - 1) * 16`.
fn read_string_block(block_id: u32, bytes: &[u8], strings: &mut HashMap<u16, String>) {
    let first = block_id.saturating_sub(1) * 16;
    let mut units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| u16::from_le_bytes(b));
    for id in first..first + 16 {
        let Some(len) = units.next() else { return };
        let text: Vec<u16> = units.by_ref().take(usize::from(len)).collect();
        if len != 0
            && let Ok(id) = u16::try_from(id)
        {
            strings.insert(id, String::from_utf16_lossy(&text));
        }
    }
}

/// ACE codes with their titles, in file order.
type Table = Vec<(u16, Option<String>)>;

fn find_tables(data: &[u8], strings: &HashMap<u16, String>, tables: &mut Vec<Table>) {
    let mut offset = 0;
    while offset + RECORD_HEADER <= data.len() {
        let rest = &data[offset..];
        let (current, older) = (read_table(rest, strings), read_fixed_table(rest, strings));
        // The current layout checks more fields, so a plausible match there wins.
        let (table, len) = if is_plausible(&current.0) || older.0.len() < 2 {
            current
        } else {
            older
        };
        if is_plausible(&table) {
            tables.push(table);
            offset += len;
        } else {
            offset += 2;
        }
    }
}

fn read_word(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*data.get(at)?, *data.get(at + 1)?]))
}

/// Reads consecutive records with codes 0, 1, 2, ... and returns them with their byte length.
fn read_table(data: &[u8], strings: &HashMap<u16, String>) -> (Table, usize) {
    let mut table = Table::new();
    let mut offset = 0;
    while let (Some(title), Some(code), Some(params)) = (
        read_word(data, offset + 2),
        read_word(data, offset + 4),
        read_word(data, offset + 8),
    ) {
        let params = usize::from(params);
        if usize::from(code) != table.len() || params > MAX_PARAMETERS {
            break;
        }
        table.push((code, strings.get(&title).cloned()));
        offset += RECORD_HEADER + params * 4;
    }
    (table, offset)
}

/// Reads consecutive fixed-size records. Code zero opens a table, so its next occurrence ends it.
fn read_fixed_table(data: &[u8], strings: &HashMap<u16, String>) -> (Table, usize) {
    let mut table = Table::new();
    for record in data.as_chunks::<FIXED_RECORD>().0 {
        let (Some(title), Some(code)) = (read_word(record, 2), read_word(record, 4)) else {
            break;
        };
        let Some(title) = strings.get(&title) else {
            break;
        };
        let expected = if table.is_empty() {
            code == 0
        } else {
            code != 0 && code < 256 && table.iter().all(|(seen, _)| *seen != code)
        };
        if !expected {
            break;
        }
        table.push((code, Some(title.clone())));
    }
    let len = table.len() * FIXED_RECORD;
    (table, len)
}

fn titles(table: &Table) -> impl Iterator<Item = &str> {
    table.iter().filter_map(|(_, title)| title.as_deref())
}

fn is_plausible(table: &Table) -> bool {
    match table.as_slice() {
        [] => false,
        // A single matching record is weak evidence, so also require it to look like a title.
        [(_, only)] => only
            .as_ref()
            .is_some_and(|t| is_condition_title(t) || is_expression_title(t)),
        // Real titles are nearly all present and, apart from retired entries, all different.
        _ => {
            let distinct = titles(table).collect::<HashSet<_>>().len();
            titles(table).count() * 5 >= table.len() * 4
                && distinct * 2 > table.len()
                && (table.len() > 2 || table.iter().all(looks_like_title))
        }
    }
}

fn looks_like_title((_, title): &(u16, Option<String>)) -> bool {
    title
        .as_ref()
        .is_some_and(|t| t.contains(['%', ' ']) || is_expression_title(t))
}

fn is_expression_title(title: &str) -> bool {
    title.trim_end().ends_with('(')
}

/// Condition titles name the object first: `%o: ...`, or a leading `1` in the pre-Fusion-2 style.
fn is_condition_title(title: &str) -> bool {
    let title = title.trim();
    title.starts_with("%o")
        || title.ends_with('?')
        || (title.starts_with('1') && title.as_bytes().get(1).is_some_and(u8::is_ascii_digit))
}

/// Decides which table holds conditions, actions, and expressions.
fn assign_tables(name: &str, tables: Vec<Table>) -> ExtensionAceSchema {
    let share = |table: &Table, test: fn(&str) -> bool| {
        titles(table).filter(|t| test(t)).count() * 2 > table.len()
    };
    let (expressions, mut others): (Vec<_>, Vec<_>) = tables
        .into_iter()
        .partition(|t| share(t, is_expression_title));
    // Unrelated data can pass for a short table, so keep the two longest in their original order.
    while others.len() > 2 {
        // `min_by_key` returns the first minimum, which drops the earlier of equally short tables.
        let shortest = (0..others.len()).min_by_key(|&i| others[i].len());
        others.remove(shortest.unwrap_or(0));
    }
    let mut others = others.into_iter();
    let (conditions, actions) = match (others.next(), others.next()) {
        // The SDK template declares conditions before actions; swap only on clear evidence.
        (Some(a), Some(b)) if !share(&a, is_condition_title) && share(&b, is_condition_title) => {
            (b, a)
        }
        (Some(a), Some(b)) => (a, b),
        (Some(a), None) if share(&a, is_condition_title) => (a, Vec::new()),
        (Some(a), None) => (Vec::new(), a),
        _ => (Vec::new(), Vec::new()),
    };
    let expressions = expressions
        .into_iter()
        .max_by_key(Vec::len)
        .unwrap_or_default();
    let keyed = |table: Table, key: fn(usize) -> i16| {
        table
            .into_iter()
            .filter_map(|(code, title)| Some((key(usize::from(code)), title?)))
            .collect()
    };
    ExtensionAceSchema {
        extension_name: name.to_string(),
        source: "sdk-tables".to_string(),
        conditions: keyed(conditions, condition_key),
        actions: keyed(actions, action_key),
        expressions: keyed(expressions, expression_key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(title: u16, code: u16, params: &[u16]) -> Vec<u8> {
        let mut words = vec![7000 + code, title, code, 0, params.len() as u16];
        words.extend(params);
        words.extend(params.iter().map(|_| 0));
        words.into_iter().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn recovers_all_three_tables() {
        let strings: HashMap<u16, String> = [
            (500, "%o: Is playing"),
            (501, "%o: Track %0 ended"),
            (600, "Play %0"),
            (601, "Set volume of %0 to %1"),
            (700, "Volume("),
            (701, "Name$("),
        ]
        .map(|(id, t)| (id, t.to_string()))
        .into();
        let mut data = vec![0xFF; 6];
        for part in [
            record(500, 0, &[]),
            record(501, 1, &[22]),
            vec![0xFF; 4],
            record(600, 0, &[45]),
            record(601, 1, &[22, 22]),
            vec![0xFF; 4],
            record(700, 0, &[22]),
            record(701, 1, &[]),
        ] {
            data.extend(part);
        }
        let mut tables = Vec::new();
        find_tables(&data, &strings, &mut tables);

        let schema = assign_tables("x.mfx", tables);

        assert_eq!(schema.conditions[&-82], "%o: Track %0 ended");
        assert_eq!(schema.actions[&81], "Set volume of %0 to %1");
        assert_eq!(schema.expressions[&80], "Volume(");
    }

    #[test]
    fn recovers_older_fixed_records_with_reordered_codes() {
        let strings: HashMap<u16, String> = [
            (260, "11%s: %s exists"),
            (261, "10%s: On OK"),
            (250, "01Create the file %s"),
            (251, "00Clear last error"),
            (252, "01Delete the file %s"),
        ]
        .map(|(id, t)| (id, t.to_string()))
        .into();
        let data: Vec<u8> = [
            [9, 260, 0, 544, 45, 0, 301, 0],
            [9, 261, 1, 0, 0, 0, 0, 0],
            [9, 250, 0, 0, 45, 0, 302, 0],
            [9, 252, 2, 0, 45, 0, 303, 0],
            [9, 251, 1, 0, 0, 0, 0, 0],
        ]
        .concat()
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
        let mut tables = Vec::new();
        find_tables(&data, &strings, &mut tables);

        let schema = assign_tables("x.mfx", tables);

        assert_eq!(schema.conditions[&-82], "10%s: On OK");
        assert_eq!(schema.actions[&82], "01Delete the file %s");
    }

    #[test]
    fn decodes_string_blocks() {
        let mut bytes = vec![0, 0];
        bytes.extend(2u16.to_le_bytes());
        bytes.extend("Hi".encode_utf16().flat_map(u16::to_le_bytes));
        let mut strings = HashMap::new();
        read_string_block(3, &bytes, &mut strings);
        assert_eq!(strings, HashMap::from([(33, "Hi".to_string())]));
    }
}
