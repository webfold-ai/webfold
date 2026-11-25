//! Join the crawler's paths from the access log with an audit report (the JSON that
//! `webfold seo-audit --json` writes).
//!
//! The log has no host, so pages are joined by path only. The audit report lists sitemap URLs
//! as a count (`sitemap_urls`), not as a list, so sitemap membership cannot be reported; the
//! join says so instead of guessing.

use super::report::PathHits;
use crate::seo_urls::path_of;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Shown in place of sitemap membership, which the report cannot give.
pub const SITEMAP_NOTE: &str =
    "the audit report gives only a count of sitemap URLs, so sitemap membership is not checked";

/// Codes listed per row, at most.
const MAX_CODES: usize = 5;
/// A non-200 path is listed when crawlers requested it at least this many times with a non-200.
const NON_200_MIN_HITS: u64 = 2;

/// One audited page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditedPage {
    pub path: String,
    pub status: u16,
}

/// One finding, reduced to what the join uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditFinding {
    pub path: Option<String>,
    pub code: String,
    pub severity: String,
    pub penalized: bool,
}

/// The parts of an audit report the log join reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditSnapshot {
    pub start_url: String,
    pub pages: Vec<AuditedPage>,
    pub findings: Vec<AuditFinding>,
    pub sitemap_urls: Option<u64>,
}

/// Read an audit report. The `pages` array is required; anything else missing is treated as
/// empty.
pub fn parse_audit(doc: &Value) -> Result<AuditSnapshot, String> {
    let pages_json = doc
        .get("pages")
        .and_then(Value::as_array)
        .ok_or("not an audit report: no \"pages\" array")?;
    let mut pages = Vec::new();
    for page in pages_json {
        let Some(url) = page.get("url").and_then(Value::as_str) else {
            continue;
        };
        let Some(path) = path_of(url) else {
            continue;
        };
        let status = page
            .get("status")
            .and_then(Value::as_u64)
            .map_or(0, |s| u16::try_from(s).unwrap_or(0));
        pages.push(AuditedPage { path, status });
    }
    let findings = doc
        .get("findings")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|f| AuditFinding {
            path: f.get("url").and_then(Value::as_str).and_then(path_of),
            code: f
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            severity: f
                .get("severity")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            penalized: f.get("penalized").and_then(Value::as_bool).unwrap_or(true),
        })
        .collect();
    Ok(AuditSnapshot {
        start_url: doc
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        pages,
        findings,
        sitemap_urls: doc.get("sitemap_urls").and_then(Value::as_u64),
    })
}

/// Read the text of an audit report (`webfold seo-audit --json`).
pub fn read_audit_text(text: &str) -> Result<AuditSnapshot, String> {
    let doc: Value =
        serde_json::from_str(text).map_err(|e| format!("the audit report is not JSON: {e}"))?;
    parse_audit(&doc)
}

/// One path in a join list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRow {
    pub path: String,
    /// Crawler requests for this path in the log.
    pub crawler_hits: u64,
    pub statuses: Vec<(u16, u64)>,
    /// The status the audit recorded for this path, when the audit crawled it.
    pub audit_status: Option<u16>,
    /// Warn and Fail findings on this path.
    pub findings: usize,
    pub codes: Vec<String>,
    pub bots: Vec<&'static str>,
}

/// The join between the log and the audit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditJoin {
    pub audited_pages: usize,
    pub sitemap_urls: Option<u64>,
    pub sitemap_note: &'static str,
    /// Paths crawlers requested that the audit did not crawl, most requested first.
    pub crawled_not_audited_total: usize,
    pub crawled_not_audited: Vec<JoinRow>,
    /// Audited paths no crawler requested in the log's period.
    pub audited_not_crawled_total: usize,
    pub audited_not_crawled: Vec<String>,
    /// Audited paths with Warn or Fail findings that crawlers requested, most requested first.
    pub audited_with_findings_crawled: Vec<JoinRow>,
    /// Paths crawlers kept requesting with a non-200 status, or that the audit recorded as
    /// non-200 and crawlers requested.
    pub non_200_crawled: Vec<JoinRow>,
}

fn row(
    path: &str,
    crawl: &PathHits,
    audit_status: Option<u16>,
    findings: &[&AuditFinding],
) -> JoinRow {
    let mut codes: Vec<String> = Vec::new();
    for f in findings {
        if !codes.contains(&f.code) && codes.len() < MAX_CODES {
            codes.push(f.code.clone());
        }
    }
    JoinRow {
        path: path.to_string(),
        crawler_hits: crawl.hits,
        statuses: crawl.statuses.iter().map(|(s, n)| (*s, *n)).collect(),
        audit_status,
        findings: findings.len(),
        codes,
        bots: crawl.bots.iter().copied().collect(),
    }
}

