//! Diff of two audit reports (JSON): score and category changes, findings new, resolved and
//! unchanged (keyed by code and URL), URLs added and removed, and changes to a page's status,
//! title, canonical or indexability (from `pages_table` when both reports have it).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::{json, Value};

use super::export::cell_text;

/// A finding identified by its code and URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingRef {
    pub code: String,
    pub url: String,
    pub severity: String,
    pub message: String,
}

/// A category score before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryDelta {
    pub name: String,
    pub old: Option<i64>,
    pub new: Option<i64>,
}

/// One changed field of a page present in both reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageChange {
    pub url: String,
    pub field: &'static str,
    pub old: String,
    pub new: String,
}

/// The whole diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    pub old_url: String,
    pub new_url: String,
    pub old_score: Option<i64>,
    pub new_score: Option<i64>,
    pub categories: Vec<CategoryDelta>,
    pub new_findings: Vec<FindingRef>,
    pub resolved_findings: Vec<FindingRef>,
    pub unchanged_findings: usize,
    pub urls_added: Vec<String>,
    pub urls_removed: Vec<String>,
    pub page_changes: Vec<PageChange>,
}

impl Diff {
    /// Number of new findings that are penalised Fail findings: the `--fail-on-new` condition.
    pub fn new_fails(&self) -> usize {
        self.new_findings
            .iter()
            .filter(|f| f.severity == "Fail")
            .count()
    }
}

fn int(v: Option<&Value>) -> Option<i64> {
    v.and_then(Value::as_i64)
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// The penalised findings of a report, keyed by (code, url), with one representative each.
fn finding_map(report: &Value) -> BTreeMap<(String, String), FindingRef> {
    let mut out = BTreeMap::new();
    for f in report
        .get("findings")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
    {
        let code = text(f, "code");
        let url = f
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let r = FindingRef {
            code: code.clone(),
            url: url.clone(),
            severity: text(f, "severity"),
            message: text(f, "message"),
        };
        // A folded code (`also`) is still present on this URL, so a diff does not report it as
        // resolved when the audit starts folding it into another finding.
        let folded: Vec<String> =
            f.get("also")
                .and_then(Value::as_array)
                .map_or_else(Vec::new, |a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                });
        for alias in folded {
            let r_alias = FindingRef {
                code: alias.clone(),
                ..r.clone()
            };
            out.entry((alias, url.clone())).or_insert(r_alias);
        }
        out.entry((code, url)).or_insert(r);
    }
    out
}

fn url_set(report: &Value) -> BTreeSet<String> {
    report
        .get("pages")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|p| text(p, "url"))
        .collect()
}

/// Rows of `pages_table` by URL.
fn table_rows(report: &Value) -> BTreeMap<String, &Value> {
    report
        .get("pages_table")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|row| (text(row, "url"), row))
        .collect()
}

/// Compare two reports. `old` is the earlier one.
pub fn diff(old: &Value, new: &Value) -> Diff {
    let old_findings = finding_map(old);
    let new_findings = finding_map(new);
    let mut added_findings = Vec::new();
    let mut resolved = Vec::new();
    let mut unchanged = 0;
    for (key, f) in &new_findings {
        if old_findings.contains_key(key) {
            unchanged += 1;
        } else {
            added_findings.push(f.clone());
        }
    }
    for (key, f) in &old_findings {
        if !new_findings.contains_key(key) {
            resolved.push(f.clone());
        }
    }

    let mut names: BTreeSet<String> = BTreeSet::new();
    for report in [old, new] {
        if let Some(scores) = report.get("category_scores").and_then(Value::as_object) {
            names.extend(scores.keys().cloned());
        }
    }
    let categories = names
        .into_iter()
        .map(|name| CategoryDelta {
            old: int(old.pointer(&format!("/category_scores/{name}"))),
            new: int(new.pointer(&format!("/category_scores/{name}"))),
            name,
        })
        .collect();

    let (old_urls, new_urls) = (url_set(old), url_set(new));
    let urls_added = new_urls.difference(&old_urls).cloned().collect();
    let urls_removed = old_urls.difference(&new_urls).cloned().collect();

    let (old_rows, new_rows) = (table_rows(old), table_rows(new));
    let mut page_changes = Vec::new();
    for (url, before) in &old_rows {
        let Some(after) = new_rows.get(url) else {
            continue;
        };
        for field in ["status", "title", "canonical", "indexable"] {
            let (a, b) = (before.get(field), after.get(field));
            if a != b {
                page_changes.push(PageChange {
                    url: url.clone(),
                    field,
                    old: cell_text(a),
                    new: cell_text(b),
                });
            }
        }
    }

    Diff {
        old_url: text(old, "url"),
        new_url: text(new, "url"),
        old_score: int(old.get("overall_score")),
        new_score: int(new.get("overall_score")),
        categories,
        new_findings: added_findings,
        resolved_findings: resolved,
        unchanged_findings: unchanged,
        urls_added,
        urls_removed,
        page_changes,
    }
}

