//! The persisted envelope of one audit run: one file per finding category under a run directory,
//! each a table and a list a person reads, with one machine-readback line at the end; written one
//! category at a time, so an interrupted long run keeps its completed categories. `resume` reads
//! each category back from its file instead of rebuilding it, rebuilds a file that is missing or
//! has no readable marker, and never mixes in the file of a category the current run does not
//! have (a behavioral port of the persistence half of the source suite's `envelope.py`;
//! everyinfra/seo-skills; see ATTRIBUTION.md).
//!
//! The layout: `<run dir>/findings/<category>.md` per category with at least one finding, in the
//! catalogue's category order, then `<run dir>/envelope.json` with every category's payload. A
//! file's readback line is `<!-- webfold-envelope-category-v1 {json} -->` and is the only part
//! `resume` trusts.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::seo_audit::SiteReport;

/// The marker every category file's readback line starts with.
pub const MARKER: &str = "webfold-envelope-category-v1";
/// The run directory, relative to the working directory, when none is given.
pub const DEFAULT_OUT_DIR: &str = "audit-run";
/// Affected URLs listed per finding; the rest are counted only.
pub const URL_CAP: usize = 20;

/// One finding of one category, as the file lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryFinding {
    pub rule_id: String,
    /// `fail`, `warn` or `info`.
    pub severity: String,
    /// Pages (or the one site) the finding touches.
    pub affected: usize,
    pub title: String,
    /// The first `URL_CAP` affected URLs; `(site)` for a site-level finding.
    pub affected_urls: Vec<String>,
}

/// One category's findings, the payload the readback line carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryPayload {
    /// The canonical category id.
    pub name: String,
    pub findings: Vec<CategoryFinding>,
}

/// The categories with findings, in the catalogue's category order, one payload each.
pub fn payloads(report: &SiteReport) -> Vec<CategoryPayload> {
    let mut order: Vec<&'static str> = crate::seo_score::CATEGORY_IDS.to_vec();
    for f in &report.findings {
        if !order.contains(&f.category) {
            order.push(f.category);
        }
    }
    order
        .into_iter()
        .filter_map(|category| {
            let mut findings: Vec<&crate::seo_audit::Finding> = report
                .findings
                .iter()
                .filter(|f| f.category == category)
                .collect();
            if findings.is_empty() {
                return None;
            }
            // one row per code: the most severe instance, the pages it touches
            findings.sort_by_key(|f| f.code);
            let mut rows: Vec<CategoryFinding> = Vec::new();
            for f in findings {
                let url = f.url.clone().unwrap_or_else(|| "(site)".to_string());
                match rows.iter_mut().find(|r| r.rule_id == f.code) {
                    Some(row) => {
                        let severity = crate::seo_report::health::severity_name(f.severity);
                        if severity_rank(severity) < severity_rank(&row.severity) {
                            row.severity = severity.to_string();
                        }
                        if !row.affected_urls.contains(&url) {
                            row.affected += 1;
                            if row.affected_urls.len() < URL_CAP {
                                row.affected_urls.push(url);
                            }
                        }
                    }
                    None => rows.push(CategoryFinding {
                        rule_id: f.code.to_string(),
                        severity: crate::seo_report::health::severity_name(f.severity).to_string(),
                        affected: 1,
                        title: f.message.clone(),
                        affected_urls: vec![url],
                    }),
                }
            }
            rows.sort_by(|a, b| {
                severity_rank(&a.severity)
                    .cmp(&severity_rank(&b.severity))
                    .then(a.rule_id.cmp(&b.rule_id))
            });
            Some(CategoryPayload {
                name: category.to_string(),
                findings: rows,
            })
        })
        .collect()
}

fn severity_rank(severity: &str) -> u8 {
    match severity {
        "fail" => 0,
        "warn" => 1,
        _ => 2,
    }
}

