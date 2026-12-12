//! Rendering of a [`Report`]: the terminal summary, Markdown, CSV and the site JSON. The single-page
//! JSON is `lhr::to_json` and is not built here.
//!
//! Scores read 0 to 100 in text, and 0 to 1 in JSON as Lighthouse writes them. A figure webfold
//! models rather than measures is marked "modelled" in text and Markdown, `modelled` in JSON, and
//! a `_modelled` column in CSV.

use std::fmt::Write as _;

use serde_json::{json, Map, Value};

use super::select::url_path;
use super::summary::{AuditLine, PageSummary, METRIC_IDS};
use super::{PageRun, Report};
use crate::lighthouse::{config, lhr, FormFactor};

const CATEGORY_IDS: [&str; 5] = [
    "performance",
    "accessibility",
    "best-practices",
    "seo",
    "agentic-browsing",
];

fn form_factor_name(ff: FormFactor) -> &'static str {
    match ff {
        FormFactor::Mobile => "mobile",
        FormFactor::Desktop => "desktop",
    }
}

/// A score from 0 to 1 as a whole number from 0 to 100, or `n/a`.
fn pct(score: Option<f64>) -> String {
    score.map_or("n/a".to_string(), |s| format!("{:.0}", s * 100.0))
}

fn tag(a: &AuditLine) -> &'static str {
    if a.modelled {
        " (modelled)"
    } else {
        ""
    }
}

/// An audit's value as text: its display value, or its number in its unit.
fn value_text(a: &AuditLine) -> Option<String> {
    if let Some(d) = &a.display_value {
        return Some(d.clone());
    }
    let v = a.numeric_value?;
    Some(match a.numeric_unit {
        Some("millisecond") => format!("{v:.0} ms"),
        Some("byte") => format!("{v:.0} B"),
        _ => format!("{v:.3}"),
    })
}

fn category_title(lhr: &lhr::Lhr, id: &str) -> String {
    lhr.categories
        .iter()
        .find(|c| c.id == id)
        .map_or(id.to_string(), |c| c.title.to_string())
}

fn metric_line(summary: &PageSummary) -> Vec<(&'static str, Option<&AuditLine>)> {
    METRIC_IDS
        .iter()
        .map(|&id| (id, summary.audit(id)))
        .collect()
}

/// The single-page terminal summary.
pub fn page_terminal(report: &Report) -> String {
    let Some(page) = report.pages.first() else {
        return String::new();
    };
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Lighthouse {}: {} ({})",
        lhr::LIGHTHOUSE_VERSION,
        page.summary.url,
        form_factor_name(report.settings.form_factor)
    );
    out.push_str("\nScores (0-100):\n");
    for c in &page.lhr.categories {
        let _ = writeln!(out, "  {:<18} {}", c.title, pct(c.score));
    }
    out.push_str("\nFailing audits:\n");
    let mut any_failing = false;
    for id in CATEGORY_IDS {
        let rows: Vec<&(&str, &str)> = page
            .summary
            .failing
            .iter()
            .filter(|(c, _)| *c == id)
            .collect();
        if rows.is_empty() {
            continue;
        }
        any_failing = true;
        let _ = writeln!(out, "  {}:", category_title(&page.lhr, id));
        for (_, audit_id) in rows {
            let Some(a) = page.summary.audit(audit_id) else {
                continue;
            };
            let value = match (a.mode, value_text(a)) {
                (crate::lighthouse::ScoreDisplayMode::Error, _) => {
                    format!("error: {}", a.error.as_deref().unwrap_or("error"))
                }
                (_, Some(v)) => format!("{v} (score {})", pct(a.score)),
                (_, None) => format!("score {}", pct(a.score)),
            };
            let _ = writeln!(out, "    - {} ({}): {}{}", a.title, a.id, value, tag(a));
        }
    }
    if !any_failing {
        out.push_str("  none\n");
    }
    out.push_str("\nMetrics:\n");
    for (id, a) in metric_line(&page.summary) {
        match a.and_then(|a| value_text(a).map(|v| (a, v))) {
            Some((a, v)) => {
                let _ = writeln!(out, "  {id}: {v}{}", tag(a));
            }
            None => {
                let _ = writeln!(out, "  {id}: not measured");
            }
        }
    }
    let errors: Vec<&AuditLine> = page
        .summary
        .audits
        .iter()
        .filter(|a| a.mode == crate::lighthouse::ScoreDisplayMode::Error)
        .collect();
    if !errors.is_empty() || page.summary.runtime_error.is_some() {
        out.push_str("\nErrors:\n");
        if let Some(e) = &page.summary.runtime_error {
            let _ = writeln!(out, "  - run: {e}");
        }
        for a in errors {
            let _ = writeln!(
                out,
                "  - {} ({}): {}",
                a.title,
                a.id,
                a.error.as_deref().unwrap_or("error")
            );
        }
    }
    if !page.lhr.run_warnings.is_empty() {
        out.push_str("\nWarnings:\n");
        for w in &page.lhr.run_warnings {
            let _ = writeln!(out, "  - {w}");
        }
    }
    out.trim_end().to_string() + "\n"
}

