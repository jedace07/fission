// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Event-editor titles: text with placeholders for the object and the ACE's parameters.

#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Text(String),
    Object,
    Parameter(usize),
}

/// A parsed extension title such as `%o: Set item %0 to %1`.
///
/// Three placeholder styles occur: `%o` with numbered `%0`..`%9`, sequential `%s`, and the oldest
/// form, which prefixes two digits. In that form a leading `1` means the first `%s` is the object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AceTitle {
    pieces: Vec<Piece>,
    is_property: bool,
}

impl AceTitle {
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        let raw = raw.trim();
        // Built-in titles use a leading `.` for properties; `...` occurs in extension menus.
        let is_property = raw.starts_with('.') && !raw.starts_with("..");
        let (mut object_first, text) = match raw.as_bytes() {
            [first, second, ..] if first.is_ascii_digit() && second.is_ascii_digit() => {
                (*first == b'1', &raw[2..])
            }
            _ => (false, raw),
        };

        let mut pieces = Vec::new();
        let mut literal = String::new();
        let mut next_sequential = 0;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            let piece = match (c, chars.peek().copied()) {
                ('%', Some('o')) => Piece::Object,
                ('%', Some('s' | 'd' | 'i')) => {
                    if std::mem::take(&mut object_first) {
                        Piece::Object
                    } else {
                        next_sequential += 1;
                        Piece::Parameter(next_sequential - 1)
                    }
                }
                ('%', Some(d)) if d.is_ascii_digit() => {
                    Piece::Parameter(d.to_digit(10).unwrap_or(0) as usize)
                }
                _ => {
                    literal.push(c);
                    continue;
                }
            };
            chars.next();
            if !literal.is_empty() {
                pieces.push(Piece::Text(std::mem::take(&mut literal)));
            }
            pieces.push(piece);
        }
        if !literal.is_empty() {
            pieces.push(Piece::Text(literal));
        }

        // Callers print the subject themselves, so drop a leading `%o:`.
        if pieces.first() == Some(&Piece::Object) {
            pieces.remove(0);
        }
        if let Some(Piece::Text(first)) = pieces.first_mut() {
            *first = first.trim_start_matches([' ', ':']).to_string();
        }
        if let Some(Piece::Text(last)) = pieces.last_mut() {
            *last = last.trim_end_matches([' ', '(']).to_string();
        }
        pieces.retain(|p| !matches!(p, Piece::Text(t) if t.is_empty()));
        Self {
            pieces,
            is_property,
        }
    }

    /// True when the title attaches to its object without a separator, as in `"Door".X = 5`.
    #[must_use]
    pub const fn is_property(&self) -> bool {
        self.is_property
    }

    /// Title text with numbered placeholders, for lists and search.
    #[must_use]
    pub fn label(&self) -> String {
        self.pieces
            .iter()
            .map(|p| match p {
                Piece::Text(t) => t.clone(),
                Piece::Object => "object".to_string(),
                Piece::Parameter(i) => format!("%{i}"),
            })
            .collect::<String>()
            .trim_start_matches('.')
            .to_string()
    }

    /// Fills in the parameters. Arguments the title never mentions are appended in parentheses.
    #[must_use]
    pub fn render(&self, subject: &str, args: &[String]) -> String {
        let mut used = vec![false; args.len()];
        let mut out = String::new();
        for piece in &self.pieces {
            match piece {
                Piece::Text(t) => out.push_str(t),
                Piece::Object => out.push_str(subject),
                Piece::Parameter(i) => {
                    if let Some(arg) = args.get(*i) {
                        used[*i] = true;
                        out.push_str(arg);
                    } else {
                        out.push('?');
                    }
                }
            }
        }
        let rest: Vec<&str> = args
            .iter()
            .zip(used)
            .filter(|(_, used)| !used)
            .map(|(a, _)| a.as_str())
            .collect();
        if !rest.is_empty() {
            out.push('(');
            out.push_str(&rest.join(", "));
            out.push(')');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(title: &str, args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        AceTitle::parse(title).render("\"Obj\"", &args)
    }

    #[test]
    fn fills_numbered_parameters_in_any_order() {
        assert_eq!(
            render(
                "%o: Set item %0 to value %2 (Setting = %1)",
                &["a", "b", "3"]
            ),
            "Set item a to value 3 (Setting = b)"
        );
    }

    #[test]
    fn fills_sequential_parameters_after_the_object() {
        assert_eq!(render("11%s: Key %s is down", &["32"]), "Key 32 is down");
        assert_eq!(render("01Map %s to %s", &["1", "2"]), "Map 1 to 2");
    }

    #[test]
    fn keeps_unmentioned_arguments() {
        assert_eq!(render("Load", &["\"x\"", "1"]), "Load(\"x\", 1)");
        assert_eq!(render("Swap %0 and %1", &["a"]), "Swap a and ?");
    }

    #[test]
    fn expression_titles_lose_their_open_parenthesis() {
        assert_eq!(
            AceTitle::parse("Get Process ID (").label(),
            "Get Process ID"
        );
    }
}
