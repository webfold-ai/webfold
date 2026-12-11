//! Search Console export join (`webfold seo-gsc`).
//!
//! Reads the "Pages" performance export (and optionally the "Queries" export) and joins the pages
//! to an audit report by host and path. The join key drops the scheme, the query and a leading
//! `www.`, so `https://www.ex.test/a/` and `http://ex.test/a` are the same page.
//!
//! The Queries export has no page column, so queries cannot be joined to pages; they are
//! summarised on their own.
//!
//! CSV reading is local: quoted fields, embedded commas and line breaks, CRLF, a leading byte
//! order mark, and percent signs or thousands separators in numbers.

use super::seo_logs::audit_join::AuditSnapshot;
use super::seo_urls::{csv_escape, url_key, OutputFormat};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

/// Thresholds for the "high impressions, low CTR" view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GscOptions {
    /// A page needs at least this many impressions for the low-CTR view.
    pub min_impressions: u64,
    /// CTR below this fraction (0.02 is 2%) counts as low.
    pub low_ctr: f64,
    /// Rows kept in each ranked list.
    pub top: usize,
}

impl Default for GscOptions {
    fn default() -> Self {
        Self {
            min_impressions: 100,
            low_ctr: 0.02,
            top: 20,
        }
    }
}

/// One row of the Pages export.
#[derive(Debug, Clone, PartialEq)]
pub struct GscPage {
    pub page: String,
    pub clicks: u64,
    pub impressions: u64,
    /// Fraction, so 0.035 for 3.5%.
    pub ctr: f64,
    pub position: f64,
}

/// One row of the Queries export.
#[derive(Debug, Clone, PartialEq)]
pub struct GscQuery {
    pub query: String,
    pub clicks: u64,
    pub impressions: u64,
    pub ctr: f64,
    pub position: f64,
}

/// Parse CSV text into records. Handles quoted fields with `""` escapes, commas and line breaks
/// inside quotes, CRLF and LF, a leading byte-order mark, and blank lines (dropped). An
/// unterminated quote is an error.
pub fn parse_csv(text: &str) -> Result<Vec<Vec<String>>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => in_quotes = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            other => field.push(other),
        }
    }
    if in_quotes {
        return Err("a quoted field is never closed".to_string());
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows.retain(|r| !(r.len() == 1 && r[0].trim().is_empty()));
    Ok(rows)
}

/// Header and data rows of a CSV table, the header matched by lower-cased name.
fn table(text: &str) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let mut rows = parse_csv(text)?;
    if rows.is_empty() {
        return Err("the file has no header row".to_string());
    }
    let header: Vec<String> = rows
        .remove(0)
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();
    Ok((header, rows))
}

fn column(header: &[String], names: &[&str]) -> Option<usize> {
    header.iter().position(|h| names.contains(&h.as_str()))
}

fn require(header: &[String], names: &[&str], what: &str) -> Result<usize, String> {
    column(header, names).ok_or_else(|| {
        format!(
            "the export has no {what} column (looked for {}); is this the English Search Console export?",
            names.join(" / ")
        )
    })
}

fn cell<'a>(row: &'a [String], index: usize) -> &'a str {
    row.get(index).map_or("", |s| s.trim())
}

/// A count such as `1,234`. Empty is zero.
fn parse_count(raw: &str, what: &str, line: usize) -> Result<u64, String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| *c != ',' && !c.is_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Ok(0);
    }
    let value: f64 = cleaned
        .parse()
        .map_err(|_| format!("row {line}: {what} is not a number: {raw:?}"))?;
    if !value.is_finite() || value < 0.0 {
        return Err(format!("row {line}: {what} is not a count: {raw:?}"));
    }
    Ok(value.round() as u64)
}