/// The category file: a table, then one section per finding, then the readback line.
pub fn render_category_md(payload: &CategoryPayload, total_pages: usize) -> String {
    let mut l = vec![
        format!("# findings: {}", payload.name),
        String::new(),
        format!(
            "{} finding(s); the {MARKER} comment line at the end is the machine readback (resume depends on it; do not delete it)",
            payload.findings.len()
        ),
        String::new(),
        "| rule_id | severity | affected | title |".to_string(),
        "|---|---|---|---|".to_string(),
    ];
    for f in &payload.findings {
        l.push(format!(
            "| {} | {} | {}/{} | {} |",
            f.rule_id, f.severity, f.affected, total_pages, f.title
        ));
    }
    l.push(String::new());
    l.push("## Details".to_string());
    for f in &payload.findings {
        l.push(String::new());
        l.push(format!(
            "### {} [{}] {}/{}",
            f.rule_id, f.severity, f.affected, total_pages
        ));
        l.push(format!("- description: {}", f.title));
        l.push(format!("- affected_urls({}):", f.affected_urls.len()));
        if f.affected_urls.is_empty() {
            l.push("  - (none)".to_string());
        }
        for u in &f.affected_urls {
            l.push(format!("  - {u}"));
        }
    }
    let data = serde_json::to_string(&payload_json(payload)).unwrap_or_default();
    l.push(String::new());
    l.push(format!("<!-- {MARKER} {data} -->"));
    l.push(String::new());
    l.join("\n")
}

fn payload_json(payload: &CategoryPayload) -> Value {
    json!({
        "name": payload.name,
        "findings": payload.findings.iter().map(|f| json!({
            "rule_id": f.rule_id, "severity": f.severity, "affected": f.affected,
            "title": f.title, "affected_urls": f.affected_urls,
        })).collect::<Vec<_>>(),
    })
}

