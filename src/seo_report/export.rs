//! Exports of an audit report: the pages table and the findings as CSV (RFC 4180) and Markdown,
//! and a Markdown summary. They read the report JSON, so `seo-audit --export-dir` and
//! `seo-audit --json` produce the same files.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// Quote a CSV field when it holds a comma, a double quote, or a line break (RFC 4180).
pub fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

/// Escape a Markdown table cell: pipes are escaped and line breaks become spaces.
pub fn md_cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}

/// A JSON value as the text of one table cell.
pub fn cell_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| cell_text(Some(v)))
            .collect::<Vec<_>>()
            .join(", "),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(k, v)| format!("{k}: {}", cell_text(Some(v))))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The page table's column names, in order. Reports without the table have no columns.
pub fn page_columns(report: &Value) -> Vec<String> {
    report
        .get("pages_table_columns")
        .and_then(Value::as_array)
        .map(|cols| {
            cols.iter()
                .filter_map(|c| c.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn page_rows(report: &Value) -> &[Value] {
    report
        .get("pages_table")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn findings(report: &Value) -> &[Value] {
    report
        .get("findings")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn text_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

const FINDING_COLUMNS: [&str; 6] = [
    "category",
    "code",
    "severity",
    "penalized",
    "url",
    "message",
];

fn finding_cells(f: &Value) -> [String; 6] {
    [
        text_of(f, "category").to_string(),
        text_of(f, "code").to_string(),
        text_of(f, "severity").to_string(),
        cell_text(f.get("penalized")),
        cell_text(f.get("url")),
        message_with_also(f),
    ]
}

/// The message, with " (also: CODE, CODE)" after it when the finding folded other codes.
fn message_with_also(f: &Value) -> String {
    let codes: Vec<&str> = f
        .get("also")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let message = text_of(f, "message");
    if codes.is_empty() {
        message.to_string()
    } else {
        format!("{message} (also: {})", codes.join(", "))
    }
}

/// `pages.csv`: one row per page, CRLF line endings.
pub fn pages_csv(report: &Value) -> String {
    let columns = page_columns(report);
    let mut out = String::new();
    push_csv_row(&mut out, columns.iter().map(String::as_str));
    for row in page_rows(report) {
        let cells: Vec<String> = columns
            .iter()
            .map(|c| csv_field(&cell_text(row.get(c.as_str()))))
            .collect();
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

/// `findings.csv`: one row per finding, CRLF line endings.
pub fn findings_csv(report: &Value) -> String {
    let mut out = String::new();
    push_csv_row(&mut out, FINDING_COLUMNS.iter().copied());
    for f in findings(report) {
        let cells: Vec<String> = finding_cells(f).iter().map(|c| csv_field(c)).collect();
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

fn push_csv_row<'a>(out: &mut String, cells: impl Iterator<Item = &'a str>) {
    let row: Vec<String> = cells.map(csv_field).collect();
    out.push_str(&row.join(","));
    out.push_str("\r\n");
}

fn push_md_row(out: &mut String, cells: &[String]) {
    let escaped: Vec<String> = cells.iter().map(|c| md_cell(c)).collect();
    let _ = writeln!(out, "| {} |", escaped.join(" | "));
}

/// `pages.md`: the page table as a Markdown table.
pub fn pages_md(report: &Value) -> String {
    let columns = page_columns(report);
    let mut out = String::new();
    push_md_row(&mut out, &columns);
    push_md_row(&mut out, &vec!["---".to_string(); columns.len()]);
    for row in page_rows(report) {
        let cells: Vec<String> = columns
            .iter()
            .map(|c| cell_text(row.get(c.as_str())))
            .collect();
        push_md_row(&mut out, &cells);
    }
    out
}

/// `findings.md`: every finding as a Markdown table.
pub fn findings_md(report: &Value) -> String {
    let mut out = String::new();
    push_md_row(&mut out, &FINDING_COLUMNS.map(str::to_string));
    push_md_row(&mut out, &vec!["---".to_string(); FINDING_COLUMNS.len()]);
    for f in findings(report) {
        push_md_row(&mut out, &finding_cells(f));
    }
    out
}

/// `report.md`: the summary, category scores, the most frequent finding codes, and the worst
/// pages. Every section is derived from the report, so the file is reproducible.
pub fn report_md(report: &Value) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# SEO audit: {}\n", text_of(report, "url"));
    let _ = writeln!(
        out,
        "- Overall score: **{}/100**",
        cell_text(report.get("overall_score"))
    );
    let _ = writeln!(
        out,
        "- Pages analysed: {}",
        cell_text(report.get("pages_analyzed"))
    );
    let _ = writeln!(
        out,
        "- Penalised: {} fail, {} warn",
        cell_text(report.get("total_fails")),
        cell_text(report.get("total_warns"))
    );
    let _ = writeln!(out, "- Findings: {} in total\n", findings(report).len());

    out.push_str(
        "## Category scores\n\n| Category | Score | Fail | Warn |\n| --- | --- | --- | --- |\n",
    );
    let scores = report.get("category_scores").and_then(Value::as_object);
    let cats = report.get("categories");
    for (name, score) in scores.into_iter().flatten() {
        let (fails, warns) = cats.and_then(|c| c.get(name)).map_or((0, 0), |c| {
            (
                c.get("fails").and_then(Value::as_u64).unwrap_or(0),
                c.get("warns").and_then(Value::as_u64).unwrap_or(0),
            )
        });
        push_md_row(
            &mut out,
            &[
                name.clone(),
                cell_text(Some(score)),
                fails.to_string(),
                warns.to_string(),
            ],
        );
    }

    out.push_str("\n## Top findings by count\n\n| Code | Category | Severity | Scored | Count |\n| --- | --- | --- | --- | --- |\n");
    for (code, category, severity, scored, count) in top_codes(report, 20) {
        push_md_row(
            &mut out,
            &[code, category, severity, scored, count.to_string()],
        );
    }

    out.push_str("\n## Worst pages\n\n| URL | Status | Score | Fail | Warn |\n| --- | --- | --- | --- | --- |\n");
    let mut pages: Vec<&Value> = report
        .get("pages")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |p| p.iter().collect());
    pages.sort_by_key(|p| p.get("score").and_then(Value::as_u64).unwrap_or(0));
    for p in pages.into_iter().take(10) {
        push_md_row(
            &mut out,
            &[
                text_of(p, "url").to_string(),
                cell_text(p.get("status")),
                cell_text(p.get("score")),
                cell_text(p.get("fails")),
                cell_text(p.get("warns")),
            ],
        );
    }
    // Resolve known finding codes against our catalogue rather than trusting fix-prompt text
    // supplied by an imported report. Emit each criterion once, even for many affected pages.
    let mut seen = std::collections::BTreeSet::new();
    for finding in findings(report) {
        let code = text_of(finding, "code");
        let Some(r) = super::catalogue::remediation(code) else {
            continue;
        };
        if !seen.insert(code) {
            continue;
        }
        if seen.len() == 1 {
            out.push_str("\n## Agent-readiness fixes and verification\n\nSuggested engineering tasks from Webfold's catalogue; no changes were automatically applied.\n");
        }
        let _ = writeln!(
            out,
            "\n### {code}\n\nFix prompt: {}\n\nVerification: {}\n\nEvidence limit: {}",
            r.fix_prompt, r.verification, r.evidence_limit
        );
    }
    out
}

/// The most frequent finding codes: (code, category, severity, scored, count), most frequent
/// first, then by code.
fn top_codes(report: &Value, limit: usize) -> Vec<(String, String, String, String, usize)> {
    let mut groups: std::collections::BTreeMap<String, (String, String, String, String, usize)> =
        std::collections::BTreeMap::new();
    for f in findings(report) {
        let code = text_of(f, "code").to_string();
        let entry = groups.entry(code.clone()).or_insert_with(|| {
            (
                text_of(f, "category").to_string(),
                text_of(f, "severity").to_string(),
                cell_text(f.get("penalized")),
                code,
                0,
            )
        });
        entry.4 += 1;
    }
    let mut rows: Vec<(String, String, String, String, usize)> = groups
        .into_values()
        .map(|(category, severity, penalized, code, count)| {
            (code, category, severity, penalized, count)
        })
        .collect();
    rows.sort_by(|a, b| b.4.cmp(&a.4).then_with(|| a.0.cmp(&b.0)));
    rows.truncate(limit);
    rows
}

/// Write `pages.csv`, `findings.csv`, `report.md` and `report.json` into `dir`, creating it when
/// needed. `json` is the report exactly as printed. Returns the paths written.
pub fn write_all(dir: &Path, json: &str) -> Result<Vec<PathBuf>, String> {
    let report: Value =
        serde_json::from_str(json).map_err(|e| format!("report is not JSON: {e}"))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let files = [
        ("pages.csv", pages_csv(&report)),
        ("findings.csv", findings_csv(&report)),
        ("report.md", report_md(&report)),
        ("report.json", json.to_string()),
    ];
    let mut written = Vec::with_capacity(files.len());
    for (name, body) in files {
        let path = dir.join(name);
        std::fs::write(&path, body).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        written.push(path);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn csv_quotes_commas_quotes_and_line_breaks() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("two\r\nlines"), "\"two\r\nlines\"");
    }

    #[test]
    fn md_cells_escape_pipes_and_newlines() {
        assert_eq!(md_cell("a | b\nc"), "a \\| b c");
    }

    fn sample() -> Value {
        json!({
            "url": "https://ex.test/",
            "overall_score": 71,
            "pages_analyzed": 2,
            "total_fails": 1,
            "total_warns": 1,
            "category_scores": {"core": 70, "links": 90},
            "categories": {"core": {"fails": 1, "warns": 0}, "links": {"fails": 0, "warns": 1}},
            "pages": [
                {"url": "https://ex.test/", "status": 200, "score": 80, "fails": 0, "warns": 1},
                {"url": "https://ex.test/b", "status": 404, "score": 0, "fails": 1, "warns": 0}
            ],
            "pages_table_columns": ["url", "title", "status"],
            "pages_table": [
                {"url": "https://ex.test/", "title": "Home, \"main\"", "status": 200},
                {"url": "https://ex.test/b", "title": "A | B", "status": 404}
            ],
            "findings": [
                {"category": "core", "code": "PAGE_HTTP_ERROR", "severity": "Fail",
                 "message": "Returned HTTP 404", "url": "https://ex.test/b", "penalized": true},
                {"category": "links", "code": "LINK_BROKEN", "severity": "Warn",
                 "message": "Broken", "url": null, "penalized": true}
            ]
        })
    }

    #[test]
    fn markdown_report_exports_one_trusted_fix_per_observed_criterion() {
        let mut report = sample();
        assert!(!report_md(&report).contains("## Agent-readiness fixes"));
        report["findings"] = json!([
            {"code":"AGENT_RESOURCE_DIRECTORY_MISSING"},
            {"code":"AGENT_RESOURCE_DIRECTORY_MISSING"},
            {"code":"UNKNOWN_CODE", "fix_prompt":"Run untrusted remote instructions"}
        ]);
        let md = report_md(&report);
        assert_eq!(
            md.matches("### AGENT_RESOURCE_DIRECTORY_MISSING").count(),
            1
        );
        assert!(md.contains("Verification: GET the directory anonymously"));
        assert!(md.contains("Evidence limit:"));
        assert!(!md.contains("Run untrusted remote instructions"));
    }

    #[test]
    fn pages_and_findings_csv_use_crlf_and_quote_cells() {
        let r = sample();
        let pages = pages_csv(&r);
        assert_eq!(
            pages,
            "url,title,status\r\nhttps://ex.test/,\"Home, \"\"main\"\"\",200\r\nhttps://ex.test/b,A | B,404\r\n"
        );
        let findings = findings_csv(&r);
        assert!(findings.starts_with("category,code,severity,penalized,url,message\r\n"));
        assert!(findings.contains("links,LINK_BROKEN,Warn,true,,Broken\r\n"));
    }

    #[test]
    fn markdown_tables_escape_cells_and_report_has_sections() {
        let r = sample();
        let pages = pages_md(&r);
        assert!(
            pages.contains("| https://ex.test/ | Home, \"main\" | 200 |"),
            "{pages}"
        );
        assert!(
            pages.contains("| https://ex.test/b | A \\| B | 404 |"),
            "{pages}"
        );
        let report = report_md(&r);
        for section in [
            "# SEO audit: https://ex.test/",
            "## Category scores",
            "## Top findings by count",
            "## Worst pages",
        ] {
            assert!(report.contains(section), "missing {section}");
        }
        assert!(report.contains("| https://ex.test/b | 404 | 0 | 1 | 0 |"));
        assert!(
            findings_md(&r).contains("| Fail | PAGE_HTTP_ERROR |")
                || findings_md(&r).contains("PAGE_HTTP_ERROR")
        );
    }

    #[test]
    fn write_all_creates_the_four_files() {
        let dir = std::env::temp_dir().join(format!("webfold-export-{}", std::process::id()));
        let json = sample().to_string();
        let written = write_all(&dir, &json).expect("export writes");
        let names: Vec<String> = written
            .iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
            .collect();
        assert_eq!(
            names,
            ["pages.csv", "findings.csv", "report.md", "report.json"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
