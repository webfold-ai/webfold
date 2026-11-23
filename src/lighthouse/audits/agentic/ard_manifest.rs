//! The ARD manifest checks, written from the rules the Lighthouse validator encodes
//! (`third-party/ard/ard.js` `validate_manifest` and `schema-validator.js`). The manifest is JSON.
//! The top level needs an `entries` array. Each entry needs `identifier` (an `urn:air:` URN),
//! `displayName` and `type` (all strings), and exactly one of `url` (an absolute URI string) or
//! `data` (an object). Optional members are type-checked: `representativeQueries` (array of
//! strings, 2 to 5 recommended), `capabilities` and `tags` (arrays of strings), `description` and
//! `version` (strings), `updatedAt` (a date-time string), `metadata` (an object of scalar values)
//! and `trustManifest` (an object that needs `identity`, with attestations that need `type` and
//! `uri` and provenance records that need `relation` and `sourceId`).
//!
//! Errors fail the audit. Warnings only lower it to 0.9.

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};

/// How serious one manifest problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Severity {
    Error,
    Warning,
}

/// One problem: the element it names (an entry's label, or `Root`) and what is wrong with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Issue {
    pub element: String,
    pub message: String,
    pub severity: Severity,
}

/// The URN the validator accepts: `urn:air:<publisher>[:<namespace>]:<name>`. `None` only if the
/// pattern failed to compile, which reads as no identifier matching.
fn urn_pattern() -> Option<&'static Regex> {
    static PATTERN: OnceLock<Option<Regex>> = OnceLock::new();
    PATTERN
        .get_or_init(|| {
            Regex::new(r"^urn:air:([a-zA-Z0-9.-]+)(?::([a-zA-Z0-9._:-]+))?:([a-zA-Z0-9._-]+)$").ok()
        })
        .as_ref()
}

/// Validate one manifest document and list its problems, in document order.
pub(super) fn validate(content: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    let root: Value = match serde_json::from_str(content) {
        Ok(v) => v,
        Err(e) => {
            push(
                &mut issues,
                "Root",
                Severity::Error,
                format!("Malformed JSON in manifest: {e}"),
            );
            return issues;
        }
    };
    let Some(root) = root.as_object() else {
        push(
            &mut issues,
            "Root",
            Severity::Error,
            "The manifest must be a JSON object.".to_string(),
        );
        return issues;
    };
    match root.get("entries") {
        None | Some(Value::Null) => push(
            &mut issues,
            "Root",
            Severity::Error,
            "Missing required 'entries' array.".to_string(),
        ),
        Some(Value::Array(entries)) => {
            for (idx, raw) in entries.iter().enumerate() {
                let empty = Map::new();
                let entry = raw.as_object().unwrap_or(&empty);
                let label = entry_label(entry, idx);
                validate_entry(entry, &label, &mut issues);
            }
        }
        Some(_) => push(
            &mut issues,
            "Root",
            Severity::Error,
            "'entries' must be a JSON array.".to_string(),
        ),
    }
    if root.contains_key("collections") {
        push(
            &mut issues,
            "Root",
            Severity::Warning,
            "Found 'collections' at the root. Top-level collections were removed; ARD ignores them, so model hierarchies inside 'entries'.".to_string(),
        );
    }
    issues
}

/// The name an entry is reported under: its display name, its identifier, or its position.
fn entry_label(entry: &Map<String, Value>, idx: usize) -> String {
    for key in ["displayName", "identifier"] {
        if let Some(text) = entry.get(key).and_then(Value::as_str) {
            if !text.is_empty() {
                return text.to_string();
            }
        }
    }
    format!("Entry #{idx}")
}

fn push(issues: &mut Vec<Issue>, element: &str, severity: Severity, message: String) {
    issues.push(Issue {
        element: element.to_string(),
        message,
        severity,
    });
}