/// A rate or position. A percent sign divides by 100, so `3.5%` is 0.035.
fn parse_fraction(
    raw: &str,
    percent_is_fraction: bool,
    what: &str,
    line: usize,
) -> Result<f64, String> {
    let is_percent = raw.contains('%');
    let cleaned: String = raw
        .chars()
        .filter(|c| *c != '%' && *c != ',' && !c.is_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Ok(0.0);
    }
    let value: f64 = cleaned
        .parse()
        .map_err(|_| format!("row {line}: {what} is not a number: {raw:?}"))?;
    if !value.is_finite() {
        return Err(format!("row {line}: {what} is not finite: {raw:?}"));
    }
    Ok(if percent_is_fraction && is_percent {
        value / 100.0
    } else {
        value
    })
}

/// Read the Pages export: `Top pages` (or `Page`), `Clicks`, `Impressions`, `CTR`, `Position`.
pub fn parse_pages(text: &str) -> Result<Vec<GscPage>, String> {
    let (header, rows) = table(text)?;
    let page = require(&header, &["top pages", "page", "url"], "page")?;
    let clicks = require(&header, &["clicks"], "clicks")?;
    let impressions = require(&header, &["impressions"], "impressions")?;
    let ctr = column(&header, &["ctr"]);
    let position = column(&header, &["position", "average position"]);
    let mut out = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let line = i + 2;
        out.push(GscPage {
            page: cell(row, page).to_string(),
            clicks: parse_count(cell(row, clicks), "clicks", line)?,
            impressions: parse_count(cell(row, impressions), "impressions", line)?,
            ctr: match ctr {
                Some(c) => parse_fraction(cell(row, c), true, "CTR", line)?,
                None => 0.0,
            },
            position: match position {
                Some(p) => parse_fraction(cell(row, p), false, "position", line)?,
                None => 0.0,
            },
        });
    }
    Ok(out)
}

/// Read the Queries export: `Top queries` (or `Query`), `Clicks`, `Impressions`, `CTR`, `Position`.
pub fn parse_queries(text: &str) -> Result<Vec<GscQuery>, String> {
    let (header, rows) = table(text)?;
    let query = require(&header, &["top queries", "query"], "query")?;
    let clicks = require(&header, &["clicks"], "clicks")?;
    let impressions = require(&header, &["impressions"], "impressions")?;
    let ctr = column(&header, &["ctr"]);
    let position = column(&header, &["position", "average position"]);
    let mut out = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let line = i + 2;
        out.push(GscQuery {
            query: cell(row, query).to_string(),
            clicks: parse_count(cell(row, clicks), "clicks", line)?,
            impressions: parse_count(cell(row, impressions), "impressions", line)?,
            ctr: match ctr {
                Some(c) => parse_fraction(cell(row, c), true, "CTR", line)?,
                None => 0.0,
            },
            position: match position {
                Some(p) => parse_fraction(cell(row, p), false, "position", line)?,
                None => 0.0,
            },
        });
    }
    Ok(out)
}

/// The join key for a page URL: host without `www.`, then the normalised path.
pub fn join_key(url: &str) -> Option<String> {
    let key = url_key(url)?;
    Some(key.strip_prefix("www.").unwrap_or(&key).to_string())
}

/// The join key for an audited path, using the host of the audit's start URL.
fn audit_key(host: &str, path: &str) -> String {
    let key = format!("{host}{path}");
    key.strip_prefix("www.").unwrap_or(&key).to_string()
}

fn audit_host(start_url: &str) -> String {
    url::Url::parse(start_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
}

/// Indexability problems the audit reports for a page, from its finding codes.
fn flags_for(codes: &[&str], status: Option<u16>) -> Vec<&'static str> {
    let has = |needle: &str| codes.iter().any(|c| c.contains(needle));
    let mut flags = Vec::new();
    if codes
        .iter()
        .any(|c| c.contains("NOINDEX") && !c.contains("TO_NOINDEX"))
    {
        flags.push("noindex");
    }
    if status.is_some_and(|s| s != 200) {
        flags.push("non-200");
    }
    if has("CANONICAL_TO_OTHER_URL")
        || has("CANONICAL_CROSS_HOST")
        || has("CORE_CANONICAL_EXTERNAL")
        || has("CORE_CANONICAL_TO_HOMEPAGE")
    {
        flags.push("canonicalised elsewhere");
    }
    if has("ROBOTS_BLOCK") {
        flags.push("blocked by robots");
    }
    flags
}

