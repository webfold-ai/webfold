//! Score history: one JSON line per run in `DIR/lighthouse-history.jsonl`. Plain file, no
//! database. Reads are bounded to the last [`MAX_LINES`] lines.
//!
//! An entry holds the run's URL, form factor and time, each page's category scores (0 to 1, as
//! Lighthouse writes them, `null` when unscored), and the site averages.

use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::Report;

/// The history file's name inside the history directory.
pub const FILE_NAME: &str = "lighthouse-history.jsonl";
/// The most recent lines read.
pub const MAX_LINES: usize = 1000;
/// A page's category drop, in points (score times 100), that counts as worse.
pub const WORSE_BY: f64 = 5.0;

/// The history file's path in `dir`.
pub fn file_in(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

/// The entry for a finished run.
pub fn entry(report: &Report) -> Value {
    let form_factor = match report.settings.form_factor {
        crate::lighthouse::FormFactor::Mobile => "mobile",
        crate::lighthouse::FormFactor::Desktop => "desktop",
    };
    let pages: Vec<Value> = report
        .pages
        .iter()
        .map(|p| {
            json!({
                "url": p.summary.url,
                "status": p.summary.status,
                "categories": scores_json(&p.summary.categories),
            })
        })
        .collect();
    let averages: Vec<(&'static str, Option<f64>)> = report
        .summary
        .categories
        .iter()
        .map(|c| (c.id, c.average))
        .collect();
    json!({
        "time": report.fetch_time,
        "url": report.url,
        "form_factor": form_factor,
        "pages": pages,
        "averages": scores_json(&averages),
    })
}

fn scores_json(scores: &[(&'static str, Option<f64>)]) -> Value {
    let map: Map<String, Value> = scores
        .iter()
        .map(|(id, s)| (id.to_string(), s.map_or(Value::Null, |v| json!(v))))
        .collect();
    Value::Object(map)
}

/// Append one entry, creating the directory and the file when they do not exist.
pub fn append(dir: &Path, entry: &Value) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let path = file_in(dir);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    writeln!(file, "{entry}").map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The last [`MAX_LINES`] valid entries, oldest first. A missing file is an empty history.
pub fn read_recent(dir: &Path) -> Result<Vec<Value>, String> {
    let path = file_in(dir);
    let file = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let mut last: VecDeque<String> = VecDeque::with_capacity(MAX_LINES);
    for line in BufReader::new(file).lines() {
        let line = line.map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if last.len() == MAX_LINES {
            last.pop_front();
        }
        last.push_back(line);
    }
    Ok(last
        .iter()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(Value::is_object)
        .collect())
}

fn same_run(entry: &Value, url: &str, form_factor: &str) -> bool {
    entry.get("url").and_then(Value::as_str) == Some(url)
        && entry.get("form_factor").and_then(Value::as_str) == Some(form_factor)
}

/// The most recent entry for this URL and form factor.
pub fn previous<'a>(entries: &'a [Value], url: &str, form_factor: &str) -> Option<&'a Value> {
    entries.iter().rev().find(|e| same_run(e, url, form_factor))
}

/// For every URL and form factor with at least two entries: the last two, oldest first.
pub fn latest_pairs(entries: &[Value]) -> Vec<(String, String, &Value, &Value)> {
    let mut out: Vec<(String, String, &Value, &Value)> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for e in entries.iter().rev() {
        let url = e
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let ff = e
            .get("form_factor")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if seen.iter().any(|(u, f)| *u == url && *f == ff) {
            continue;
        }
        seen.push((url.clone(), ff.clone()));
        let matching: Vec<&Value> = entries.iter().filter(|x| same_run(x, &url, &ff)).collect();
        if matching.len() >= 2 {
            let cur = matching[matching.len() - 1];
            let prev = matching[matching.len() - 2];
            out.push((url, ff, prev, cur));
        }
    }
    out.reverse();
    out
}

/// A category's change between two runs, in points (score times 100).
#[derive(Debug, Clone, PartialEq)]
pub struct CategoryChange {
    pub id: String,
    pub before: Option<f64>,
    pub after: Option<f64>,
}

/// A page whose category dropped by more than [`WORSE_BY`] points.
#[derive(Debug, Clone, PartialEq)]
pub struct WorsePage {
    pub url: String,
    pub category: String,
    pub before: f64,
    pub after: f64,
}

/// The change between two entries.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Comparison {
    pub categories: Vec<CategoryChange>,
    pub worse_pages: Vec<WorsePage>,
}

fn points(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).map(|s| s * 100.0)
}