/// A required string member: missing is an error, and so is a value of another type.
fn required_string(entry: &Map<String, Value>, key: &str, label: &str, issues: &mut Vec<Issue>) {
    match entry.get(key) {
        None | Some(Value::Null) => push(
            issues,
            label,
            Severity::Error,
            format!("Missing required '{key}'."),
        ),
        Some(v) if !v.is_string() => push(
            issues,
            label,
            Severity::Error,
            format!("'{key}' must be a string."),
        ),
        Some(_) => {}
    }
}

/// An optional member of a fixed JSON type. `None` or null is absent and passes.
fn optional_type(
    entry: &Map<String, Value>,
    key: &str,
    label: &str,
    issues: &mut Vec<Issue>,
    want: &str,
    ok: fn(&Value) -> bool,
) {
    if let Some(v) = entry.get(key) {
        if !v.is_null() && !ok(v) {
            push(
                issues,
                label,
                Severity::Error,
                format!("'{key}' must be {want}."),
            );
        }
    }
}

/// An array whose items must all be strings, when present.
fn optional_string_array(
    entry: &Map<String, Value>,
    key: &str,
    label: &str,
    issues: &mut Vec<Issue>,
) {
    match entry.get(key) {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            if items.iter().any(|i| !i.is_string()) {
                push(
                    issues,
                    label,
                    Severity::Error,
                    format!("Every item of '{key}' must be a string."),
                );
            }
        }
        Some(_) => push(
            issues,
            label,
            Severity::Error,
            format!("'{key}' must be an array of strings."),
        ),
    }
}

fn validate_entry(entry: &Map<String, Value>, label: &str, issues: &mut Vec<Issue>) {
    match entry.get("identifier") {
        None | Some(Value::Null) => push(
            issues,
            label,
            Severity::Error,
            "Missing required 'identifier'.".to_string(),
        ),
        Some(Value::String(id)) => {
            if !urn_pattern().is_some_and(|p| p.is_match(id)) {
                push(
                    issues,
                    label,
                    Severity::Error,
                    format!("Identifier '{id}' does not match the URN pattern 'urn:air:<publisher>:<namespace>:<agent-name>'."),
                );
            }
        }
        Some(_) => push(
            issues,
            label,
            Severity::Error,
            "'identifier' must be a string.".to_string(),
        ),
    }
    required_string(entry, "displayName", label, issues);
    required_string(entry, "type", label, issues);
    check_content(entry, label, issues);
    check_queries(entry, label, issues);
    optional_string_array(entry, "capabilities", label, issues);
    optional_string_array(entry, "tags", label, issues);
    optional_type(
        entry,
        "description",
        label,
        issues,
        "a string",
        Value::is_string,
    );
    optional_type(
        entry,
        "version",
        label,
        issues,
        "a string",
        Value::is_string,
    );
    check_updated_at(entry, label, issues);
    check_metadata(entry, label, issues);
    check_trust(entry, label, issues);
}

/// Exactly one of `url` and `data`.
fn check_content(entry: &Map<String, Value>, label: &str, issues: &mut Vec<Issue>) {
    let has_url = entry.get("url").is_some_and(|v| !v.is_null());
    let has_data = entry.get("data").is_some_and(|v| !v.is_null());
    match (has_url, has_data) {
        (true, true) => push(
            issues,
            label,
            Severity::Error,
            "Both 'url' and 'data' are provided. Provide exactly one.".to_string(),
        ),
        (false, false) => push(
            issues,
            label,
            Severity::Error,
            "Neither 'url' nor 'data' is provided. Provide exactly one.".to_string(),
        ),
        _ => {}
    }
    if let Some(url) = entry.get("url").filter(|v| !v.is_null()) {
        match url.as_str() {
            None => push(
                issues,
                label,
                Severity::Error,
                "'url' must be a string.".to_string(),
            ),
            Some(text) if url::Url::parse(text).is_err() => push(
                issues,
                label,
                Severity::Error,
                format!("'url' must be an absolute URI, not '{text}'."),
            ),
            Some(_) => {}
        }
    }
    optional_type(entry, "data", label, issues, "an object", Value::is_object);
}

