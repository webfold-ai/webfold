// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Header-field helpers used by the cache policy: byte-to-text decoding and
//! quoted-string-aware splitting of `Cache-Control`-style lists. Ported from
//! `moli-header-field` (`fields.rs`, `parameters.rs`), limited to the functions
//! this module calls.

use std::borrow::Cow;

/// Decodes a raw header value. ASCII is borrowed; other bytes map one-to-one to
/// `char`s (ISO-8859-1), so no byte is lost.
pub(crate) fn decode_header_value(value: &[u8]) -> Cow<'_, str> {
    if value.is_ascii() {
        Cow::Borrowed(std::str::from_utf8(value).expect("ASCII is valid UTF-8"))
    } else {
        Cow::Owned(value.iter().copied().map(char::from).collect())
    }
}

/// Decodes every header value to text, keeping names as they are.
pub(crate) fn headers_to_strings(headers: &[(String, Vec<u8>)]) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| (name.clone(), decode_header_value(value).into_owned()))
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ParameterScanState {
    #[default]
    BeforeValue,
    AtValueStart,
    UnquotedValue,
    QuotedValue,
    AfterQuotedValue,
}

/// Splits `value` on every `separator` that is not inside a quoted parameter
/// value. Quoting only begins where a parameter value begins (the first
/// non-whitespace character after `=`), so a stray `"` is ordinary data.
///
/// `separator` must be ASCII so every returned slice falls on a char boundary.
pub(crate) fn split_outside_quoted_strings(value: &str, separator: char) -> Vec<&str> {
    debug_assert!(
        separator.is_ascii(),
        "a non-ASCII separator cannot be matched bytewise"
    );
    let separator = separator as u8;
    let bytes = value.as_bytes();
    let mut segments = Vec::new();
    let mut segment_start = 0;
    let mut state = ParameterScanState::BeforeValue;
    let mut index = 0;

    while index < bytes.len() {
        let byte = bytes[index];

        if state == ParameterScanState::QuotedValue {
            if byte == b'\\' {
                // Step over the escaped byte so a quoted `\"` does not close the value.
                index += 2;
                continue;
            }
            if byte == b'"' {
                state = ParameterScanState::AfterQuotedValue;
            }
            index += 1;
            continue;
        }

        if byte == separator {
            segments.push(&value[segment_start..index]);
            segment_start = index + 1;
            state = ParameterScanState::BeforeValue;
        } else {
            state = match state {
                ParameterScanState::BeforeValue if byte == b'=' => ParameterScanState::AtValueStart,
                ParameterScanState::AtValueStart if matches!(byte, b' ' | b'\t') => state,
                ParameterScanState::AtValueStart if byte == b'"' => ParameterScanState::QuotedValue,
                ParameterScanState::AtValueStart => ParameterScanState::UnquotedValue,
                _ => state,
            };
        }
        index += 1;
    }

    segments.push(&value[segment_start.min(value.len())..]);
    segments
}

/// Removes a quoted value's delimiters and its quoting backslashes. An
/// unquoted value is returned as-is; a trailing `\` with nothing to escape is
/// kept so a malformed value is not turned into a well-formed one.
pub(crate) fn unquote_parameter_value(raw: &str) -> Cow<'_, str> {
    let Some(quoted) = raw.strip_prefix('"') else {
        return Cow::Borrowed(raw);
    };
    let mut unquoted = String::with_capacity(quoted.len());
    let mut characters = quoted.chars();
    while let Some(character) = characters.next() {
        match character {
            '"' => return Cow::Owned(unquoted),
            '\\' => match characters.next() {
                Some(escaped) => unquoted.push(escaped),
                None => unquoted.push('\\'),
            },
            _ => unquoted.push(character),
        }
    }
    Cow::Owned(unquoted)
}