fn object_keys(v: &Value) -> Vec<String> {
    v.as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}

/// The change from `before` to `after`: site averages per category, and each page present in
/// both runs whose category score dropped by more than [`WORSE_BY`] points.
pub fn compare(before: &Value, after: &Value) -> Comparison {
    let mut cats: Vec<String> = object_keys(after.get("averages").unwrap_or(&Value::Null));
    for id in object_keys(before.get("averages").unwrap_or(&Value::Null)) {
        if !cats.contains(&id) {
            cats.push(id);
        }
    }
    let categories = cats
        .into_iter()
        .map(|id| CategoryChange {
            before: points(before.get("averages").and_then(|a| a.get(&id))),
            after: points(after.get("averages").and_then(|a| a.get(&id))),
            id,
        })
        .collect();

    let mut worse_pages = Vec::new();
    let empty = Vec::new();
    let old_pages = before
        .get("pages")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let new_pages = after
        .get("pages")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    for page in new_pages {
        let url = page.get("url").and_then(Value::as_str).unwrap_or("");
        let Some(old) = old_pages
            .iter()
            .find(|p| p.get("url").and_then(Value::as_str) == Some(url))
        else {
            continue;
        };
        for id in object_keys(page.get("categories").unwrap_or(&Value::Null)) {
            let now = points(page.get("categories").and_then(|c| c.get(&id)));
            let was = points(old.get("categories").and_then(|c| c.get(&id)));
            if let (Some(was), Some(now)) = (was, now) {
                // The epsilon keeps a drop of exactly five points from tipping over on rounding.
                if was - now > WORSE_BY + 1e-9 {
                    worse_pages.push(WorsePage {
                        url: url.to_string(),
                        category: id,
                        before: was,
                        after: now,
                    });
                }
            }
        }
    }
    Comparison {
        categories,
        worse_pages,
    }
}

fn fmt_points(v: Option<f64>) -> String {
    v.map_or("n/a".to_string(), |p| format!("{p:.0}"))
}