fn payload_from_json(v: &Value) -> Option<CategoryPayload> {
    let name = v.get("name")?.as_str()?.to_string();
    let findings = v
        .get("findings")?
        .as_array()?
        .iter()
        .map(|f| {
            Some(CategoryFinding {
                rule_id: f.get("rule_id")?.as_str()?.to_string(),
                severity: f.get("severity")?.as_str()?.to_string(),
                affected: f.get("affected")?.as_u64()? as usize,
                title: f.get("title")?.as_str()?.to_string(),
                affected_urls: f
                    .get("affected_urls")?
                    .as_array()?
                    .iter()
                    .map(|u| u.as_str().map(str::to_string))
                    .collect::<Option<Vec<_>>>()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(CategoryPayload { name, findings })
}

/// The payload of a category file's readback line; `None` without a marker, with a marker that
/// is not JSON, or with one that is not a category payload (the caller rebuilds the category).
pub fn parse_category_md(text: &str) -> Option<CategoryPayload> {
    let prefix = format!("<!-- {MARKER} ");
    text.lines()
        .map(str::trim)
        .filter(|l| l.starts_with(&prefix) && l.ends_with("-->"))
        .find_map(|l| serde_json::from_str::<Value>(&l[prefix.len()..l.len() - 3]).ok())
        .and_then(|v| payload_from_json(&v))
}

/// Write a text file with a trailing newline, replacing what was there.
pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)
}

fn findings_dir(dir: &Path) -> PathBuf {
    dir.join("findings")
}

fn category_path(dir: &Path, category: &str) -> PathBuf {
    findings_dir(dir).join(format!("{category}.md"))
}

/// Persist the run: one category file after another, then `envelope.json`. Returns the files
/// written. A category already on disk is overwritten (resume is the caller's decision).
pub fn persist(dir: &Path, report: &SiteReport, total_pages: usize) -> io::Result<Vec<PathBuf>> {
    let all = payloads(report);
    let mut written = Vec::new();
    for payload in &all {
        let path = category_path(dir, &payload.name);
        write_text(&path, &render_category_md(payload, total_pages))?;
        written.push(path);
    }
    let envelope = dir.join("envelope.json");
    let document = json!({
        "marker": MARKER,
        "total_pages": total_pages,
        "categories": all.iter().map(payload_json).collect::<Vec<_>>(),
    });
    let text = serde_json::to_string_pretty(&document).unwrap_or_default();
    write_text(&envelope, &format!("{text}\n"))?;
    written.push(envelope);
    Ok(written)
}

/// What a resume did with each category.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resumed {
    /// Categories read back from their file, as the file has them.
    pub kept: Vec<CategoryPayload>,
    /// Categories with no file, or a file without a readable marker: computed afresh.
    pub rebuilt: Vec<CategoryPayload>,
    /// Files of categories the current run does not have: listed, never mixed in.
    pub stale: Vec<String>,
}

/// Resume a run: for every category the report has, read the category file back when it exists
/// and parses, compute it afresh otherwise; a file for a category the report does not have is
/// stale and is ignored.
pub fn resume(dir: &Path, report: &SiteReport) -> Resumed {
    let mut out = Resumed::default();
    let all = payloads(report);
    let current: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
    for payload in all {
        let path = category_path(dir, &payload.name);
        let read_back = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| parse_category_md(&text));
        match read_back {
            Some(from_disk) => out.kept.push(from_disk),
            None => out.rebuilt.push(payload),
        }
    }
    if let Ok(entries) = std::fs::read_dir(findings_dir(dir)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if let Some(category) = name.strip_suffix(".md") {
                if !current.iter().any(|c| c == category) {
                    out.stale.push(category.to_string());
                }
            }
        }
    }
    out.stale.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo::SignalSeverity;
    use crate::seo_audit::Finding;
    use crate::seo_score::Scores;

    fn report(
        findings: Vec<(&'static str, &'static str, SignalSeverity, Option<String>)>,
    ) -> SiteReport {
        SiteReport {
            score: 80,
            category_scores: Scores::default(),
            bucket_scores: Scores::default(),
            pages: Vec::new(),
            findings: findings
                .into_iter()
                .map(|(code, message, severity, url)| Finding {
                    category: crate::seo_report::catalogue::entries()
                        .iter()
                        .find(|e| e.code == code)
                        .map_or("technical", |e| e.category),
                    code,
                    severity,
                    message: message.to_string(),
                    url,
                    penalized: true,
                    also: Vec::new(),
                })
                .collect(),
            categories: Default::default(),
        }
    }

    fn sample() -> SiteReport {
        let mut findings: Vec<(&'static str, &'static str, SignalSeverity, Option<String>)> = vec![
            (
                "MISSING_TITLE",
                "the page has no title",
                SignalSeverity::Warn,
                Some("https://s.test/1".to_string()),
            ),
            (
                "MISSING_TITLE",
                "the page has no title",
                SignalSeverity::Warn,
                Some("https://s.test/2".to_string()),
            ),
            (
                "MISSING_DESC",
                "the page has no meta description",
                SignalSeverity::Warn,
                Some("https://s.test/1".to_string()),
            ),
            (
                "ROBOTS_MISSING",
                "no robots.txt at the root",
                SignalSeverity::Warn,
                None,
            ),
        ];
        for i in 0..25 {
            findings.push((
                "LINK_ORPHAN_PAGE",
                "nothing links to this page",
                SignalSeverity::Warn,
                Some(format!("https://s.test/orphan/{i}")),
            ));
        }
        report(findings)
    }

    fn run_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("webfold-seo-envelope-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    // ── `test_partial_persist_writes_category_files_content` ──────────────────────────────

    #[test]
    fn persist_writes_each_category_file_with_its_table_details_and_marker() {
        let dir = run_dir("persist");
        let report = sample();
        let written = persist(&dir, &report, 30).expect("persist");
        // three categories with findings (core, links, crawlability) and the envelope
        assert_eq!(written.len(), 4, "{written:?}");
        assert!(written.iter().all(|p| p.starts_with(&dir)));
        assert!(dir.join("envelope.json").is_file());
        let links = std::fs::read_to_string(dir.join("findings/links.md")).unwrap();
        assert!(links.starts_with("# findings: links\n"));
        assert!(links.contains("1 finding(s); the webfold-envelope-category-v1 comment line"));
        assert!(links.contains("| LINK_ORPHAN_PAGE | warn | 25/30 | nothing links to this page |"));
        assert!(links.contains("### LINK_ORPHAN_PAGE [warn] 25/30"));
        assert!(
            links.contains("- affected_urls(20):"),
            "the list is capped at 20"
        );
        assert!(
            !links.contains("orphan/20\n"),
            "the 21st URL is counted, not listed"
        );
        // the readback line round-trips the payload
        let payload = payloads(&report)
            .into_iter()
            .find(|p| p.name == "links")
            .unwrap();
        assert_eq!(payload.findings[0].affected, 25);
        assert_eq!(payload.findings[0].affected_urls.len(), URL_CAP);
        assert_eq!(parse_category_md(&links), Some(payload));
        // one row per code, the most severe instance named, sites counted once
        let content = payloads(&report)
            .into_iter()
            .find(|p| p.name == "core")
            .unwrap();
        assert_eq!(content.findings.len(), 2);
        assert_eq!(content.findings[0].rule_id, "MISSING_DESC");
        assert_eq!(content.findings[0].affected, 1);
        assert_eq!(content.findings[1].affected, 2, "two pages miss a title");
        let crawlability = std::fs::read_to_string(dir.join("findings/crawlability.md")).unwrap();
        assert!(crawlability.contains("### ROBOTS_MISSING [warn] 1/30\n- description: no robots.txt at the root\n- affected_urls(1):\n  - (site)"), "{crawlability}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── `test_resume_reads_back_from_disk_and_skips_rebuild` ──────────────────────────────

    #[test]
    fn resume_reads_every_category_back_and_rebuilds_none() {
        let dir = run_dir("resume");
        let report = sample();
        persist(&dir, &report, 30).unwrap();
        let resumed = resume(&dir, &report);
        assert!(resumed.rebuilt.is_empty(), "{:?}", resumed.rebuilt);
        assert!(resumed.stale.is_empty(), "{:?}", resumed.stale);
        assert_eq!(
            resumed.kept,
            payloads(&report),
            "what the files hold is what was computed"
        );
        // the file's content is what comes back, not the report's: edit a file, resume returns the edit
        let path = dir.join("findings/links.md");
        let edited = std::fs::read_to_string(&path)
            .unwrap()
            .replace("nothing links to this page", "edited by hand");
        std::fs::write(&path, edited).unwrap();
        let resumed = resume(&dir, &report);
        assert_eq!(
            resumed
                .kept
                .iter()
                .find(|p| p.name == "links")
                .unwrap()
                .findings[0]
                .title,
            "edited by hand"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── `test_resume_rebuilds_missing_and_ignores_stale` ──────────────────────────────────

    #[test]
    fn resume_rebuilds_a_missing_or_markerless_file_and_ignores_a_stale_one() {
        let dir = run_dir("stale");
        let report = sample();
        persist(&dir, &report, 30).unwrap();
        // a file without its marker is rebuilt
        std::fs::write(
            dir.join("findings/links.md"),
            "# findings: links\n\nno marker here\n",
        )
        .unwrap();
        // a missing file is rebuilt
        std::fs::remove_file(dir.join("findings/core.md")).unwrap();
        // a file of a category this run does not have is stale
        std::fs::write(dir.join("findings/security.md"), "# findings: security\n<!-- webfold-envelope-category-v1 {\"name\":\"security\",\"findings\":[]} -->\n").unwrap();
        // a directory entry that is not a category file is ignored silently
        std::fs::write(dir.join("findings/notes.txt"), "scratch").unwrap();
        let resumed = resume(&dir, &report);
        let names = |v: &[CategoryPayload]| v.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        assert_eq!(
            names(&resumed.kept),
            vec!["crawlability"],
            "the catalogue's category order: core, links, crawlability"
        );
        assert_eq!(names(&resumed.rebuilt), vec!["core", "links"]);
        assert_eq!(resumed.stale, vec!["security"]);
        assert_eq!(
            parse_category_md("# findings: links\n\nno marker here\n"),
            None
        );
        assert_eq!(
            parse_category_md("<!-- webfold-envelope-category-v1 not json -->"),
            None
        );
        assert_eq!(
            parse_category_md(
                "<!-- webfold-envelope-category-v1 {\"name\":\"x\",\"findings\":\"no\"} -->"
            ),
            None
        );
        // an empty run directory resumes everything
        let empty = run_dir("empty");
        let resumed = resume(&empty, &report);
        assert!(resumed.kept.is_empty() && resumed.stale.is_empty());
        assert_eq!(
            names(&resumed.rebuilt),
            vec!["core", "links", "crawlability"]
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&empty);
    }
}