/// One Pages-export row joined to the audit.
#[derive(Debug, Clone, PartialEq)]
pub struct GscRow {
    pub page: String,
    pub clicks: u64,
    pub impressions: u64,
    pub ctr: f64,
    pub position: f64,
    /// The audit's status for the page, when the audit crawled it.
    pub audit_status: Option<u16>,
    pub flags: Vec<&'static str>,
    /// A Warn or Fail finding on the title or description.
    pub snippet_finding: bool,
    /// Fail-severity findings on the page.
    pub fail_findings: usize,
    /// Distinct finding codes on the page, at most eight.
    pub codes: Vec<String>,
}

/// The joined result.
#[derive(Debug, Clone, PartialEq)]
pub struct GscReport {
    pub pages_in_export: usize,
    pub total_clicks: u64,
    pub total_impressions: u64,
    pub pages_with_impressions: usize,
    pub audited_pages: usize,
    pub pages_matched: usize,
    pub pages_not_audited: usize,
    /// Audited pages no export row with impressions matched.
    pub audited_without_impressions_total: usize,
    pub audited_without_impressions: Vec<String>,
    /// Pages with impressions that the audit marks noindex, non-200, canonicalised elsewhere or
    /// blocked by robots. Most impressions first.
    pub indexability_problems: Vec<GscRow>,
    /// High impressions, low CTR, and a title or description finding. Most impressions first.
    pub low_ctr_with_snippet_findings: Vec<GscRow>,
    /// Pages with clicks and Fail findings. Most clicks first.
    pub clicks_with_failing_findings: Vec<GscRow>,
    /// Export pages the audit did not crawl. Most impressions first.
    pub not_audited_top: Vec<GscRow>,
    pub queries: Option<QuerySummary>,
}

/// Totals and the top queries of the Queries export.
#[derive(Debug, Clone, PartialEq)]
pub struct QuerySummary {
    pub count: usize,
    pub total_clicks: u64,
    pub total_impressions: u64,
    pub top: Vec<GscQuery>,
}

fn sort_by_impressions(rows: &mut [GscRow]) {
    rows.sort_by(|a, b| b.impressions.cmp(&a.impressions).then(a.page.cmp(&b.page)));
}

/// The audit's view of one page: status, finding codes, and what the join needs from them.
struct AuditEntry<'a> {
    status: Option<u16>,
    codes: Vec<&'a str>,
    snippet: bool,
    fails: usize,
}