fn signed(old: Option<i64>, new: Option<i64>) -> String {
    match (old, new) {
        (Some(a), Some(b)) if a == b => format!("{b} (no change)"),
        (Some(a), Some(b)) => format!("{a} -> {b} ({:+})", b - a),
        (None, Some(b)) => format!("new {b}"),
        (Some(a), None) => format!("{a} -> removed"),
        (None, None) => "n/a".to_string(),
    }
}

fn finding_line(f: &FindingRef) -> String {
    let url = if f.url.is_empty() {
        "(site)"
    } else {
        f.url.as_str()
    };
    format!(
        "{} {} {} — {}",
        f.severity.to_uppercase(),
        f.code,
        url,
        f.message
    )
}

/// The diff as readable text.
pub fn to_text(d: &Diff) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "SEO diff: {} -> {}", d.old_url, d.new_url);
    let _ = writeln!(out, "Overall score: {}", signed(d.old_score, d.new_score));
    out.push_str("\nCategory scores:\n");
    for c in &d.categories {
        let _ = writeln!(out, "  {}: {}", c.name, signed(c.old, c.new));
    }
    let _ = writeln!(
        out,
        "\nFindings: {} new, {} resolved, {} unchanged",
        d.new_findings.len(),
        d.resolved_findings.len(),
        d.unchanged_findings
    );
    for f in &d.new_findings {
        let _ = writeln!(out, "  + {}", finding_line(f));
    }
    for f in &d.resolved_findings {
        let _ = writeln!(out, "  - {}", finding_line(f));
    }
    let _ = writeln!(out, "\nURLs added: {}", d.urls_added.len());
    for u in &d.urls_added {
        let _ = writeln!(out, "  + {u}");
    }
    let _ = writeln!(out, "URLs removed: {}", d.urls_removed.len());
    for u in &d.urls_removed {
        let _ = writeln!(out, "  - {u}");
    }
    let _ = writeln!(out, "\nPage changes: {}", d.page_changes.len());
    for c in &d.page_changes {
        let _ = writeln!(out, "  {} {}: {:?} -> {:?}", c.url, c.field, c.old, c.new);
    }
    out.trim_end().to_string()
}

/// The diff as Markdown.
pub fn to_md(d: &Diff) -> String {
    let cell = super::export::md_cell;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# SEO diff\n\n- Old: {}\n- New: {}",
        d.old_url, d.new_url
    );
    let _ = writeln!(
        out,
        "- Overall score: {}\n",
        signed(d.old_score, d.new_score)
    );
    out.push_str("## Category scores\n\n| Category | Change |\n| --- | --- |\n");
    for c in &d.categories {
        let _ = writeln!(
            out,
            "| {} | {} |",
            cell(&c.name),
            cell(&signed(c.old, c.new))
        );
    }
    let _ = writeln!(
        out,
        "\n## Findings\n\n{} new, {} resolved, {} unchanged\n",
        d.new_findings.len(),
        d.resolved_findings.len(),
        d.unchanged_findings
    );
    out.push_str("| Change | Severity | Code | URL | Message |\n| --- | --- | --- | --- | --- |\n");
    for (change, list) in [("new", &d.new_findings), ("resolved", &d.resolved_findings)] {
        for f in list {
            let _ = writeln!(
                out,
                "| {change} | {} | {} | {} | {} |",
                cell(&f.severity),
                cell(&f.code),
                cell(&f.url),
                cell(&f.message)
            );
        }
    }
    out.push_str("\n## URLs\n\n| Change | URL |\n| --- | --- |\n");
    for u in &d.urls_added {
        let _ = writeln!(out, "| added | {} |", cell(u));
    }
    for u in &d.urls_removed {
        let _ = writeln!(out, "| removed | {} |", cell(u));
    }
    out.push_str("\n## Page changes\n\n| URL | Field | Old | New |\n| --- | --- | --- | --- |\n");
    for c in &d.page_changes {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} |",
            cell(&c.url),
            c.field,
            cell(&c.old),
            cell(&c.new)
        );
    }
    out
}