/// Most requested first, then by path.
fn by_hits(rows: &mut [JoinRow]) {
    rows.sort_by(|a, b| {
        b.crawler_hits
            .cmp(&a.crawler_hits)
            .then(a.path.cmp(&b.path))
    });
}

/// Join the audit with the crawler's paths (the log's crawler requests, one entry per path).
pub fn join(snapshot: &AuditSnapshot, crawled: &[PathHits], top: usize) -> AuditJoin {
    // The first audited page per path wins; the audit's own dedupe keeps these unique in
    // practice.
    let mut audit_status: BTreeMap<&str, u16> = BTreeMap::new();
    for page in &snapshot.pages {
        audit_status
            .entry(page.path.as_str())
            .or_insert(page.status);
    }
    let crawl: HashMap<&str, &PathHits> = crawled.iter().map(|p| (p.path.as_str(), p)).collect();

    let mut findings_by_path: BTreeMap<&str, Vec<&AuditFinding>> = BTreeMap::new();
    for f in &snapshot.findings {
        if let (Some(path), "Warn" | "Fail") = (f.path.as_deref(), f.severity.as_str()) {
            findings_by_path.entry(path).or_default().push(f);
        }
    }

    let mut not_audited: Vec<JoinRow> = crawled
        .iter()
        .filter(|p| !audit_status.contains_key(p.path.as_str()))
        .map(|p| row(&p.path, p, None, &[]))
        .collect();
    by_hits(&mut not_audited);
    let not_audited_total = not_audited.len();
    not_audited.truncate(top);

    let mut not_crawled: BTreeSet<&str> = BTreeSet::new();
    for path in audit_status.keys() {
        if !crawl.contains_key(path) {
            not_crawled.insert(path);
        }
    }
    let not_crawled_total = not_crawled.len();
    let not_crawled: Vec<String> = not_crawled
        .into_iter()
        .take(top)
        .map(str::to_string)
        .collect();

    let mut with_findings: Vec<JoinRow> = findings_by_path
        .iter()
        .filter_map(|(path, findings)| {
            let hits = crawl.get(path)?;
            Some(row(path, hits, audit_status.get(path).copied(), findings))
        })
        .collect();
    by_hits(&mut with_findings);
    with_findings.truncate(top);

    let mut non_200: Vec<JoinRow> = crawled
        .iter()
        .filter_map(|p| {
            let non_200_hits: u64 = p
                .statuses
                .iter()
                .filter(|(s, _)| **s != 200)
                .map(|(_, n)| n)
                .sum();
            let audited = audit_status.get(p.path.as_str()).copied();
            let audit_non_200 = audited.is_some_and(|s| s != 200);
            if non_200_hits >= NON_200_MIN_HITS || audit_non_200 {
                let findings = findings_by_path
                    .get(p.path.as_str())
                    .map_or(&[][..], Vec::as_slice);
                Some(row(&p.path, p, audited, findings))
            } else {
                None
            }
        })
        .collect();
    by_hits(&mut non_200);
    non_200.truncate(top);

    AuditJoin {
        audited_pages: audit_status.len(),
        sitemap_urls: snapshot.sitemap_urls,
        sitemap_note: SITEMAP_NOTE,
        crawled_not_audited_total: not_audited_total,
        crawled_not_audited: not_audited,
        audited_not_crawled_total: not_crawled_total,
        audited_not_crawled: not_crawled,
        audited_with_findings_crawled: with_findings,
        non_200_crawled: non_200,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn audit_doc() -> Value {
        json!({
            "url": "https://ex.test/",
            "overall_score": 80,
            "sitemap_urls": 4,
            "pages": [
                {"url": "https://ex.test/", "status": 200},
                {"url": "https://ex.test/blog/a", "status": 200},
                {"url": "https://ex.test/blog/b", "status": 200},
                {"url": "https://ex.test/old", "status": 404},
                {"url": "https://ex.test/", "status": 200}
            ],
            "findings": [
                {"category": "meta", "code": "CORE_TITLE_LENGTH", "severity": "Warn",
                 "message": "m", "url": "https://ex.test/blog/a", "penalized": true},
                {"category": "meta", "code": "CORE_DESCRIPTION_PRESENT", "severity": "Fail",
                 "message": "m", "url": "https://ex.test/blog/a", "penalized": true},
                {"category": "meta", "code": "NOINDEX", "severity": "Info",
                 "message": "m", "url": "https://ex.test/blog/b", "penalized": false},
                {"category": "links", "code": "LINK_BROKEN", "severity": "Fail",
                 "message": "m", "url": null, "penalized": true}
            ]
        })
    }

    fn hits(path: &str, statuses: &[(u16, u64)], bots: &[&'static str]) -> PathHits {
        let statuses: BTreeMap<u16, u64> = statuses.iter().copied().collect();
        PathHits {
            path: path.to_string(),
            hits: statuses.values().sum(),
            bytes: 0,
            statuses,
            bots: bots.iter().copied().collect(),
        }
    }

    #[test]
    fn audit_report_is_read_and_a_non_report_is_refused() {
        let snap = parse_audit(&audit_doc()).expect("reads");
        assert_eq!(snap.pages.len(), 5);
        assert_eq!(snap.pages[0].path, "/");
        assert_eq!(snap.findings.len(), 4);
        assert_eq!(snap.findings[3].path, None);
        assert_eq!(snap.sitemap_urls, Some(4));
        assert!(parse_audit(&json!({"score": 1})).is_err());
    }

    #[test]
    fn crawled_pages_the_audit_missed_are_listed_by_hits() {
        let snap = parse_audit(&audit_doc()).unwrap();
        let crawled = vec![
            hits("/", &[(200, 5)], &["Googlebot"]),
            hits("/blog/a", &[(200, 1)], &["Googlebot"]),
            hits("/new-page", &[(200, 9)], &["GPTBot"]),
            hits("/tmp", &[(200, 2)], &["Bingbot"]),
        ];
        let join = join(&snap, &crawled, 20);
        assert_eq!(join.crawled_not_audited_total, 2);
        let paths: Vec<&str> = join
            .crawled_not_audited
            .iter()
            .map(|r| r.path.as_str())
            .collect();
        assert_eq!(paths, vec!["/new-page", "/tmp"]);
        assert_eq!(join.crawled_not_audited[0].audit_status, None);
        assert_eq!(join.sitemap_note, SITEMAP_NOTE);
    }

    #[test]
    fn audited_pages_no_crawler_requested_are_listed() {
        let snap = parse_audit(&audit_doc()).unwrap();
        let crawled = vec![hits("/", &[(200, 5)], &["Googlebot"])];
        let join = join(&snap, &crawled, 20);
        assert_eq!(join.audited_pages, 4, "the duplicate home page counts once");
        assert_eq!(join.audited_not_crawled, vec!["/blog/a", "/blog/b", "/old"]);
        assert_eq!(join.audited_not_crawled_total, 3);
    }

    #[test]
    fn audited_pages_with_findings_that_crawlers_hit_are_ranked() {
        let snap = parse_audit(&audit_doc()).unwrap();
        let crawled = vec![
            hits("/blog/a", &[(200, 7)], &["Googlebot"]),
            hits("/blog/b", &[(200, 20)], &["Googlebot"]),
            hits("/", &[(200, 50)], &["Googlebot"]),
        ];
        let join = join(&snap, &crawled, 20);
        let rows = &join.audited_with_findings_crawled;
        assert_eq!(
            rows.len(),
            1,
            "/ has no findings, /blog/b has only an Info one"
        );
        assert_eq!(rows[0].path, "/blog/a");
        assert_eq!(rows[0].findings, 2);
        assert_eq!(
            rows[0].codes,
            vec!["CORE_TITLE_LENGTH", "CORE_DESCRIPTION_PRESENT"]
        );
        assert_eq!(rows[0].audit_status, Some(200));
    }

    #[test]
    fn non_200_pages_crawlers_keep_requesting_are_listed() {
        let snap = parse_audit(&audit_doc()).unwrap();
        let crawled = vec![
            hits("/old", &[(404, 3)], &["Googlebot"]),
            hits("/once", &[(404, 1)], &["Googlebot"]),
            hits("/", &[(200, 9)], &["Googlebot"]),
        ];
        let join = join(&snap, &crawled, 20);
        let paths: Vec<&str> = join
            .non_200_crawled
            .iter()
            .map(|r| r.path.as_str())
            .collect();
        assert_eq!(paths, vec!["/old"], "one 404 is not repeated; / is 200");
        assert_eq!(join.non_200_crawled[0].audit_status, Some(404));
        assert_eq!(join.non_200_crawled[0].statuses, vec![(404, 3)]);
    }

    #[test]
    fn audit_non_200_with_crawler_hits_is_listed_even_once() {
        let snap = parse_audit(&audit_doc()).unwrap();
        let crawled = vec![hits("/old", &[(200, 1)], &["Googlebot"])];
        let join = join(&snap, &crawled, 20);
        assert_eq!(join.non_200_crawled.len(), 1);
        assert_eq!(join.non_200_crawled[0].audit_status, Some(404));
    }

    #[test]
    fn list_limits_apply_but_totals_do_not() {
        let snap = parse_audit(&audit_doc()).unwrap();
        let crawled: Vec<PathHits> = (0..5)
            .map(|i| hits(&format!("/x{i}"), &[(200, 1)], &["GPTBot"]))
            .collect();
        let join = join(&snap, &crawled, 2);
        assert_eq!(join.crawled_not_audited.len(), 2);
        assert_eq!(join.crawled_not_audited_total, 5);
    }
}
