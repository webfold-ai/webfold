//! The byte-efficiency audits: `unminified-css`, `unminified-javascript`, `unused-css-rules`,
//! `unused-javascript` and `total-byte-weight`. The first four list the requests that carry wasted
//! bytes and simulate the load with those bytes removed (`lantern::savings`), as Lighthouse's
//! `ByteEfficiencyAudit` does. `total-byte-weight` only scores the page's total transfer size.

use serde_json::{json, Value};

use crate::lighthouse::artifacts::{Artifacts, ScriptArtifact, StylesheetArtifact};
use crate::lighthouse::audits::best_practices::common::{base, error, js_len, table};
use crate::lighthouse::scoring::log_normal_score;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

use super::minify::{css_token_length, js_token_length};
use super::shared::{
    compressed_size, curve, finish_savings, is_http, kib_number, missing, named_gap, opportunity,
    redirect_chain, request_index, scaled, simulated_savings, transfer_size, truncate, Kind,
};

/// Lighthouse's thresholds for the byte-efficiency audits.
const MIN_MINIFY_PERCENT_CSS: f64 = 5.0;
const MIN_MINIFY_PERCENT_JS: f64 = 10.0;
const MIN_MINIFY_BYTES: u64 = 2048;
const UNUSED_CSS_MIN_BYTES: u64 = 10 * 1024;
const UNUSED_JS_MIN_BYTES: u64 = 20 * 1024;
const TOTAL_BYTE_WEIGHT_TOP: usize = 10;
/// The first line of a stylesheet preview is at most this long (`PREVIEW_LENGTH`).
const PREVIEW_LENGTH: usize = 100;

const BYTE_HEADINGS: &[(&str, &str, &str)] = &[
    ("url", "url", "URL"),
    ("totalBytes", "bytes", "Transfer size"),
    ("wastedBytes", "bytes", "Wasted bytes"),
];

const LCP_RECORD_NOTE: &str = "The LCP saving leaves out the saving on the LCP request itself: \
Lantern's conversion of one request's bytes to milliseconds is not exposed.";

/// One row of a byte-efficiency table.
struct Waste {
    url: String,
    total_bytes: u64,
    wasted_bytes: u64,
    /// The request that carried the bytes, when there is one (inline code has none).
    request: Option<usize>,
}

/// Finishes a byte-efficiency audit from its rows: the table sorted by wasted bytes, the simulated
/// LCP and FCP savings, the display value, and the metricSavings score.
fn finish_bytes(cx: &AuditCx<'_>, mut out: AuditResult, mut items: Vec<Waste>) -> AuditResult {
    items.sort_by(|a, b| b.wasted_bytes.cmp(&a.wasted_bytes));
    let total: u64 = items.iter().map(|w| w.wasted_bytes).sum();
    let wasted: Vec<(Option<usize>, u64)> =
        items.iter().map(|w| (w.request, w.wasted_bytes)).collect();
    let (fcp, lcp) = if items.is_empty() {
        (0.0, 0.0)
    } else {
        simulated_savings(cx, &wasted)
    };
    out.modelled = true;
    out.numeric_value = Some(lcp);
    out.numeric_unit = Some("millisecond");
    out.display_value =
        (total > 0).then(|| format!("Potential savings of {} KiB", kib_number(total)));
    if !items.is_empty() {
        out.warnings.push(LCP_RECORD_NOTE.to_string());
    }
    let rows: Vec<Value> = items
        .iter()
        .map(|w| {
            json!({
                "url": w.url,
                "totalBytes": w.total_bytes,
                "wastedBytes": w.wasted_bytes,
            })
        })
        .collect();
    let mut details = opportunity(BYTE_HEADINGS, rows, lcp, Some(total), "wastedBytes");
    details["debugData"] = json!({
        "type": "debugdata",
        "metricSavings": {"FCP": fcp, "LCP": lcp},
    });
    out.details = Some(details);
    let passed = items.is_empty();
    finish_savings(out, passed, &[("FCP", fcp), ("LCP", lcp)])
}

/// The request that carried a stylesheet's body. Inline stylesheets have none.
fn sheet_request(artifacts: &Artifacts, sheet: &StylesheetArtifact) -> Option<usize> {
    if sheet.inline {
        None
    } else {
        request_index(&artifacts.network_requests, &sheet.url)
    }
}