/// Join the export to the audit, and summarise the queries when they are given.
pub fn join(
    pages: &[GscPage],
    queries: Option<&[GscQuery]>,
    audit: &AuditSnapshot,
    opts: GscOptions,
) -> GscReport {
    let host = audit_host(&audit.start_url);
    let mut audited: BTreeMap<String, AuditEntry> = BTreeMap::new();
    let mut key_of_path: HashMap<&str, String> = HashMap::new();
    for page in &audit.pages {
        let key = audit_key(&host, &page.path);
        key_of_path
            .entry(page.path.as_str())
            .or_insert_with(|| key.clone());
        audited.entry(key).or_insert(AuditEntry {
            status: Some(page.status),
            codes: Vec::new(),
            snippet: false,
            fails: 0,
        });
    }
    for finding in &audit.findings {
        let Some(path) = finding.path.as_deref() else {
            continue;
        };
        let key = key_of_path
            .get(path)
            .cloned()
            .unwrap_or_else(|| audit_key(&host, path));
        let entry = audited.entry(key).or_insert(AuditEntry {
            status: None,
            codes: Vec::new(),
            snippet: false,
            fails: 0,
        });
        entry.codes.push(finding.code.as_str());
        let snippet = finding.code.contains("TITLE") || finding.code.contains("DESCRIPTION");
        if snippet && matches!(finding.severity.as_str(), "Warn" | "Fail") {
            entry.snippet = true;
        }
        if finding.severity == "Fail" {
            entry.fails += 1;
        }
    }

    let mut matched: BTreeSet<String> = BTreeSet::new();
    let mut rows: Vec<GscRow> = Vec::with_capacity(pages.len());
    for page in pages {
        let key = join_key(&page.page);
        let entry = key.as_ref().and_then(|k| audited.get(k));
        if let (Some(k), Some(_)) = (&key, entry) {
            matched.insert(k.clone());
        }
        let (status, codes, snippet, fails) = match entry {
            Some(e) => (e.status, e.codes.clone(), e.snippet, e.fails),
            None => (None, Vec::new(), false, 0),
        };
        let mut distinct: Vec<String> = Vec::new();
        for code in &codes {
            if distinct.len() < 8 && !distinct.iter().any(|d| d == code) {
                distinct.push((*code).to_string());
            }
        }
        rows.push(GscRow {
            page: page.page.clone(),
            clicks: page.clicks,
            impressions: page.impressions,
            ctr: page.ctr,
            position: page.position,
            audit_status: status,
            flags: flags_for(&codes, status),
            snippet_finding: snippet,
            fail_findings: fails,
            codes: distinct,
        });
    }

    let impressed_keys: BTreeSet<String> = rows
        .iter()
        .filter(|r| r.impressions > 0)
        .filter_map(|r| join_key(&r.page))
        .collect();
    let mut without: Vec<String> = audited
        .keys()
        .filter(|k| !impressed_keys.contains(*k))
        .cloned()
        .collect();
    without.sort();
    let without_total = without.len();

    let mut problems: Vec<GscRow> = rows
        .iter()
        .filter(|r| r.impressions > 0 && !r.flags.is_empty())
        .cloned()
        .collect();
    sort_by_impressions(&mut problems);
    let mut low_ctr: Vec<GscRow> = rows
        .iter()
        .filter(|r| {
            r.impressions >= opts.min_impressions && r.ctr < opts.low_ctr && r.snippet_finding
        })
        .cloned()
        .collect();
    sort_by_impressions(&mut low_ctr);
    let mut clicks_failing: Vec<GscRow> = rows
        .iter()
        .filter(|r| r.clicks > 0 && r.fail_findings > 0)
        .cloned()
        .collect();
    clicks_failing.sort_by(|a, b| b.clicks.cmp(&a.clicks).then(a.page.cmp(&b.page)));
    let mut not_audited: Vec<GscRow> = rows
        .iter()
        .filter(|r| r.audit_status.is_none())
        .cloned()
        .collect();
    sort_by_impressions(&mut not_audited);

    GscReport {
        pages_in_export: pages.len(),
        total_clicks: pages.iter().map(|p| p.clicks).sum(),
        total_impressions: pages.iter().map(|p| p.impressions).sum(),
        pages_with_impressions: rows.iter().filter(|r| r.impressions > 0).count(),
        audited_pages: audit.pages.len(),
        pages_matched: matched.len(),
        pages_not_audited: not_audited.len(),
        audited_without_impressions_total: without_total,
        audited_without_impressions: take(without, opts.top),
        indexability_problems: take(problems, opts.top),
        low_ctr_with_snippet_findings: take(low_ctr, opts.top),
        clicks_with_failing_findings: take(clicks_failing, opts.top),
        not_audited_top: take(not_audited, opts.top),
        queries: queries.map(|q| summarise_queries(q, opts.top)),
    }
}

fn take<T>(mut items: Vec<T>, n: usize) -> Vec<T> {
    items.truncate(n);
    items
}

fn summarise_queries(queries: &[GscQuery], top: usize) -> QuerySummary {
    let mut sorted = queries.to_vec();
    sorted.sort_by(|a, b| {
        b.clicks
            .cmp(&a.clicks)
            .then(b.impressions.cmp(&a.impressions))
    });
    QuerySummary {
        count: queries.len(),
        total_clicks: queries.iter().map(|q| q.clicks).sum(),
        total_impressions: queries.iter().map(|q| q.impressions).sum(),
        top: take(sorted, top),
    }
}

fn pct(ctr: f64) -> String {
    format!("{:.2}%", ctr * 100.0)
}

