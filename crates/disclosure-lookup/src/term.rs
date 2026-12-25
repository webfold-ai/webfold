//! The crate's one serialisation surface: wirefold's syntax term, read and written as JSON.
//!
//! Every answer this crate reads and every row it writes goes through wirefold's [`SyntaxTerm`]:
//! the API's JSON is parsed by wirefold's strict RFC 8259 parser and the rows are rendered by
//! wirefold's own JSON renderer. No second serialisation crate is in the graph for it.
//!
//! The readers below are deliberately strict in the one place a typed deserialisation was strict:
//! a field whose type does not fit makes the whole object fail, so a contact or a summary that
//! does not fit the shape is dropped rather than half-read. `null` and an absent key are both
//! "not there".
//!
//! [`SyntaxTerm`]: wirefold::codec::syntax::SyntaxTerm

use wirefold::codec::syntax::{
    parse_surface, render_surface, Atom, Surface, SyntaxError, SyntaxTerm,
};

/// Parse a JSON document into a term.
///
/// An error when the text is not exactly one JSON value: wirefold's strict RFC 8259 grammar
/// refuses trailing commas, a repeated object key, control characters in strings and anything
/// after the value.
pub fn parse(text: &str) -> Result<SyntaxTerm, SyntaxError> {
    parse_surface(Surface::Json, text)
}

/// Render a term as compact JSON.
#[must_use]
pub fn render(term: &SyntaxTerm) -> String {
    render_surface(term, Surface::Json)
}

/// The fields of an object term; `None` for anything that is not an object.
#[must_use]
pub fn fields(term: &SyntaxTerm) -> Option<&[(String, SyntaxTerm)]> {
    match term {
        SyntaxTerm::Bu(fields) => Some(fields),
        _ => None,
    }
}

/// The value of `key` in an object term; `None` when the term is not an object or has no such
/// key. A key the strict parser accepted appears once, so there is no "which one wins".
#[must_use]
pub fn at<'a>(term: &'a SyntaxTerm, key: &str) -> Option<&'a SyntaxTerm> {
    fields(term)?
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, value)| value)
}

/// The string a term holds, if it is a string.
#[must_use]
pub fn text(term: &SyntaxTerm) -> Option<&str> {
    match term {
        SyntaxTerm::B(Atom::Str(s)) => Some(s),
        _ => None,
    }
}

/// The boolean a term holds, if it is one.
#[must_use]
pub fn flag(term: &SyntaxTerm) -> Option<bool> {
    match term {
        SyntaxTerm::B(Atom::Bool(b)) => Some(*b),
        _ => None,
    }
}

/// The items of an array term, if it is one.
#[must_use]
pub fn list(term: &SyntaxTerm) -> Option<&[SyntaxTerm]> {
    match term {
        SyntaxTerm::Fourth(items) => Some(items),
        _ => None,
    }
}

/// The string value of `key` in an object term.
#[must_use]
pub fn string_at<'a>(term: &'a SyntaxTerm, key: &str) -> Option<&'a str> {
    text(at(term, key)?)
}

/// The boolean value of `key` in an object term.
#[must_use]
pub fn flag_at(term: &SyntaxTerm, key: &str) -> Option<bool> {
    flag(at(term, key)?)
}

/// The array value of `key` in an object term.
#[must_use]
pub fn list_at<'a>(term: &'a SyntaxTerm, key: &str) -> Option<&'a [SyntaxTerm]> {
    list(at(term, key)?)
}

/// A string term.
#[must_use]
pub fn string(value: &str) -> SyntaxTerm {
    SyntaxTerm::B(Atom::Str(value.to_string()))
}

/// A string term from an owned string.
#[must_use]
pub fn owned(value: String) -> SyntaxTerm {
    SyntaxTerm::B(Atom::Str(value))
}

/// A boolean term.
#[must_use]
pub fn boolean(value: bool) -> SyntaxTerm {
    SyntaxTerm::B(Atom::Bool(value))
}

/// A term for an optional string: the string, or `null` when there is none.
#[must_use]
pub fn optional(value: &Option<String>) -> SyntaxTerm {
    value.as_ref().map_or(SyntaxTerm::Nb, |v| owned(v.clone()))
}

/// A field that must be a string when it is there: `null` and an absent key are `None`, anything
/// that is not a string is an error, so the object being read does not fit.
pub fn string_field(
    pairs: &[(String, SyntaxTerm)],
    key: &str,
) -> Result<Option<String>, SyntaxError> {
    match field(pairs, key) {
        None | Some(SyntaxTerm::Nb) => Ok(None),
        Some(SyntaxTerm::B(Atom::Str(s))) => Ok(Some(s.clone())),
        Some(_) => Err(SyntaxError::new(format!("{key} must be a string"))),
    }
}

/// A field that must be there and a string: an absent key or `null` does not fit.
pub fn required_string_field(
    pairs: &[(String, SyntaxTerm)],
    key: &str,
) -> Result<String, SyntaxError> {
    string_field(pairs, key)?.ok_or_else(|| SyntaxError::new(format!("{key} must be a string")))
}

/// A field that must be a boolean when it is there.
pub fn bool_field(pairs: &[(String, SyntaxTerm)], key: &str) -> Result<Option<bool>, SyntaxError> {
    match field(pairs, key) {
        None | Some(SyntaxTerm::Nb) => Ok(None),
        Some(SyntaxTerm::B(Atom::Bool(b))) => Ok(Some(*b)),
        Some(_) => Err(SyntaxError::new(format!("{key} must be true or false"))),
    }
}