/// `representativeQueries`: an array of strings, two to five recommended. Missing is a warning.
fn check_queries(entry: &Map<String, Value>, label: &str, issues: &mut Vec<Issue>) {
    match entry.get("representativeQueries") {
        None | Some(Value::Null) => push(
            issues,
            label,
            Severity::Warning,
            "No 'representativeQueries'. The entry will not be found by search.".to_string(),
        ),
        Some(Value::Array(queries)) => {
            if queries.iter().any(|q| !q.is_string()) {
                push(
                    issues,
                    label,
                    Severity::Error,
                    "Every item of 'representativeQueries' must be a string.".to_string(),
                );
            }
            if !(2..=5).contains(&queries.len()) {
                push(
                    issues,
                    label,
                    Severity::Warning,
                    format!(
                        "'representativeQueries' has {} items; 2 to 5 are recommended.",
                        queries.len()
                    ),
                );
            }
        }
        Some(_) => push(
            issues,
            label,
            Severity::Error,
            "'representativeQueries' must be an array of strings.".to_string(),
        ),
    }
}

/// `updatedAt`: a string in date-time form, `YYYY-MM-DDTHH:MM:SS` with an optional fraction and
/// a `Z` or numeric offset.
fn check_updated_at(entry: &Map<String, Value>, label: &str, issues: &mut Vec<Issue>) {
    let Some(v) = entry.get("updatedAt").filter(|v| !v.is_null()) else {
        return;
    };
    let Some(text) = v.as_str() else {
        push(
            issues,
            label,
            Severity::Error,
            "'updatedAt' must be a string.".to_string(),
        );
        return;
    };
    if !is_date_time(text) {
        push(
            issues,
            label,
            Severity::Error,
            format!("'updatedAt' must be a date-time, not '{text}'."),
        );
    }
}

/// True for `YYYY-MM-DDTHH:MM:SS[.fraction](Z|+HH:MM|-HH:MM)`, with the field ranges checked.
fn is_date_time(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() < 20 {
        return false;
    }
    let digits =
        |r: std::ops::Range<usize>| b.get(r).is_some_and(|s| s.iter().all(u8::is_ascii_digit));
    let num = |r: std::ops::Range<usize>| -> Option<u32> { text.get(r)?.parse().ok() };
    if !(digits(0..4)
        && b[4] == b'-'
        && digits(5..7)
        && b[7] == b'-'
        && digits(8..10)
        && (b[10] == b'T' || b[10] == b't' || b[10] == b' ')
        && digits(11..13)
        && b[13] == b':'
        && digits(14..16)
        && b[16] == b':'
        && digits(17..19))
    {
        return false;
    }
    let (Some(month), Some(day), Some(hour), Some(minute), Some(second)) =
        (num(5..7), num(8..10), num(11..13), num(14..16), num(17..19))
    else {
        return false;
    };
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return false;
    }
    let mut rest = &text[19..];
    if let Some(stripped) = rest.strip_prefix('.') {
        let frac = stripped.bytes().take_while(u8::is_ascii_digit).count();
        if frac == 0 {
            return false;
        }
        rest = &stripped[frac..];
    }
    match rest {
        "Z" | "z" => true,
        _ => {
            let r = rest.as_bytes();
            r.len() == 6
                && (r[0] == b'+' || r[0] == b'-')
                && r[1].is_ascii_digit()
                && r[2].is_ascii_digit()
                && r[3] == b':'
                && r[4].is_ascii_digit()
                && r[5].is_ascii_digit()
        }
    }
}