/// The single-page Markdown report.
pub fn page_markdown(report: &Report) -> String {
    let Some(page) = report.pages.first() else {
        return String::new();
    };
    let mut out = String::from("# Lighthouse report (webfold)\n\n");
    let _ = writeln!(out, "- Requested URL: {}", report.url);
    let _ = writeln!(out, "- Final URL: {}", page.lhr.final_url);
    let _ = writeln!(
        out,
        "- Form factor: {}",
        form_factor_name(report.settings.form_factor)
    );
    let _ = writeln!(out, "- Fetched: {}", report.fetch_time);
    let _ = writeln!(out, "- Total time: {} ms\n", page.lhr.total_ms);
    out.push_str("## Scores\n\n| Category | Score |\n|---|---|\n");
    for c in &page.lhr.categories {
        let _ = writeln!(out, "| {} | {} |", c.title, pct(c.score));
    }
    out.push_str("\n## Failing audits\n\n");
    if page.summary.failing.is_empty() {
        out.push_str("No failing audits.\n\n");
    }
    for id in CATEGORY_IDS {
        let rows: Vec<&(&str, &str)> = page
            .summary
            .failing
            .iter()
            .filter(|(c, _)| *c == id)
            .collect();
        if rows.is_empty() {
            continue;
        }
        let _ = writeln!(out, "### {}\n", category_title(&page.lhr, id));
        for (_, audit_id) in rows {
            let Some(a) = page.summary.audit(audit_id) else {
                continue;
            };
            let value = match (a.mode, value_text(a)) {
                (crate::lighthouse::ScoreDisplayMode::Error, _) => {
                    format!("error: {}", a.error.as_deref().unwrap_or("error"))
                }
                (_, Some(v)) => format!("{v}, score {}/100", pct(a.score)),
                (_, None) => format!("score {}/100", pct(a.score)),
            };
            let _ = writeln!(out, "- {} (`{}`): {}{}", a.title, a.id, value, tag(a));
        }
        out.push('\n');
    }
    out.push_str("## Metrics\n\n| Metric | Value | Source |\n|---|---|---|\n");
    for (id, a) in metric_line(&page.summary) {
        let (value, source) = match a {
            Some(a) => (
                value_text(a).unwrap_or_else(|| "not measured".into()),
                if a.modelled { "modelled" } else { "measured" },
            ),
            None => ("not measured".to_string(), ""),
        };
        let _ = writeln!(out, "| {id} | {value} | {source} |");
    }
    out.push('\n');
    if !page.lhr.run_warnings.is_empty() {
        out.push_str("## Warnings\n\n");
        for w in &page.lhr.run_warnings {
            let _ = writeln!(out, "- {w}");
        }
        out.push('\n');
    }
    if let Some(e) = &page.summary.runtime_error {
        let _ = writeln!(out, "## Runtime error\n\n{e}\n");
    }
    out.push_str(&budget_markdown(report));
    out
}

fn budget_markdown(report: &Report) -> String {
    let mut out = String::new();
    if !report.budget_violations.is_empty() {
        out.push_str("## Budget violations\n\n");
        for v in &report.budget_violations {
            let _ = writeln!(out, "- {}", v.url);
            for m in &v.messages {
                let _ = writeln!(out, "  - {m}");
            }
        }
        out.push('\n');
    }
    if !report.threshold_failures.is_empty() {
        out.push_str("## Threshold failures\n\n");
        for l in &report.threshold_failures {
            let _ = writeln!(out, "- {l}");
        }
        out.push('\n');
    }
    out
}