/// The request that carried a script's body: the first one with its URL, followed through its
/// redirects to the response that held the body. Inline scripts have none.
fn script_request(artifacts: &Artifacts, script: &ScriptArtifact) -> Option<usize> {
    if script.inline {
        return None;
    }
    let first = request_index(&artifacts.network_requests, &script.url)?;
    redirect_chain(&artifacts.network_requests, first)
        .last()
        .copied()
}

/// The label of a stylesheet row: its URL, or a preview of its first rule when it has none.
fn sheet_label(sheet: &StylesheetArtifact, content: &str) -> String {
    if sheet.inline || sheet.url.is_empty() {
        content_preview(content)
    } else {
        sheet.url.clone()
    }
}

/// The label of a script row: its URL, or `inline:` and a short piece of its source.
fn script_label(script: &ScriptArtifact, content: &str) -> String {
    if script.inline {
        format!("inline: {}", truncate(content, 40, "…"))
    } else {
        script.url.clone()
    }
}

/// `UnusedCSS.determineContentPreview`: a short preview of a stylesheet, its first rule when that
/// fits in the preview.
fn content_preview(content: &str) -> String {
    let preview = collapse_preview(&truncate(content, PREVIEW_LENGTH * 5, ""));
    let chars: Vec<char> = preview.chars().collect();
    if chars.len() <= PREVIEW_LENGTH {
        return preview;
    }
    let start = chars.iter().position(|&c| c == '{');
    let end = chars.iter().position(|&c| c == '}');
    let (start, end) = match (start, end) {
        (Some(s), Some(e)) if s <= e && s <= PREVIEW_LENGTH => (s, e),
        _ => return truncate(&preview, PREVIEW_LENGTH, "…"),
    };
    if end < PREVIEW_LENGTH {
        return format!("{} …", chars[..=end].iter().collect::<String>());
    }
    let truncated: String = chars[..PREVIEW_LENGTH].iter().collect();
    let kept: Vec<char> = truncated.chars().collect();
    match kept.iter().rposition(|&c| c == ';') {
        Some(semi) if semi >= start => {
            format!("{} … }} …", chars[..=semi].iter().collect::<String>())
        }
        _ => format!("{truncated}… }} …"),
    }
}

/// The whitespace steps of the preview: a run of two or more spaces or tabs becomes two spaces, a
/// newline before a closing brace loses its indentation, and the text is trimmed.
fn collapse_preview(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == ' ' || c == '\t' {
            let run_start = i;
            while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
                i += 1;
            }
            let run = i - run_start;
            if run >= 2 || chars[run_start] == '\t' {
                out.push_str("  ");
            } else {
                out.push(c);
            }
            continue;
        }
        if c == '\n' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j > i + 1 && j < chars.len() && chars[j] == '}' {
                out.push_str("\n}");
                i = j + 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out.trim().to_string()
}

/// `unminified-css`: stylesheets whose minified size would be at least 5% and 2 KiB smaller.
pub(super) fn unminified_css(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "unminified-css",
        ScoreDisplayMode::MetricSavings,
        "Stylesheets could be smaller",
        "Stylesheets with extra whitespace or comments can be minified to cut transfer size.",
    );
    let artifacts = cx.artifacts;
    let sheets = &artifacts.stylesheets;
    if let Some(reason) = missing(artifacts, sheets.is_empty(), &["stylesheets"]) {
        return error(out, reason);
    }
    if !sheets.is_empty() && sheets.iter().all(|s| s.content.is_none()) {
        return error(
            out,
            "not gathered: no stylesheet text was kept, so minification cannot be estimated",
        );
    }
    let mut items = Vec::new();
    let mut without_text = 0usize;
    for sheet in sheets {
        let Some(content) = sheet.content.as_deref() else {
            without_text += 1;
            continue;
        };
        if content.is_empty() {
            continue;
        }
        let len = js_len(content) as u64;
        let tokens = css_token_length(content) as u64;
        let request = sheet_request(artifacts, sheet);
        let record = request.map(|i| &artifacts.network_requests[i]);
        let total = transfer_size(record, len, Kind::Stylesheet);
        let ratio = 1.0 - tokens as f64 / len as f64;
        let wasted = scaled(total, ratio);
        if 100.0 * ratio < MIN_MINIFY_PERCENT_CSS || wasted < MIN_MINIFY_BYTES {
            continue;
        }
        items.push(Waste {
            url: sheet_label(sheet, content),
            total_bytes: total,
            wasted_bytes: wasted,
            request,
        });
    }
    if without_text > 0 {
        out.warnings.push(format!(
            "{without_text} stylesheet(s) had no text and were left out"
        ));
    }
    finish_bytes(cx, out, items)
}

