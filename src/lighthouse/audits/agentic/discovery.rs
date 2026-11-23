//! `llms-txt` and `ard-schema`, after `core/audits/agentic/llms-txt.js` and `ard-schema.js`.
//!
//! `llms-txt` reads `Artifacts::llms_txt`, a fetched text file. `ard-schema` reads
//! `Artifacts::agent_resource_discovery`.

use serde_json::Value;

use crate::lighthouse::artifacts::FetchedText;
use crate::lighthouse::audits::best_practices::common::{
    base, error, fact_gap, not_applicable, scored, table,
};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// A text file below this many UTF-16 units is too short to be useful (`content.length < 50`).
const LLMS_MIN_LENGTH: usize = 50;

pub fn llms_txt(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "llms-txt",
        ScoreDisplayMode::Binary,
        "llms.txt follows recommendations",
        "The llms.txt file is a Markdown document with a top-level heading and at least one link, so language models can find the site's key pages.",
    );
    if let Some(reason) = fact_gap(cx.artifacts, "llms") {
        return error(out, reason);
    }
    let file = &cx.artifacts.llms_txt;
    if file.status == 0 && file.error.is_none() {
        return error(out, "llms.txt was not requested".to_string());
    }
    if let Some(err) = &file.error {
        out.display_value = Some(format!("Fetch of llms.txt failed: {err}"));
        return scored(out, 0.0);
    }
    if file.status >= 500 || file.status == 429 {
        out.display_value = Some(format!("Failed with HTTP status {}", file.status));
        return scored(out, 0.0);
    }
    if file.status >= 400 {
        return not_applicable(out);
    }
    let Some(content) = file.content.as_deref() else {
        out.display_value = Some("Fetch of llms.txt failed".to_string());
        return scored(out, 0.0);
    };
    let mut messages = Vec::new();
    if !has_h1(content) {
        messages.push("File is missing a required H1 header (e.g., \"# Title\").");
    }
    if !has_link(content) {
        messages.push("File does not appear to contain any links.");
    }
    if content.encode_utf16().count() < LLMS_MIN_LENGTH {
        messages.push("File is suspiciously short.");
    }
    if !messages.is_empty() {
        let items: Vec<Value> = messages
            .iter()
            .map(|m| serde_json::json!({"message": m}))
            .collect();
        out.details = Some(table(&[("message", "text", "Error")], items));
    }
    scored(out, if messages.is_empty() { 1.0 } else { 0.0 })
}

/// `/^\s*#\s+.+/m`: a `#` that starts its line (after whitespace, possibly across lines), then
/// whitespace, then at least one character that is not a line break.
fn has_h1(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c != '#' || !starts_line(&chars, i) {
            continue;
        }
        let rest = &chars[i + 1..];
        let ws_run = rest.iter().take_while(|c| c.is_whitespace()).count();
        if ws_run >= 1 && (1..=ws_run).any(|k| rest.get(k).is_some_and(|c| *c != '\n')) {
            return true;
        }
    }
    false
}

/// True when only whitespace lies between the start of a line and `index`.
fn starts_line(chars: &[char], index: usize) -> bool {
    let mut j = index;
    while j > 0 {
        j -= 1;
        if chars[j] == '\n' {
            return true;
        }
        if !chars[j].is_whitespace() {
            return false;
        }
    }
    true
}

/// `/\[.+\]\(.+\)/`: a Markdown link on one line, `[text](target)` with text and target non-empty.
fn has_link(text: &str) -> bool {
    text.split('\n').any(|line| {
        let chars: Vec<char> = line.chars().collect();
        (0..chars.len()).filter(|&i| chars[i] == '[').any(|open| {
            (open + 2..chars.len())
                .filter(|&close| chars[close] == ']')
                .any(|close| {
                    chars.get(close + 1) == Some(&'(')
                        && chars.iter().skip(close + 3).any(|&e| e == ')')
                })
        })
    })
}

pub fn ard_schema(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "ard-schema",
        ScoreDisplayMode::Binary,
        "ARD manifest is valid",
        "An Agentic Resource Discovery manifest, served at the well-known path or linked from the page, lists the site's agent resources in valid form.",
    );
    let Some(ard) = cx.artifacts.agent_resource_discovery.as_ref() else {
        return error(
            out,
            "not gathered: the agent resource discovery document is absent".to_string(),
        );
    };
    if let Some(reason) = fact_gap(cx.artifacts, "AgentResourceDiscovery") {
        return error(out, reason);
    }
    if ard.status == 0 && ard.error.is_none() && ard.content.is_none() {
        return error(
            out,
            "the agent resource discovery document was not requested".to_string(),
        );
    }
    // A fetch that failed, or a server error, is a failure.
    if let Some(err) = &ard.error {
        out.display_value = Some(format!("ARD manifest could not be loaded: {err}"));
        return scored(out, 0.0);
    }
    if ard.status >= 500 {
        out.display_value = Some(format!(
            "ARD manifest location returned HTTP {}",
            ard.status
        ));
        return scored(out, 0.0);
    }
    // A 4xx answer is not applicable only when no ARD signal points at the location. The
    // discovery signals are not in `Artifacts` yet, so that case cannot be decided here.
    if ard.status >= 400 {
        return error(
            out,
            format!(
                "ARD manifest location returned HTTP {}; whether a discovery signal points at it is not in Artifacts",
                ard.status
            ),
        );
    }
    let Some(content) = ard.content.as_deref() else {
        out.display_value = Some("ARD manifest could not be loaded".to_string());
        return scored(out, 0.0);
    };
    validate_manifest(out, ard, content)
}

/// The checks that can be decided from the document: JSON that parses, and a top-level `entries`
/// array. Those failures score 0. The full ARD schema (`third-party/ard/schema-validator.js`) is
/// not ported, so a document that passes these is an error, not a pass.
fn validate_manifest(mut out: AuditResult, ard: &FetchedText, content: &str) -> AuditResult {
    let parsed: Value = match serde_json::from_str(content) {
        Ok(v) => v,
        Err(e) => {
            out.display_value = Some(format!("Malformed JSON in manifest: {e}"));
            return scored(out, 0.0);
        }
    };
    match parsed.get("entries") {
        Some(Value::Array(_)) => {}
        Some(_) => {
            out.display_value = Some("'entries' must be a JSON array".to_string());
            return scored(out, 0.0);
        }
        None => {
            out.display_value = Some("Missing required 'entries' array".to_string());
            return scored(out, 0.0);
        }
    }
    error(
        out,
        format!(
            "the ARD schema check is not ported: {} parsed as JSON with an entries array, which is not enough to pass",
            ard.url
        ),
    )
}