/// The diff as JSON.
pub fn to_json(d: &Diff) -> Value {
    let finding = |f: &FindingRef| json!({"code": f.code, "url": f.url, "severity": f.severity, "message": f.message});
    json!({
        "old_url": d.old_url,
        "new_url": d.new_url,
        "overall_score": {"old": d.old_score, "new": d.new_score},
        "category_scores": d.categories.iter().map(|c| (c.name.clone(), json!({"old": c.old, "new": c.new}))).collect::<serde_json::Map<String, Value>>(),
        "findings": {
            "new": d.new_findings.iter().map(finding).collect::<Vec<_>>(),
            "resolved": d.resolved_findings.iter().map(finding).collect::<Vec<_>>(),
            "unchanged": d.unchanged_findings,
        },
        "new_fail_count": d.new_fails(),
        "urls_added": d.urls_added,
        "urls_removed": d.urls_removed,
        "page_changes": d.page_changes.iter().map(|c| json!({"url": c.url, "field": c.field, "old": c.old, "new": c.new})).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folded_code_is_still_present_for_the_diff() {
        // Before: two findings. After folding: one finding that lists the other code in `also`.
        let folded = json!({"findings": [
            {"code": "A11Y_BUTTON_NAME", "url": "https://x/", "severity": "Fail", "message": "m",
             "penalized": true, "also": ["A11Y_SQ_BUTTON_NAME"]}
        ]});
        let map = finding_map(&folded);
        assert!(map.contains_key(&("A11Y_BUTTON_NAME".to_string(), "https://x/".to_string())));
        assert!(map.contains_key(&("A11Y_SQ_BUTTON_NAME".to_string(), "https://x/".to_string())));
    }

    fn report(score: i64, findings: Value, pages: Value, table: Value) -> Value {
        json!({
            "url": "https://ex.test/",
            "overall_score": score,
            "category_scores": {"core": score, "links": 100},
            "findings": findings,
            "pages": pages,
            "pages_table": table,
        })
    }

    #[test]
    fn diff_classifies_findings_urls_and_page_fields() {
        let old = report(
            70,
            json!([
                {"code": "A", "url": "https://ex.test/", "severity": "Warn", "message": "a"},
                {"code": "GONE", "url": "https://ex.test/b", "severity": "Fail", "message": "g"}
            ]),
            json!([{"url": "https://ex.test/"}, {"url": "https://ex.test/b"}]),
            json!([
                {"url": "https://ex.test/", "status": 200, "title": "Home", "canonical": null, "indexable": true},
                {"url": "https://ex.test/b", "status": 200, "title": "B", "canonical": null, "indexable": true}
            ]),
        );
        let new = report(
            80,
            json!([
                {"code": "A", "url": "https://ex.test/", "severity": "Warn", "message": "a"},
                {"code": "NEW", "url": "https://ex.test/c", "severity": "Fail", "message": "n"}
            ]),
            json!([{"url": "https://ex.test/"}, {"url": "https://ex.test/c"}]),
            json!([
                {"url": "https://ex.test/", "status": 200, "title": "Home 2", "canonical": null, "indexable": true},
                {"url": "https://ex.test/c", "status": 200, "title": "C", "canonical": null, "indexable": true}
            ]),
        );
        let d = diff(&old, &new);
        assert_eq!(d.old_score, Some(70));
        assert_eq!(d.new_score, Some(80));
        assert_eq!(d.unchanged_findings, 1);
        assert_eq!(d.new_findings.len(), 1);
        assert_eq!(d.new_findings[0].code, "NEW");
        assert_eq!(d.resolved_findings[0].code, "GONE");
        assert_eq!(d.new_fails(), 1);
        assert_eq!(d.urls_added, vec!["https://ex.test/c".to_string()]);
        assert_eq!(d.urls_removed, vec!["https://ex.test/b".to_string()]);
        assert_eq!(d.page_changes.len(), 1);
        assert_eq!(d.page_changes[0].field, "title");
        assert_eq!(d.page_changes[0].old, "Home");
        assert_eq!(d.page_changes[0].new, "Home 2");
        assert!(to_text(&d).contains("Overall score: 70 -> 80 (+10)"));
        assert!(to_md(&d).contains("| new | Fail | NEW |"));
        assert_eq!(to_json(&d)["new_fail_count"], json!(1));
    }

    #[test]
    fn diff_tolerates_reports_without_the_table() {
        let old = json!({"url": "u", "overall_score": 50, "findings": []});
        let new = json!({"url": "u", "overall_score": 50, "findings": []});
        let d = diff(&old, &new);
        assert!(d.page_changes.is_empty());
        assert_eq!(d.new_fails(), 0);
        assert!(to_text(&d).contains("Overall score: 50 (no change)"));
    }
}