/// `unminified-javascript`: scripts whose minified size would be at least 10% and 2 KiB smaller.
pub(super) fn unminified_javascript(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "unminified-javascript",
        ScoreDisplayMode::MetricSavings,
        "Scripts could be smaller",
        "Scripts with extra whitespace, comments or long names can be minified to cut transfer \
         size and parse time.",
    );
    let artifacts = cx.artifacts;
    let scripts = &artifacts.scripts;
    if let Some(reason) = missing(artifacts, scripts.is_empty(), &["scripts"]) {
        return error(out, reason);
    }
    if !scripts.is_empty() && scripts.iter().all(|s| s.content.is_none()) {
        return error(
            out,
            "not gathered: no script text was kept, so minification cannot be estimated",
        );
    }
    let mut items = Vec::new();
    let mut without_text = 0usize;
    let mut truncated = 0usize;
    for script in scripts {
        let Some(content) = script.content.as_deref() else {
            without_text += 1;
            continue;
        };
        if content.is_empty() {
            continue;
        }
        // A kept text shorter than the script is a cut copy: estimating from it would be a guess.
        if script.length > 0 && content.chars().count() as u64 != script.length {
            truncated += 1;
            continue;
        }
        let len = js_len(content) as u64;
        let tokens = js_token_length(content) as u64;
        let request = script_request(artifacts, script);
        let record = request.map(|i| &artifacts.network_requests[i]);
        let total = compressed_size(record, len, Kind::Script);
        let ratio = 1.0 - tokens as f64 / len as f64;
        let wasted = scaled(total, ratio);
        if 100.0 * ratio < MIN_MINIFY_PERCENT_JS || wasted < MIN_MINIFY_BYTES {
            continue;
        }
        items.push(Waste {
            url: script_label(script, content),
            total_bytes: total,
            wasted_bytes: wasted,
            request,
        });
    }
    if without_text > 0 {
        out.warnings.push(format!(
            "{without_text} script(s) had no text and were left out"
        ));
    }
    if truncated > 0 {
        out.warnings.push(format!(
            "{truncated} script(s) were kept only in part and were left out"
        ));
    }
    finish_bytes(cx, out, items)
}

/// `unused-css-rules`: stylesheets with more than 10 KiB of rules that no element on the page uses.
pub(super) fn unused_css_rules(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "unused-css-rules",
        ScoreDisplayMode::MetricSavings,
        "Unused CSS rules",
        "Stylesheets with rules that no element on the page matches add bytes the page never uses.",
    );
    let artifacts = cx.artifacts;
    let sheets = &artifacts.stylesheets;
    if let Some(reason) = missing(artifacts, sheets.is_empty(), &["stylesheets"]) {
        return error(out, reason);
    }
    if !sheets.is_empty() && sheets.iter().all(|s| s.unused_bytes.is_none()) {
        return error(
            out,
            "not gathered: CSSUsage reported no rule usage for any stylesheet, so unused bytes \
             are unknown",
        );
    }
    let mut items = Vec::new();
    let mut skipped = 0usize;
    for sheet in sheets {
        let (Some(unused), Some(content)) = (sheet.unused_bytes, sheet.content.as_deref()) else {
            skipped += 1;
            continue;
        };
        if content.is_empty() {
            continue;
        }
        let len = js_len(content) as u64;
        let unused = unused.min(len);
        let request = sheet_request(artifacts, sheet);
        let record = request.map(|i| &artifacts.network_requests[i]);
        let total = compressed_size(record, len, Kind::Stylesheet);
        let wasted = scaled(total, unused as f64 / len as f64);
        if wasted <= UNUSED_CSS_MIN_BYTES {
            continue;
        }
        items.push(Waste {
            url: sheet_label(sheet, content),
            total_bytes: total,
            wasted_bytes: wasted,
            request,
        });
    }
    if skipped > 0 {
        out.warnings.push(format!(
            "{skipped} stylesheet(s) had no usage or no text and were left out"
        ));
    }
    finish_bytes(cx, out, items)
}