/// A field that must be a whole number in `0..=u32::MAX` when it is there. A number that is not
/// one (a fraction, an exponent, a negative, one too large) does not fit.
pub fn u32_field(pairs: &[(String, SyntaxTerm)], key: &str) -> Result<Option<u32>, SyntaxError> {
    match field(pairs, key) {
        None | Some(SyntaxTerm::Nb) => Ok(None),
        Some(SyntaxTerm::B(Atom::Num(n))) => n.parse::<u32>().map(Some).map_err(|_| {
            SyntaxError::new(format!(
                "{key} must be a whole number below 2^32, not {n:?}"
            ))
        }),
        Some(_) => Err(SyntaxError::new(format!("{key} must be a number"))),
    }
}

/// A field that must be an array when it is there.
pub fn list_field(
    pairs: &[(String, SyntaxTerm)],
    key: &str,
) -> Result<Option<Vec<SyntaxTerm>>, SyntaxError> {
    match field(pairs, key) {
        None | Some(SyntaxTerm::Nb) => Ok(None),
        Some(SyntaxTerm::Fourth(items)) => Ok(Some(items.clone())),
        Some(_) => Err(SyntaxError::new(format!("{key} must be an array"))),
    }
}

/// A field read as it stands: `null` and an absent key are `None`, anything else is the term.
#[must_use]
pub fn any_field<'a>(pairs: &'a [(String, SyntaxTerm)], key: &str) -> Option<&'a SyntaxTerm> {
    match field(pairs, key) {
        None | Some(SyntaxTerm::Nb) => None,
        Some(value) => Some(value),
    }
}

fn field<'a>(pairs: &'a [(String, SyntaxTerm)], key: &str) -> Option<&'a SyntaxTerm> {
    pairs.iter().find(|(k, _)| k == key).map(|(_, value)| value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(text: &str) -> Vec<(String, SyntaxTerm)> {
        fields(&parse(text).expect("parses"))
            .expect("an object")
            .to_vec()
    }

    #[test]
    fn a_term_reads_back_what_it_was_written_from() {
        let row = SyntaxTerm::Bu(vec![
            ("input".to_string(), string("a\"b\\c\nd")),
            (
                "domain".to_string(),
                optional(&Some("example.com".to_string())),
            ),
            ("owner".to_string(), optional(&None)),
            ("recommended".to_string(), boolean(true)),
            ("routes".to_string(), SyntaxTerm::Fourth(vec![])),
        ]);
        let json = render(&row);
        assert_eq!(
            json,
            r#"{"input":"a\"b\\c\nd","domain":"example.com","owner":null,"recommended":true,"routes":[]}"#
        );
        assert_eq!(parse(&json).expect("round-trips"), row);
    }

    #[test]
    fn a_control_character_is_written_as_the_escape_json_requires() {
        // U+0001 has no short escape: RFC 8259 wants the six-character form, and a raw one is
        // not JSON at all.
        let json = render(&string("a\u{1}b"));
        assert_eq!(json, format!("\"a{}u0001b\"", "\\"));
        assert_eq!(parse(&json).expect("parses"), string("a\u{1}b"));
    }

    #[test]
    fn a_field_of_the_wrong_type_does_not_fit() {
        let pairs = object(r#"{"a":"x","b":true,"c":3,"d":[],"e":null}"#);
        assert_eq!(string_field(&pairs, "a").unwrap().as_deref(), Some("x"));
        assert!(string_field(&pairs, "b").is_err());
        assert!(bool_field(&pairs, "a").is_err());
        assert_eq!(u32_field(&pairs, "c").unwrap(), Some(3));
        assert!(u32_field(&pairs, "a").is_err());
        assert!(list_field(&pairs, "a").is_err());
        assert_eq!(list_field(&pairs, "d").unwrap().map(|v| v.len()), Some(0));
        // `null` and an absent key are both "not there".
        assert_eq!(string_field(&pairs, "e").unwrap(), None);
        assert_eq!(string_field(&pairs, "zz").unwrap(), None);
        assert_eq!(bool_field(&pairs, "zz").unwrap(), None);
        assert_eq!(u32_field(&pairs, "zz").unwrap(), None);
        assert_eq!(list_field(&pairs, "zz").unwrap(), None);
        assert!(any_field(&pairs, "e").is_none());
        assert!(any_field(&pairs, "a").is_some());
    }

    #[test]
    fn a_number_that_is_not_a_u32_does_not_fit() {
        for bad in ["1.5", "1e2", "-1", "4294967296", "0.0"] {
            let pairs = object(&format!(r#"{{"n":{bad}}}"#));
            assert!(u32_field(&pairs, "n").is_err(), "{bad} must not fit");
        }
        assert_eq!(
            u32_field(&object(r#"{"n":4294967295}"#), "n").unwrap(),
            Some(u32::MAX)
        );
    }

    #[test]
    fn the_strict_parser_refuses_what_is_not_one_json_value() {
        for bad in [
            "",
            "<html>",
            "{\"a\":1,}",
            "{}{}",
            "{\"a\":1,\"a\":2}",
            "[1,]",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} must not parse");
        }
        assert!(matches!(parse("null").unwrap(), SyntaxTerm::Nb));
        assert!(matches!(parse("[]").unwrap(), SyntaxTerm::Fourth(_)));
        assert_eq!(text(&parse(r#""x""#).unwrap()), Some("x"));
        assert_eq!(flag(&parse("true").unwrap()), Some(true));
        assert!(at(&parse(r#"{"a":{"b":1}}"#).unwrap(), "a").is_some());
    }
}