/// `metadata`: an object whose values are strings, numbers, booleans or null.
fn check_metadata(entry: &Map<String, Value>, label: &str, issues: &mut Vec<Issue>) {
    let Some(v) = entry.get("metadata").filter(|v| !v.is_null()) else {
        return;
    };
    let Some(map) = v.as_object() else {
        push(
            issues,
            label,
            Severity::Error,
            "'metadata' must be an object.".to_string(),
        );
        return;
    };
    for (key, value) in map {
        let scalar = matches!(
            value,
            Value::String(_) | Value::Number(_) | Value::Bool(_) | Value::Null
        );
        if !scalar {
            push(
                issues,
                label,
                Severity::Error,
                format!("metadata '{key}' must be a string, number, boolean or null."),
            );
        }
    }
}

/// `trustManifest`: an object with `identity` (a string), and well-formed attestations and
/// provenance records when present.
fn check_trust(entry: &Map<String, Value>, label: &str, issues: &mut Vec<Issue>) {
    let Some(trust) = entry.get("trustManifest").filter(|v| !v.is_null()) else {
        return;
    };
    let Some(trust) = trust.as_object() else {
        push(
            issues,
            label,
            Severity::Error,
            "'trustManifest' must be a JSON object.".to_string(),
        );
        return;
    };
    match trust.get("identity") {
        None | Some(Value::Null) => push(
            issues,
            label,
            Severity::Error,
            "'trustManifest' is missing required 'identity' field.".to_string(),
        ),
        Some(v) if !v.is_string() => push(
            issues,
            label,
            Severity::Error,
            "'trustManifest.identity' must be a string.".to_string(),
        ),
        Some(_) => {}
    }
    if let Some(list) = trust.get("attestations").and_then(Value::as_array) {
        for item in list {
            let Some(item) = item.as_object() else {
                push(
                    issues,
                    label,
                    Severity::Error,
                    "Each attestation must be an object.".to_string(),
                );
                continue;
            };
            for key in ["type", "uri"] {
                if !item.get(key).is_some_and(Value::is_string) {
                    push(
                        issues,
                        label,
                        Severity::Error,
                        format!("Each attestation needs a string '{key}'."),
                    );
                }
            }
        }
    }
    if let Some(list) = trust.get("provenance").and_then(Value::as_array) {
        for item in list {
            let Some(item) = item.as_object() else {
                push(
                    issues,
                    label,
                    Severity::Error,
                    "Each provenance record must be an object.".to_string(),
                );
                continue;
            };
            for key in ["relation", "sourceId"] {
                if !item.get(key).is_some_and(Value::is_string) {
                    push(
                        issues,
                        label,
                        Severity::Error,
                        format!("Each provenance record needs a string '{key}'."),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{"entries": [{
        "identifier": "urn:air:acme.example:agents:support-bot",
        "displayName": "Support bot",
        "type": "application/json",
        "url": "https://acme.example/support.json",
        "representativeQueries": ["order status", "refund"],
        "updatedAt": "2026-01-02T03:04:05Z",
        "metadata": {"rank": 3, "beta": false, "note": null}
    }]}"#;

    fn errors(issues: &[Issue]) -> usize {
        issues
            .iter()
            .filter(|i| i.severity == Severity::Error)
            .count()
    }

    #[test]
    fn a_complete_manifest_has_no_issues() {
        assert!(validate(GOOD).is_empty());
    }

    #[test]
    fn malformed_json_and_a_missing_entries_array_are_errors() {
        assert_eq!(errors(&validate("{not json")), 1);
        let missing = validate(r#"{"other": 1}"#);
        assert_eq!(errors(&missing), 1);
        assert!(missing[0].message.contains("entries"));
        assert_eq!(errors(&validate(r#"{"entries": {}}"#)), 1);
    }

    #[test]
    fn required_entry_members_are_checked() {
        let issues = validate(r#"{"entries": [{}]}"#);
        let text: Vec<&str> = issues.iter().map(|i| i.message.as_str()).collect();
        assert!(text.iter().any(|m| m.contains("'identifier'")));
        assert!(text.iter().any(|m| m.contains("'displayName'")));
        assert!(text.iter().any(|m| m.contains("'type'")));
        assert!(text.iter().any(|m| m.contains("exactly one")));
    }

    #[test]
    fn the_identifier_must_be_a_three_part_urn() {
        let bad = GOOD.replace("urn:air:acme.example:agents:support-bot", "acme-support");
        assert!(errors(&validate(&bad)) >= 1);
        let short = GOOD.replace(
            "urn:air:acme.example:agents:support-bot",
            "urn:air:acme.example:bot",
        );
        assert_eq!(
            errors(&validate(&short)),
            0,
            "publisher and name are enough"
        );
    }

    #[test]
    fn url_and_data_are_mutually_exclusive() {
        let both = GOOD.replace(
            "\"url\": \"https://acme.example/support.json\"",
            "\"url\": \"https://acme.example/s.json\", \"data\": {}",
        );
        assert_eq!(errors(&validate(&both)), 1);
        let relative = GOOD.replace("https://acme.example/support.json", "/support.json");
        assert_eq!(errors(&validate(&relative)), 1);
    }

    #[test]
    fn queries_warn_when_missing_or_out_of_range_and_fail_when_not_strings() {
        let none = GOOD.replace(
            "\"representativeQueries\": [\"order status\", \"refund\"],",
            "",
        );
        let issues = validate(&none);
        assert_eq!(errors(&issues), 0);
        assert!(issues.iter().any(|i| i.severity == Severity::Warning));
        let many = GOOD.replace(
            "[\"order status\", \"refund\"]",
            "[\"a\",\"b\",\"c\",\"d\",\"e\",\"f\"]",
        );
        assert!(validate(&many)
            .iter()
            .any(|i| i.severity == Severity::Warning));
        let numeric = GOOD.replace("[\"order status\", \"refund\"]", "[1, 2]");
        assert!(errors(&validate(&numeric)) >= 1);
    }

    #[test]
    fn date_times_and_metadata_types_are_checked() {
        let bad_date = GOOD.replace("2026-01-02T03:04:05Z", "yesterday");
        assert_eq!(errors(&validate(&bad_date)), 1);
        let bad_month = GOOD.replace("2026-01-02T03:04:05Z", "2026-13-02T03:04:05Z");
        assert_eq!(errors(&validate(&bad_month)), 1);
        assert!(is_date_time("2026-01-02T03:04:05.123+02:00"));
        let nested = GOOD.replace("\"rank\": 3", "\"rank\": {\"x\": 1}");
        assert_eq!(errors(&validate(&nested)), 1);
    }

    #[test]
    fn trust_manifests_need_an_identity_and_well_formed_records() {
        let no_identity = GOOD.replace("\"metadata\"", "\"trustManifest\": {}, \"metadata\"");
        assert_eq!(errors(&validate(&no_identity)), 1);
        let good_trust = GOOD.replace(
            "\"metadata\"",
            "\"trustManifest\": {\"identity\": \"acme\", \"attestations\": [{\"type\": \"x\", \"uri\": \"https://a.example\"}], \"provenance\": [{\"relation\": \"built-from\", \"sourceId\": \"s\"}]}, \"metadata\"",
        );
        assert!(validate(&good_trust).is_empty());
        let no_uri = GOOD.replace(
            "\"metadata\"",
            "\"trustManifest\": {\"identity\": \"acme\", \"attestations\": [{\"type\": \"x\"}]}, \"metadata\"",
        );
        assert_eq!(errors(&validate(&no_uri)), 1);
    }

    #[test]
    fn collections_at_the_root_warn() {
        let with = GOOD.replacen("{\"entries\"", "{\"collections\": [], \"entries\"", 1);
        let issues = validate(&with);
        assert_eq!(errors(&issues), 0);
        assert_eq!(issues.len(), 1);
    }
}