/// The comparison as text lines: one per category, then one per worse page.
pub fn comparison_lines(c: &Comparison) -> Vec<String> {
    let mut out = Vec::new();
    for ch in &c.categories {
        let delta = match (ch.before, ch.after) {
            (Some(b), Some(a)) => format!("{:+.0}", a - b),
            _ => "n/a".to_string(),
        };
        out.push(format!(
            "  {}: {} -> {} ({delta})",
            ch.id,
            fmt_points(ch.before),
            fmt_points(ch.after)
        ));
    }
    if c.worse_pages.is_empty() {
        out.push(format!(
            "  no page dropped by more than {WORSE_BY:.0} points"
        ));
    }
    for w in &c.worse_pages {
        out.push(format!(
            "  worse: {} {} {:.0} -> {:.0} ({:+.0})",
            w.url,
            w.category,
            w.before,
            w.after,
            w.after - w.before
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(url: &str, ff: &str, perf: f64, page_perf: f64) -> Value {
        json!({
            "url": url,
            "form_factor": ff,
            "time": "2026-01-01T00:00:00.000Z",
            "pages": [
                {"url": url, "status": 200, "categories": {"performance": page_perf}},
                {"url": format!("{url}about"), "status": 200, "categories": {"performance": 0.95}}
            ],
            "averages": {"performance": perf},
        })
    }

    /// A fresh directory under the system temp dir, unique per test.
    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("webfold-lh-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn append_then_read_back_in_order() {
        let dir = temp_dir("append");
        append(&dir, &run("https://h.test/", "mobile", 0.5, 0.5)).unwrap();
        append(&dir, &run("https://h.test/", "mobile", 0.7, 0.7)).unwrap();
        append(&dir, &run("https://other.test/", "desktop", 0.9, 0.9)).unwrap();
        let entries = read_recent(&dir).unwrap();
        assert_eq!(entries.len(), 3);
        let text = std::fs::read_to_string(file_in(&dir)).unwrap();
        assert_eq!(text.lines().count(), 3);
        let prev = previous(&entries, "https://h.test/", "mobile").unwrap();
        assert_eq!(prev["averages"]["performance"], 0.7);
        assert!(previous(&entries, "https://h.test/", "desktop").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_history_is_empty_and_bad_lines_are_skipped() {
        let dir = temp_dir("missing");
        assert!(read_recent(&dir).unwrap().is_empty());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(file_in(&dir), "not json\n[1]\n{\"url\":\"u\"}\n").unwrap();
        let entries = read_recent(&dir).unwrap();
        assert_eq!(entries.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_only_the_last_thousand_lines() {
        let dir = temp_dir("bounded");
        std::fs::create_dir_all(&dir).unwrap();
        let mut text = String::new();
        for i in 0..1005 {
            text.push_str(&format!("{{\"n\":{i}}}\n"));
        }
        std::fs::write(file_in(&dir), text).unwrap();
        let entries = read_recent(&dir).unwrap();
        assert_eq!(entries.len(), MAX_LINES);
        assert_eq!(entries[0]["n"], 5);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn compare_reports_category_change_and_pages_that_got_worse() {
        let before = run("https://h.test/", "mobile", 0.90, 0.90);
        // The start page drops from 90 to 80 (more than 5 points); the other page is unchanged.
        let after = run("https://h.test/", "mobile", 0.85, 0.80);
        let c = compare(&before, &after);
        let perf = c.categories.iter().find(|x| x.id == "performance").unwrap();
        assert!((perf.before.unwrap() - 90.0).abs() < 1e-9);
        assert!((perf.after.unwrap() - 85.0).abs() < 1e-9);
        assert_eq!(c.worse_pages.len(), 1);
        assert_eq!(c.worse_pages[0].url, "https://h.test/");
        assert!((c.worse_pages[0].before - 90.0).abs() < 1e-9);
        assert!((c.worse_pages[0].after - 80.0).abs() < 1e-9);
        let lines = comparison_lines(&c);
        assert!(
            lines
                .iter()
                .any(|l| l.contains("performance: 90 -> 85 (-5)")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("  worse: https://h.test/ performance")),
            "{lines:?}"
        );
    }

    #[test]
    fn a_drop_of_exactly_five_points_is_not_worse() {
        let before = run("https://h.test/", "mobile", 0.9, 0.90);
        let after = run("https://h.test/", "mobile", 0.9, 0.85);
        assert!(compare(&before, &after).worse_pages.is_empty());
    }

    #[test]
    fn latest_pairs_compares_the_last_two_runs_of_each_url_and_form_factor() {
        let entries = vec![
            run("https://a.test/", "mobile", 0.5, 0.5),
            run("https://a.test/", "mobile", 0.6, 0.6),
            run("https://a.test/", "mobile", 0.7, 0.7),
            run("https://b.test/", "desktop", 0.9, 0.9),
        ];
        let pairs = latest_pairs(&entries);
        assert_eq!(pairs.len(), 1);
        let (url, ff, prev, cur) = &pairs[0];
        assert_eq!((url.as_str(), ff.as_str()), ("https://a.test/", "mobile"));
        assert_eq!(prev["averages"]["performance"], 0.6);
        assert_eq!(cur["averages"]["performance"], 0.7);
    }
}