/// `unused-javascript`: scripts with more than 20 KiB of code that never ran, after compression.
pub(super) fn unused_javascript(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "unused-javascript",
        ScoreDisplayMode::MetricSavings,
        "Unused JavaScript",
        "Scripts with code that never ran during the page load add bytes that could be deferred \
         or split. Coverage is per function (Chrome's is per block), so the unused bytes shown are \
         a lower bound.",
    );
    let artifacts = cx.artifacts;
    let scripts = &artifacts.scripts;
    if let Some(reason) = missing(artifacts, scripts.is_empty(), &["scripts"]) {
        return error(out, reason);
    }
    if let Some(reason) = named_gap(artifacts, &["JsUsage"]) {
        return error(out, reason);
    }
    if !scripts.is_empty() && scripts.iter().all(|s| s.executed_bytes.is_none()) {
        return error(
            out,
            "not gathered: JsUsage reported no function coverage for any script, so unused bytes \
             are unknown",
        );
    }
    let mut items = Vec::new();
    let mut without_coverage = 0usize;
    for script in scripts {
        let Some(executed) = script.executed_bytes else {
            without_coverage += 1;
            continue;
        };
        let request = script_request(artifacts, script);
        let record = request.map(|i| &artifacts.network_requests[i]);
        let total = if script.resource_size > 0 {
            script.resource_size
        } else {
            script.content.as_ref().map_or(0, |c| c.len() as u64)
        };
        if total == 0 {
            continue;
        }
        let executed = executed.min(total);
        let unused = total - executed;
        if unused == 0 {
            continue;
        }
        // Lighthouse's compression ratio: the compressed size over the decoded size.
        let content_len = record
            .map(|r| r.resource_size)
            .filter(|&n| n > 0)
            .unwrap_or(script.length);
        let compressed = compressed_size(record, content_len, Kind::Script);
        let ratio = if content_len > 0 {
            compressed as f64 / content_len as f64
        } else {
            1.0
        };
        let wasted = scaled(unused, ratio);
        if wasted <= UNUSED_JS_MIN_BYTES {
            continue;
        }
        items.push(Waste {
            url: script_label(script, script.content.as_deref().unwrap_or("")),
            total_bytes: scaled(total, ratio),
            wasted_bytes: wasted,
            request,
        });
    }
    if without_coverage > 0 {
        out.warnings.push(format!(
            "{without_coverage} script(s) had no coverage and were left out"
        ));
    }
    if !items.is_empty() {
        out.warnings.push(
            "The unused bytes of each bundle by source are not computed: they need the bundle's \
             source maps."
                .to_string(),
        );
    }
    finish_bytes(cx, out, items)
}

/// `total-byte-weight`: the page's total transfer size, scored on its curve. The table lists the
/// largest requests.
pub(super) fn total_byte_weight(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "total-byte-weight",
        ScoreDisplayMode::MetricSavings,
        "Total page weight",
        "A page that transfers many bytes takes longer to load, especially on slow connections.",
    );
    let requests = &cx.artifacts.network_requests;
    if let Some(reason) = missing(
        cx.artifacts,
        requests.is_empty(),
        &["network_requests", "DevtoolsLog"],
    ) {
        return error(out, reason);
    }
    let (p10, median) = match curve(cx, "total-byte-weight") {
        Ok(curve) => curve,
        Err(reason) => return error(out, reason),
    };
    let mut rows: Vec<(&str, u64)> = requests
        .iter()
        .filter(|r| is_http(&r.url) && r.transfer_size > 0)
        .map(|r| (r.url.as_str(), r.transfer_size))
        .collect();
    let total: u64 = rows.iter().map(|&(_, bytes)| bytes).sum();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    rows.truncate(TOTAL_BYTE_WEIGHT_TOP);
    let score = log_normal_score(p10, median, total as f64);
    out.numeric_value = Some(total as f64);
    out.numeric_unit = Some("byte");
    out.display_value = Some(format!("Total size was {} KiB", kib_number(total)));
    let items: Vec<Value> = rows
        .iter()
        .map(|&(url, bytes)| json!({"url": url, "totalBytes": bytes}))
        .collect();
    let mut details = table(
        &[
            ("url", "url", "URL"),
            ("totalBytes", "bytes", "Transfer size"),
        ],
        items,
    );
    details["sortedBy"] = json!(["totalBytes"]);
    out.details = Some(details);
    finish_savings(out, score >= 0.9, &[])
}

#[cfg(test)]
mod preview_tests {
    use super::{collapse_preview, content_preview};

    #[test]
    fn short_sheet_is_shown_whole() {
        assert_eq!(content_preview("a {  color: red; }"), "a {  color: red; }");
    }

    #[test]
    fn whitespace_runs_collapse_and_closing_braces_outdent() {
        assert_eq!(collapse_preview("a {\n    b: c;\n    }"), "a {\n  b: c;\n}");
    }
}
