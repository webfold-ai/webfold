//! Page-content audits: `doctype`, `charset` and `paste-preventing-inputs`.

use serde_json::json;

use crate::lighthouse::audits::best_practices::common::{
    base, error, fact_gap, header, node, scored, table,
};
use crate::lighthouse::artifacts::facts;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// How many leading characters of the HTML are searched for a charset `<meta>` (1024 bytes in the
/// source).
const CHARSET_SEARCH_CHARS: usize = 1024;

pub fn doctype(cx: &AuditCx<'_>) -> AuditResult {
    let out = base(
        "doctype",
        ScoreDisplayMode::Binary,
        "Page has the HTML doctype",
        "The page starts with the HTML5 doctype, so browsers render it in standards mode rather than quirks mode.",
    );
    let Some(doctype) = cx.artifacts.doctype.as_ref() else {
        if let Some(reason) = fact_gap(cx.artifacts, &[]) {
            return error(out, reason);
        }
        // No doctype was found in the document: the page fails.
        return scored(out, 0.0);
    };
    // The source fails every case but a standards-mode document that is not in limited quirks
    // mode, so that is the whole rule here. Limited quirks is read from the quirks-mode issues.
    let limited_quirks = cx
        .artifacts
        .inspector_issues
        .quirks_mode
        .iter()
        .any(|issue| issue.kind.to_lowercase().contains("limited"));
    let standards = doctype.document_compat_mode == "CSS1Compat";
    scored(
        out,
        if standards && !limited_quirks {
            1.0
        } else {
            0.0
        },
    )
}

pub fn charset(cx: &AuditCx<'_>) -> AuditResult {
    let out = base(
        "charset",
        ScoreDisplayMode::Binary,
        "Character encoding is declared",
        "The page declares its character encoding, in the Content-Type header or in a meta tag near the top of the HTML.",
    );
    let content = cx.artifacts.main_document_content.as_str();
    if content.is_empty() {
        if let Some(reason) = fact_gap(cx.artifacts, &[]) {
            return error(out, reason);
        }
    }
    let mut declared = header(&cx.artifacts.main_document_headers, "content-type")
        .is_some_and(http_charset_declared);
    declared |= content.starts_with('\u{feff}');
    if !declared {
        let head: String = content.chars().take(CHARSET_SEARCH_CHARS).collect();
        if html_charset_meta_present(&head) {
            declared = cx.artifacts.meta_elements.iter().any(|m| {
                let by_attribute = m
                    .charset
                    .as_deref()
                    .is_some_and(|c| !c.is_empty() && iana_name(c));
                let by_http_equiv = m.http_equiv.as_deref() == Some("content-type")
                    && m.content.as_deref().is_some_and(http_charset_declared);
                by_attribute || by_http_equiv
            });
        }
    }
    scored(out, if declared { 1.0 } else { 0.0 })
}

/// `charset=<name>` in a Content-Type value or a meta content value (case-insensitive, the name at
/// least two characters of the IANA set).
fn http_charset_declared(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find("charset") {
        let mut rest = lower[from + found + "charset".len()..].trim_start();
        if let Some(after_eq) = rest.strip_prefix('=') {
            rest = after_eq.trim_start();
            let name_len = rest.chars().take_while(|c| iana_char(*c)).count();
            if name_len >= 2 {
                return true;
            }
        }
        from += found + "charset".len();
    }
    false
}

/// Whether the text holds a `<meta ...charset...>` tag, as `CHARSET_HTML_REGEX` reads it: the
/// tag's text has `charset` after at least one character and some text after it before the `>`.
fn html_charset_meta_present(head: &str) -> bool {
    let lower = head.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find("<meta") {
        let start = from + found + "<meta".len();
        from = start;
        let after = &lower[start..];
        let Some(close) = after.find('>') else {
            return false;
        };
        let tag = &after[..close];
        let mut at = 0;
        while let Some(c) = tag[at..].find("charset") {
            let position = at + c;
            let rest = &tag[position + "charset".len()..];
            if position >= 1 && !rest.is_empty() && !rest.contains('<') {
                return true;
            }
            at = position + "charset".len();
        }
    }
    false
}

/// A name the IANA charset rule accepts: letters, digits and `-_:.()`.
fn iana_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.' | '(' | ')')
}

/// The whole value is an IANA-style charset name, two characters or more.
fn iana_name(value: &str) -> bool {
    value.chars().count() >= 2 && value.chars().all(iana_char)
}

pub fn paste_preventing_inputs(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "paste-preventing-inputs",
        ScoreDisplayMode::Binary,
        "Inputs allow pasting",
        "No text field blocks pasting, so users can paste in passwords and codes from a password manager.",
    );
    let inputs = &cx.artifacts.inputs;
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::INPUT_LAYOUT]) {
        return error(out, reason);
    }
    let blocked: Vec<_> = inputs.iter().filter(|i| i.prevents_paste).collect();
    let items: Vec<_> = blocked
        .iter()
        .map(|i| json!({"node": node(&i.selector, &i.snippet), "type": i.input_type}))
        .collect();
    out.details = Some(table(&[("node", "node", "Element")], items));
    scored(out, if blocked.is_empty() { 1.0 } else { 0.0 })
}