fn row_text(out: &mut String, row: &GscRow) {
    let audit = row
        .audit_status
        .map_or("not audited".to_string(), |s| format!("audit {s}"));
    let flags = if row.flags.is_empty() {
        String::new()
    } else {
        format!("  [{}]", row.flags.join(", "))
    };
    let _ = writeln!(
        out,
        "  {:>7} clicks {:>8} impr  {:>7}  pos {:>5.1}  {}  {}{}",
        row.clicks,
        row.impressions,
        pct(row.ctr),
        row.position,
        audit,
        row.page,
        flags
    );
}

fn section(out: &mut String, title: &str, total: usize, rows: &[GscRow]) {
    let _ = writeln!(out, "\n{title} ({total} total, top {} shown):", rows.len());
    if rows.is_empty() {
        out.push_str("  none\n");
    }
    for row in rows {
        row_text(out, row);
    }
}

/// Human-readable report.
pub fn render_text(r: &GscReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Search Console join");
    let _ = writeln!(
        out,
        "Pages in export: {}  with impressions: {}  clicks: {}  impressions: {}",
        r.pages_in_export, r.pages_with_impressions, r.total_clicks, r.total_impressions
    );
    let _ = writeln!(
        out,
        "Audited pages: {}  matched to the export: {}  export pages not audited: {}",
        r.audited_pages, r.pages_matched, r.pages_not_audited
    );
    section(
        &mut out,
        "Pages with impressions and an indexability problem",
        r.indexability_problems.len(),
        &r.indexability_problems,
    );
    section(
        &mut out,
        "High impressions, low CTR, with a title or description finding",
        r.low_ctr_with_snippet_findings.len(),
        &r.low_ctr_with_snippet_findings,
    );
    section(
        &mut out,
        "Pages with clicks and failing findings",
        r.clicks_with_failing_findings.len(),
        &r.clicks_with_failing_findings,
    );
    let _ = writeln!(
        out,
        "\nAudited pages with no impressions ({} total, top {} shown):",
        r.audited_without_impressions_total,
        r.audited_without_impressions.len()
    );
    if r.audited_without_impressions.is_empty() {
        out.push_str("  none\n");
    }
    for key in &r.audited_without_impressions {
        let _ = writeln!(out, "  {key}");
    }
    section(
        &mut out,
        "Export pages the audit did not crawl",
        r.pages_not_audited,
        &r.not_audited_top,
    );
    if let Some(q) = &r.queries {
        let _ = writeln!(
            out,
            "\nQueries: {} total, {} clicks, {} impressions (not joined to pages: the export has no page column)",
            q.count, q.total_clicks, q.total_impressions
        );
        for query in &q.top {
            let _ = writeln!(
                out,
                "  {:>7} clicks {:>8} impr  {:>7}  pos {:>5.1}  {}",
                query.clicks,
                query.impressions,
                pct(query.ctr),
                query.position,
                query.query
            );
        }
    }
    out.trim_end().to_string()
}

fn row_json(row: &GscRow) -> serde_json::Value {
    json!({
        "page": row.page,
        "clicks": row.clicks,
        "impressions": row.impressions,
        "ctr": row.ctr,
        "position": row.position,
        "audit_status": row.audit_status,
        "flags": row.flags,
        "snippet_finding": row.snippet_finding,
        "fail_findings": row.fail_findings,
        "codes": row.codes,
    })
}