/// The single-page CSV: one row per audit, with a `modelled` column.
pub fn page_csv(report: &Report) -> String {
    let Some(page) = report.pages.first() else {
        return String::new();
    };
    let mut out = String::from("category,id,score,numeric_value,display_value,modelled\n");
    for a in &page.lhr.audits {
        let category = config::categories()
            .iter()
            .find(|c| c.audit_refs.iter().any(|r| r.id == a.id))
            .map_or("", |c| c.id);
        let fields = [
            csv(category),
            csv(a.id),
            a.score.map(|s| s.to_string()).unwrap_or_default(),
            a.numeric_value.map(|v| v.to_string()).unwrap_or_default(),
            csv(a.display_value.as_deref().unwrap_or("")),
            a.modelled.to_string(),
        ];
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    out
}

/// One CSV field, quoted when it holds a comma, a quote or a line break.
fn csv(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// The site terminal summary.
pub fn site_terminal(report: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Lighthouse site audit: {} ({})",
        report.url,
        form_factor_name(report.settings.form_factor)
    );
    let _ = writeln!(
        out,
        "Pages: {} discovered, {} audited\n",
        report.discovered,
        report.pages.len()
    );
    out.push_str("Site scores (0-100), average and median over scored pages:\n");
    for c in &report.summary.categories {
        let _ = writeln!(
            out,
            "  {:<18} average {:>4}  median {:>4}",
            c.id,
            pct(c.average),
            pct(c.median)
        );
    }
    out.push_str("\nWorst pages:\n");
    for c in &report.summary.categories {
        let worst: Vec<String> = c
            .worst
            .iter()
            .take(3)
            .map(|(u, s)| format!("{} {}", pct(*s), u))
            .collect();
        let _ = writeln!(out, "  {}: {}", c.id, worst.join(", "));
    }
    out.push_str("\nAudits failing on the most pages:\n");
    if report.summary.audit_failures.is_empty() {
        out.push_str("  none\n");
    }
    for f in report.summary.audit_failures.iter().take(15) {
        let tag = if f.modelled { " (modelled)" } else { "" };
        let _ = writeln!(
            out,
            "  {}: {} of {} pages{tag}",
            f.id,
            f.pages,
            report.pages.len()
        );
    }
    out.push_str("\nPages:\n");
    for p in &report.pages {
        let scores: Vec<String> = CATEGORY_IDS
            .iter()
            .map(|id| format!("{} {}", id, pct(p.summary.category(id))))
            .collect();
        let _ = writeln!(out, "  {}\n      {}", p.summary.url, scores.join("  "));
    }
    let violations = report.budget_violations.len();
    if violations > 0 {
        let _ = writeln!(out, "\nBudget: {violations} page(s) over budget");
        for v in &report.budget_violations {
            let _ = writeln!(out, "  {}", v.url);
            for m in &v.messages {
                let _ = writeln!(out, "    - {m}");
            }
        }
    }
    if !report.threshold_failures.is_empty() {
        let _ = writeln!(
            out,
            "\nThresholds: {} failure(s)",
            report.threshold_failures.len()
        );
        for l in &report.threshold_failures {
            let _ = writeln!(out, "  - {l}");
        }
    }
    out.trim_end().to_string() + "\n"
}

/// The site Markdown report.
pub fn site_markdown(report: &Report) -> String {
    let mut out = String::from("# Lighthouse site audit (webfold)\n\n");
    let _ = writeln!(out, "- Start URL: {}", report.url);
    let _ = writeln!(
        out,
        "- Form factor: {}",
        form_factor_name(report.settings.form_factor)
    );
    let _ = writeln!(out, "- Fetched: {}", report.fetch_time);
    let _ = writeln!(
        out,
        "- Pages: {} discovered, {} audited\n",
        report.discovered,
        report.pages.len()
    );
    out.push_str("## Site scores\n\n| Category | Average | Median |\n|---|---|---|\n");
    for c in &report.summary.categories {
        let _ = writeln!(out, "| {} | {} | {} |", c.id, pct(c.average), pct(c.median));
    }
    out.push_str("\n## Audits failing on the most pages\n\n");
    for f in &report.summary.audit_failures {
        let tag = if f.modelled { " (modelled)" } else { "" };
        let _ = writeln!(
            out,
            "- `{}`: {} of {} pages{tag}",
            f.id,
            f.pages,
            report.pages.len()
        );
    }
    out.push_str(
        "\n## Pages\n\n| Page | Perf | A11y | Best practices | SEO | Agentic | LCP | TBT | CLS |\n",
    );
    out.push_str("|---|---|---|---|---|---|---|---|---|\n");
    for p in &report.pages {
        let s = &p.summary;
        let metric = |id: &str| match s.audit(id) {
            Some(a) => match value_text(a) {
                Some(v) => format!("{v}{}", tag(a)),
                None => "n/a".to_string(),
            },
            None => "n/a".to_string(),
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            s.url,
            pct(s.category("performance")),
            pct(s.category("accessibility")),
            pct(s.category("best-practices")),
            pct(s.category("seo")),
            pct(s.category("agentic-browsing")),
            metric("largest-contentful-paint"),
            metric("total-blocking-time"),
            metric("cumulative-layout-shift"),
        );
    }
    out.push('\n');
    out.push_str(&budget_markdown(report));
    out
}

/// The site CSV: one row per page, the five scores (0 to 100, empty when unscored), then the six
/// metric values, each followed by a `_modelled` column (`true`, `false`, or empty when absent).
pub fn site_csv(report: &Report) -> String {
    let mut header = vec!["url".to_string()];
    header.extend(CATEGORY_IDS.iter().map(|s| s.to_string()));
    for id in METRIC_IDS {
        header.push(id.to_string());
        header.push(format!("{id}_modelled"));
    }
    let mut out = header.join(",");
    out.push('\n');
    for p in &report.pages {
        let s = &p.summary;
        let mut row = vec![csv(&s.url)];
        for id in CATEGORY_IDS {
            row.push(
                s.category(id)
                    .map(|v| format!("{:.0}", v * 100.0))
                    .unwrap_or_default(),
            );
        }
        for id in METRIC_IDS {
            match s.audit(id) {
                Some(a) => {
                    row.push(a.numeric_value.map(|v| v.to_string()).unwrap_or_default());
                    row.push(if a.numeric_value.is_some() {
                        a.modelled.to_string()
                    } else {
                        String::new()
                    });
                }
                None => {
                    row.push(String::new());
                    row.push(String::new());
                }
            }
        }
        out.push_str(&row.join(","));
        out.push('\n');
    }
    out
}

/// The site JSON: summary, one entry per page (scores, metrics, failing audit ids) and the
/// budget and threshold results. `full` embeds each page's whole Lighthouse result.
pub fn site_json(report: &Report, full: bool) -> Value {
    let categories: Map<String, Value> = report
        .summary
        .categories
        .iter()
        .map(|c| {
            (
                c.id.to_string(),
                json!({
                    "average": c.average,
                    "median": c.median,
                    "worst": c.worst.iter().map(|(u, s)| json!({"url": u, "score": s})).collect::<Vec<_>>(),
                }),
            )
        })
        .collect();
    let audit_failures: Map<String, Value> = report
        .summary
        .audit_failures
        .iter()
        .map(|f| {
            (
                f.id.to_string(),
                json!({"pages": f.pages, "modelled": f.modelled}),
            )
        })
        .collect();
    let pages: Vec<Value> = report.pages.iter().map(|p| page_json(p, full)).collect();
    let violations: Vec<Value> = report
        .budget_violations
        .iter()
        .map(|v| json!({"url": v.url, "messages": v.messages}))
        .collect();
    let failures: Vec<&String> = report.threshold_failures.iter().collect();
    json!({
        "lighthouseVersion": lhr::LIGHTHOUSE_VERSION,
        "webfoldVersion": env!("CARGO_PKG_VERSION"),
        "url": report.url,
        "form_factor": form_factor_name(report.settings.form_factor),
        "fetchTime": report.fetch_time,
        "pages_discovered": report.discovered,
        "pages_audited": report.pages.len(),
        "summary": {
            "pages": report.summary.pages,
            "categories": categories,
            "audit_failures": audit_failures,
        },
        "pages": pages,
        "budget": {"violations": violations},
        "thresholds": failures,
        "failed": report.failed(),
    })
}

fn page_json(p: &PageRun, full: bool) -> Value {
    let s = &p.summary;
    let categories: Map<String, Value> = s
        .categories
        .iter()
        .map(|(id, v)| (id.to_string(), v.map_or(Value::Null, |x| json!(x))))
        .collect();
    let metrics: Map<String, Value> = metric_line(s)
        .into_iter()
        .filter_map(|(id, a)| {
            a.map(|a| {
                (
                    id.to_string(),
                    json!({
                        "value": a.numeric_value,
                        "unit": a.numeric_unit,
                        "modelled": a.modelled,
                    }),
                )
            })
        })
        .collect();
    let failing: Vec<Value> = s
        .failing
        .iter()
        .filter_map(|(cat, id)| {
            s.audit(id).map(|a| {
                json!({
                    "category": cat,
                    "id": id,
                    "score": a.score,
                    "modelled": a.modelled,
                })
            })
        })
        .collect();
    let mut m = Map::new();
    m.insert("url".into(), json!(s.url));
    m.insert("path".into(), json!(url_path(&s.url)));
    m.insert("status".into(), json!(s.status));
    m.insert("runtime_error".into(), json!(s.runtime_error));
    m.insert("categories".into(), Value::Object(categories));
    m.insert("metrics".into(), Value::Object(metrics));
    m.insert("failing".into(), json!(failing));
    if full {
        m.insert("lhr".into(), lhr::to_json(&p.lhr));
    }
    Value::Object(m)
}

/// Every failure as one line: each threshold line, then each budget message with its URL.
pub fn failure_lines(report: &Report) -> Vec<String> {
    let mut out = report.threshold_failures.clone();
    for v in &report.budget_violations {
        for m in &v.messages {
            out.push(format!("budget: {}: {m}", v.url));
        }
    }
    out
}
