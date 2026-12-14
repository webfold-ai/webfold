//! Read-modify-write of JSON through wirefold's syntax term.
//!
//! The term keeps numbers as their original text and objects as ordered pairs, so editing one key of
//! `~/.claude.json` leaves every other value byte-for-byte equal in meaning and in order. wirefold's
//! own renderer is compact; Claude Code writes the file with two-space indentation, so this module
//! prints the term the same way instead of collapsing the whole file onto one line.

use crate::{Error, Result};
use wirefold::codec::syntax::{parse_surface, Atom, Surface, SyntaxTerm};

/// Parse a JSON document.
pub fn parse(text: &str) -> Result<SyntaxTerm> {
    parse_surface(Surface::Json, text).map_err(|e| Error::new("parse JSON", e.msg))
}

/// The value of `key` in an object term.
#[must_use]
pub fn get<'a>(term: &'a SyntaxTerm, key: &str) -> Option<&'a SyntaxTerm> {
    match term {
        SyntaxTerm::Bu(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

/// The mutable value of `key` in an object term.
pub fn get_mut<'a>(term: &'a mut SyntaxTerm, key: &str) -> Option<&'a mut SyntaxTerm> {
    match term {
        SyntaxTerm::Bu(fields) => fields.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

/// Set `key` in an object term, replacing an existing value in place (order kept) or appending.
/// Returns `false` when `term` is not an object.
pub fn set(term: &mut SyntaxTerm, key: &str, value: SyntaxTerm) -> bool {
    match term {
        SyntaxTerm::Bu(fields) => {
            if let Some(slot) = fields.iter_mut().find(|(k, _)| k == key) {
                slot.1 = value;
            } else {
                fields.push((key.to_string(), value));
            }
            true
        }
        _ => false,
    }
}

/// Remove `key` from an object term. Returns whether it was present.
pub fn remove(term: &mut SyntaxTerm, key: &str) -> bool {
    match term {
        SyntaxTerm::Bu(fields) => {
            let before = fields.len();
            fields.retain(|(k, _)| k != key);
            fields.len() != before
        }
        _ => false,
    }
}

/// The string a term holds, if it is a string.
#[must_use]
pub fn as_str(term: &SyntaxTerm) -> Option<&str> {
    match term {
        SyntaxTerm::B(Atom::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

/// A string term.
#[must_use]
pub fn string(s: &str) -> SyntaxTerm {
    SyntaxTerm::B(Atom::Str(s.to_string()))
}

/// An object term from pairs.
#[must_use]
pub fn object(fields: Vec<(&str, SyntaxTerm)>) -> SyntaxTerm {
    SyntaxTerm::Bu(
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

/// Print a term as JSON with two-space indentation and a trailing newline.
#[must_use]
pub fn pretty(term: &SyntaxTerm) -> String {
    let mut out = String::new();
    write_term(term, 0, &mut out);
    out.push('\n');
    out
}

fn indent(depth: usize, out: &mut String) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_term(term: &SyntaxTerm, depth: usize, out: &mut String) {
    match term {
        SyntaxTerm::Nb | SyntaxTerm::Unknown => out.push_str("null"),
        SyntaxTerm::B(Atom::Bool(b)) => out.push_str(if *b { "true" } else { "false" }),
        SyntaxTerm::B(Atom::Num(n)) => out.push_str(n),
        SyntaxTerm::B(Atom::Str(s)) => write_string(s, out),
        SyntaxTerm::Bu(fields) if fields.is_empty() => out.push_str("{}"),
        SyntaxTerm::Bu(fields) => {
            out.push_str("{\n");
            for (i, (k, v)) in fields.iter().enumerate() {
                indent(depth + 1, out);
                write_string(k, out);
                out.push_str(": ");
                write_term(v, depth + 1, out);
                if i + 1 != fields.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            indent(depth, out);
            out.push('}');
        }
        SyntaxTerm::Fourth(items) if items.is_empty() => out.push_str("[]"),
        SyntaxTerm::Fourth(items) => {
            out.push_str("[\n");
            for (i, v) in items.iter().enumerate() {
                indent(depth + 1, out);
                write_term(v, depth + 1, out);
                if i + 1 != items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            indent(depth, out);
            out.push(']');
        }
    }
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_numbers_order_and_unicode() {
        let src = r#"{"b":1.50,"a":[true,null,"x\ny","é\u0001"],"n":{"k":-0,"big":12345678901234567890}}"#;
        let t = parse(src).unwrap();
        let again = parse(&pretty(&t)).unwrap();
        assert_eq!(t, again);
        // raw number text survives, including a trailing zero and an integer wider than u64
        assert!(pretty(&t).contains("1.50"));
        assert!(pretty(&t).contains("12345678901234567890"));
    }

    #[test]
    fn set_replaces_in_place_and_remove_reports() {
        let mut t = parse(r#"{"a":1,"b":2}"#).unwrap();
        assert!(set(&mut t, "a", string("x")));
        assert!(set(&mut t, "c", string("y")));
        let keys: Vec<_> = match &t {
            SyntaxTerm::Bu(f) => f.iter().map(|(k, _)| k.as_str()).collect(),
            _ => vec![],
        };
        assert_eq!(keys, ["a", "b", "c"]);
        assert!(remove(&mut t, "b"));
        assert!(!remove(&mut t, "b"));
    }
}