/// JSON document with the totals and every list.
pub fn render_json(r: &GscReport) -> String {
    let doc = json!({
        "pages_in_export": r.pages_in_export,
        "total_clicks": r.total_clicks,
        "total_impressions": r.total_impressions,
        "pages_with_impressions": r.pages_with_impressions,
        "audited_pages": r.audited_pages,
        "pages_matched": r.pages_matched,
        "pages_not_audited": r.pages_not_audited,
        "audited_without_impressions_total": r.audited_without_impressions_total,
        "audited_without_impressions": r.audited_without_impressions,
        "indexability_problems": r.indexability_problems.iter().map(row_json).collect::<Vec<_>>(),
        "low_ctr_with_snippet_findings": r.low_ctr_with_snippet_findings.iter().map(row_json).collect::<Vec<_>>(),
        "clicks_with_failing_findings": r.clicks_with_failing_findings.iter().map(row_json).collect::<Vec<_>>(),
        "not_audited_top": r.not_audited_top.iter().map(row_json).collect::<Vec<_>>(),
        "queries": r.queries.as_ref().map(|q| json!({
            "count": q.count,
            "total_clicks": q.total_clicks,
            "total_impressions": q.total_impressions,
            "top": q.top.iter().map(|x| json!({
                "query": x.query,
                "clicks": x.clicks,
                "impressions": x.impressions,
                "ctr": x.ctr,
                "position": x.position,
            })).collect::<Vec<_>>(),
        })),
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_string())
}

/// CSV with one row per joined page in the three problem lists and the not-audited list:
/// `list,page,clicks,impressions,ctr,position,audit_status,flags`.
pub fn render_csv(r: &GscReport) -> String {
    let mut out = String::from("list,page,clicks,impressions,ctr,position,audit_status,flags\n");
    let lists: [(&str, &[GscRow]); 4] = [
        ("indexability_problem", &r.indexability_problems),
        ("low_ctr_snippet", &r.low_ctr_with_snippet_findings),
        ("clicks_failing", &r.clicks_with_failing_findings),
        ("not_audited", &r.not_audited_top),
    ];
    for (name, rows) in lists {
        for row in rows {
            let status = row.audit_status.map_or(String::new(), |s| s.to_string());
            let cells = [
                name.to_string(),
                row.page.clone(),
                row.clicks.to_string(),
                row.impressions.to_string(),
                format!("{:.4}", row.ctr),
                format!("{:.1}", row.position),
                status,
                row.flags.join("; "),
            ];
            let line: Vec<String> = cells.iter().map(|c| csv_escape(c)).collect();
            out.push_str(&line.join(","));
            out.push('\n');
        }
    }
    out
}

/// Render in the requested format.
pub fn render(r: &GscReport, format: OutputFormat) -> String {
    match format {
        OutputFormat::Text => render_text(r),
        OutputFormat::Json => render_json(r),
        OutputFormat::Csv => render_csv(r),
    }
}

#[cfg(test)]
mod tests {
    use super::super::seo_logs::audit_join::{AuditFinding, AuditedPage};
    use super::*;

    const PAGES_CSV: &str = "\u{feff}Top pages,Clicks,Impressions,CTR,Position\r\n\
        https://www.ex.test/,120,\"4,000\",3%,4.2\r\n\
        \"https://ex.test/blog\",5,300,1.67%,9.8\r\n\
        https://ex.test/noindexed,0,250,0%,12.0\r\n\
        https://ex.test/gone,2,150,1.33%,30.0\r\n\
        https://ex.test/unknown,0,10,0%,40\r\n";

    fn audit() -> AuditSnapshot {
        AuditSnapshot {
            start_url: "https://ex.test/".to_string(),
            pages: vec![
                AuditedPage {
                    path: "/".into(),
                    status: 200,
                },
                AuditedPage {
                    path: "/blog".into(),
                    status: 200,
                },
                AuditedPage {
                    path: "/noindexed".into(),
                    status: 200,
                },
                AuditedPage {
                    path: "/gone".into(),
                    status: 404,
                },
                AuditedPage {
                    path: "/no-traffic".into(),
                    status: 200,
                },
            ],
            findings: vec![
                AuditFinding {
                    path: Some("/blog".into()),
                    code: "CORE_TITLE_LENGTH".into(),
                    severity: "Warn".into(),
                    penalized: true,
                },
                AuditFinding {
                    path: Some("/blog".into()),
                    code: "CORE_DESCRIPTION_PRESENT".into(),
                    severity: "Fail".into(),
                    penalized: true,
                },
                AuditFinding {
                    path: Some("/noindexed".into()),
                    code: "NOINDEX".into(),
                    severity: "Warn".into(),
                    penalized: true,
                },
                AuditFinding {
                    path: Some("/".into()),
                    code: "CORE_CANONICAL_TO_HOMEPAGE".into(),
                    severity: "Warn".into(),
                    penalized: true,
                },
                AuditFinding {
                    path: Some("/gone".into()),
                    code: "CRAWL_ROBOTS_BLOCKED_INDEXABLE".into(),
                    severity: "Warn".into(),
                    penalized: true,
                },
                AuditFinding {
                    path: Some("/no-traffic".into()),
                    code: "CORE_TITLE_PRESENT".into(),
                    severity: "Fail".into(),
                    penalized: true,
                },
            ],
            sitemap_urls: Some(5),
        }
    }

    fn options() -> GscOptions {
        GscOptions {
            min_impressions: 100,
            low_ctr: 0.02,
            top: 20,
        }
    }

    fn joined() -> GscReport {
        let pages = parse_pages(PAGES_CSV).unwrap();
        join(&pages, None, &audit(), options())
    }

    #[test]
    fn csv_reader_handles_bom_quotes_commas_and_crlf() {
        let rows = parse_csv(PAGES_CSV).unwrap();
        assert_eq!(
            rows[0],
            vec!["Top pages", "Clicks", "Impressions", "CTR", "Position"]
        );
        assert_eq!(rows[1][0], "https://www.ex.test/");
        assert_eq!(rows[1][2], "4,000");
        assert_eq!(rows[2][0], "https://ex.test/blog");
        assert_eq!(rows.len(), 6);
    }

    #[test]
    fn csv_reader_handles_embedded_newlines_and_escaped_quotes() {
        let rows = parse_csv("a,\"two\nlines\",\"say \"\"hi\"\"\"\n\n,\n").unwrap();
        assert_eq!(rows[0], vec!["a", "two\nlines", "say \"hi\""]);
        assert_eq!(
            rows[1],
            vec!["", ""],
            "a blank line is dropped, a line of one comma is kept"
        );
        assert_eq!(
            parse_csv("a,\"unclosed\n").unwrap_err(),
            "a quoted field is never closed"
        );
    }

    #[test]
    fn numbers_accept_separators_and_percent_signs() {
        let pages = parse_pages(PAGES_CSV).unwrap();
        assert_eq!(pages[0].impressions, 4000);
        assert!((pages[0].ctr - 0.03).abs() < 1e-9);
        assert!((pages[1].ctr - 0.0167).abs() < 1e-9);
        assert_eq!(pages[0].position, 4.2);
        assert!(parse_count("abc", "clicks", 3).is_err());
        assert_eq!(parse_count("", "clicks", 3), Ok(0));
    }

    #[test]
    fn a_missing_column_is_an_argument_error_with_the_names_looked_for() {
        let err = parse_pages("Foo,Bar\n1,2\n").unwrap_err();
        assert!(err.contains("no page column"), "{err}");
        assert!(parse_pages("").is_err());
        assert!(parse_queries("Top pages,Clicks,Impressions\nx,1,2\n").is_err());
    }

    #[test]
    fn www_and_scheme_differences_do_not_break_the_join() {
        assert_eq!(
            join_key("https://www.ex.test/"),
            Some("ex.test/".to_string())
        );
        assert_eq!(
            join_key("http://EX.test/blog/?x=1"),
            Some("ex.test/blog".to_string())
        );
        assert_eq!(join_key("not a url"), None);
        let report = joined();
        assert_eq!(
            report.pages_matched, 4,
            "home, noindexed, gone and blog match; unknown does not"
        );
        assert_eq!(report.pages_not_audited, 1);
        assert_eq!(report.not_audited_top[0].page, "https://ex.test/unknown");
    }

    #[test]
    fn low_ctr_needs_impressions_a_low_rate_and_a_snippet_finding() {
        let pages: Vec<String> = joined()
            .low_ctr_with_snippet_findings
            .into_iter()
            .map(|r| r.page)
            .collect();
        assert_eq!(pages, vec!["https://ex.test/blog".to_string()]);
    }

    #[test]
    fn clicks_with_a_fail_finding_are_ordered_by_clicks() {
        let rows = joined().clicks_with_failing_findings;
        assert_eq!(rows.len(), 1, "home has clicks but only a Warn finding");
        assert_eq!(rows[0].page, "https://ex.test/blog");
        assert_eq!(rows[0].fail_findings, 1);
    }

    #[test]
    fn audited_pages_without_impressions_are_listed() {
        let report = joined();
        assert_eq!(
            report.audited_without_impressions,
            vec!["ex.test/no-traffic".to_string()]
        );
        assert_eq!(report.audited_without_impressions_total, 1);
    }

    #[test]
    fn totals_and_match_counts_are_right() {
        let report = joined();
        assert_eq!(report.pages_in_export, 5);
        assert_eq!(report.total_clicks, 127);
        assert_eq!(report.total_impressions, 4710);
        assert_eq!(report.pages_with_impressions, 5);
        assert_eq!(report.audited_pages, 5);
        assert_eq!(report.pages_matched, 4);
        assert!(report.queries.is_none());
    }

    #[test]
    fn problems_are_ordered_by_impressions() {
        let report = joined();
        let order: Vec<&str> = report
            .indexability_problems
            .iter()
            .map(|r| r.page.as_str())
            .collect();
        assert_eq!(
            order,
            vec![
                "https://www.ex.test/",
                "https://ex.test/noindexed",
                "https://ex.test/gone"
            ]
        );
        let noindexed = &report.indexability_problems[1];
        assert_eq!(noindexed.flags, vec!["noindex"]);
        let gone = &report.indexability_problems[2];
        assert_eq!(gone.flags, vec!["non-200", "blocked by robots"]);
        assert_eq!(gone.audit_status, Some(404));
        assert_eq!(
            report.indexability_problems[0].flags,
            vec!["canonicalised elsewhere"]
        );
    }

    #[test]
    fn export_pages_the_audit_did_not_crawl_are_listed() {
        let report = joined();
        assert_eq!(report.pages_not_audited, 1);
        assert_eq!(report.not_audited_top[0].page, "https://ex.test/unknown");
        assert_eq!(report.not_audited_top[0].audit_status, None);
    }

    #[test]
    fn queries_are_summarised_and_sorted_by_clicks() {
        let queries = parse_queries(
            "Top queries,Clicks,Impressions,CTR,Position\nrust seo,10,200,5%,3.0\nwebfold,40,100,40%,1.0\n",
        )
        .unwrap();
        let pages = parse_pages(PAGES_CSV).unwrap();
        let report = join(&pages, Some(&queries), &audit(), options());
        let summary = report.queries.expect("summary present");
        assert_eq!(summary.count, 2);
        assert_eq!(summary.total_clicks, 50);
        assert_eq!(summary.total_impressions, 300);
        assert_eq!(summary.top[0].query, "webfold");
        assert!((summary.top[0].ctr - 0.4).abs() < 1e-9);
    }

    #[test]
    fn renderers_carry_the_joined_rows() {
        let report = joined();
        let text = render_text(&report);
        assert!(text.starts_with("Search Console join"));
        assert!(text.contains("[noindex]"));
        assert!(text.contains("not audited"));
        let csv = render_csv(&report);
        assert!(csv.starts_with("list,page,clicks,impressions,ctr,position,audit_status,flags\n"));
        assert!(csv.contains(
            "indexability_problem,https://ex.test/noindexed,0,250,0.0000,12.0,200,noindex"
        ));
        let json: serde_json::Value = serde_json::from_str(&render_json(&report)).unwrap();
        assert_eq!(json["pages_matched"], 4);
        assert_eq!(json["indexability_problems"][1]["flags"][0], "noindex");
        assert!(json["queries"].is_null());
    }

    #[test]
    fn option_defaults_are_the_documented_thresholds() {
        let d = GscOptions::default();
        assert_eq!((d.min_impressions, d.top), (100, 20));
        assert!((d.low_ctr - 0.02).abs() < 1e-12);
    }
}
