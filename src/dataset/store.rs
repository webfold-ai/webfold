//! The harvested-dataset archive: an append-only JSONL file of v1 records beside the WARCs.
//!
//! `<archive root>/datasets.v1.jsonl`, one record per line. The WARC holds the bytes and the
//! record's `discovered_via` names the WARC record they came from, so the catalog is always
//! re-derivable from the archive. Search is a small in-memory ranking over the file: archives of
//! harvested dataset records are thousands of lines, not millions.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::record::{validate_v1, DatasetRecord};

pub const STORE_FILE: &str = "datasets.v1.jsonl";

#[derive(Debug, Clone)]
pub struct DatasetStore {
    path: PathBuf,
}

/// Records read from the file, and how many lines could not be used.
#[derive(Debug, Default)]
pub struct Loaded {
    pub records: Vec<Value>,
    pub skipped_lines: usize,
}

impl DatasetStore {
    pub fn in_dir(archive_root: &Path) -> Self {
        Self {
            path: archive_root.join(STORE_FILE),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Loaded {
        let mut out = Loaded::default();
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return out;
        };
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            match serde_json::from_str::<Value>(line) {
                Ok(v) if validate_v1(&v).is_ok() => out.records.push(v),
                _ => out.skipped_lines += 1,
            }
        }
        out
    }

    /// Append `records`, skipping any whose (id, response digest) is already stored: re-crawling an
    /// unchanged page adds nothing, a changed page adds a new version. Returns how many were added.
    pub fn append(&self, records: &[DatasetRecord]) -> std::io::Result<usize> {
        if records.is_empty() {
            return Ok(0);
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut seen: HashSet<(String, String)> = self
            .load()
            .records
            .iter()
            .map(|v| (id_of(v), digest_of(v)))
            .collect();
        let mut buf = String::new();
        let mut added = 0;
        for r in records {
            if seen.insert((
                r.id.clone(),
                r.provenance.response_sha256.clone().unwrap_or_default(),
            )) {
                buf.push_str(&r.to_json().to_string());
                buf.push('\n');
                added += 1;
            }
        }
        if added > 0 {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)?
                .write_all(buf.as_bytes())?;
        }
        Ok(added)
    }

    /// Ranked search over the latest version of each stored record. `sources` empty means all.
    pub fn search(&self, query: &str, sources: &[String], limit: usize) -> Vec<Value> {
        let terms = tokens(query);
        if terms.is_empty() {
            return Vec::new();
        }
        let mut scored: Vec<(u32, Value)> = latest_versions(self.load().records)
            .into_iter()
            .filter(|v| {
                sources.is_empty()
                    || sources
                        .iter()
                        .any(|s| Some(s.as_str()) == v["source"].as_str())
            })
            .filter_map(|v| score(&v, &terms).map(|s| (s, v)))
            .collect();
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1["updated_at"].as_str().cmp(&a.1["updated_at"].as_str()))
                .then_with(|| a.1["id"].as_str().cmp(&b.1["id"].as_str()))
        });
        scored.into_iter().take(limit).map(|(_, v)| v).collect()
    }

    /// The latest stored version of the record with this `id`, or whose `url` equals it.
    pub fn show(&self, id_or_url: &str) -> Option<Value> {
        let all = latest_versions(self.load().records);
        all.iter()
            .find(|v| v["id"].as_str() == Some(id_or_url))
            .or_else(|| all.iter().find(|v| v["url"].as_str() == Some(id_or_url)))
            .cloned()
    }
}

fn id_of(v: &Value) -> String {
    v["id"].as_str().unwrap_or_default().to_string()
}

fn digest_of(v: &Value) -> String {
    v["provenance"]["response_sha256"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// One record per id: the one with the greatest `retrieved_at` (later lines win ties).
fn latest_versions(records: Vec<Value>) -> Vec<Value> {
    let mut order: Vec<String> = Vec::new();
    let mut best: HashMap<String, Value> = HashMap::new();
    for v in records {
        let id = id_of(&v);
        match best.get(&id) {
            Some(old) if old["retrieved_at"].as_str() > v["retrieved_at"].as_str() => {}
            Some(_) => {
                best.insert(id, v);
            }
            None => {
                order.push(id.clone());
                best.insert(id, v);
            }
        }
    }
    order
        .into_iter()
        .filter_map(|id| best.remove(&id))
        .collect()
}

fn tokens(s: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty() && seen.insert(t.to_string()))
        .map(str::to_string)
        .collect()
}

/// Field-weighted term matching: title 5, tags 3, formats and id 2, description 1; a record
/// matching every query term gets a bonus. `None` when no term matches at all.
fn score(v: &Value, terms: &[String]) -> Option<u32> {
    let lower = |x: &Value| x.as_str().unwrap_or_default().to_lowercase();
    let join = |x: &Value| {
        x.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default()
            .to_lowercase()
    };
    let fields = [
        (5, lower(&v["title"])),
        (3, join(&v["tags"])),
        (2, join(&v["formats"])),
        (2, lower(&v["id"])),
        (1, lower(&v["description"])),
    ];
    let (mut total, mut matched) = (0, 0);
    for t in terms {
        let w: u32 = fields
            .iter()
            .filter(|(_, text)| text.contains(t.as_str()))
            .map(|(w, _)| w)
            .sum();
        if w > 0 {
            matched += 1;
            total += w;
        }
    }
    (matched > 0).then(|| total + if matched == terms.len() { 10 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::record::{Access, Licence, Provenance};

    fn rec(id: &str, title: &str, tags: &[&str], sha: &str, retrieved: &str) -> DatasetRecord {
        DatasetRecord {
            source: "schema-org".into(),
            id: id.into(),
            kind: "dataset".into(),
            title: Some(title.into()),
            description: None,
            url: Some(format!("https://e.org/{id}")),
            licence: Licence {
                raw: None,
                spdx: None,
                class: "unknown".into(),
            },
            access: Access::default(),
            revision: None,
            size_bytes: None,
            files: None,
            formats: None,
            modalities: None,
            languages: None,
            tags: Some(tags.iter().map(|s| s.to_string()).collect()),
            downloads: None,
            likes: None,
            updated_at: None,
            retrieved_at: Some(retrieved.into()),
            discovered_via: None,
            provenance: Provenance {
                response_sha256: Some(sha.into()),
                ..Default::default()
            },
        }
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "webfold-dataset-store-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn append_dedupes_and_search_ranks() {
        let dir = tmp("rank");
        let s = DatasetStore::in_dir(&dir);
        let n = s
            .append(&[
                rec("a", "Sea level rise", &["ocean"], "h1", "2025-01-01"),
                rec(
                    "b",
                    "Ocean temperature",
                    &["sea", "ocean"],
                    "h2",
                    "2025-01-01",
                ),
                rec("c", "Road safety", &["roads"], "h3", "2025-01-01"),
            ])
            .unwrap();
        assert_eq!(n, 3);
        assert_eq!(
            s.append(&[rec("a", "Sea level rise", &[], "h1", "2025-02-01")])
                .unwrap(),
            0,
            "same page digest"
        );
        let hits = s.search("sea ocean", &[], 10);
        let ids: Vec<_> = hits.iter().map(|v| v["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["b", "a"], "b matches both terms in title+tags");
        assert!(s.search("zzz", &[], 10).is_empty());
        assert!(s.search("sea", &["kaggle".to_string()], 10).is_empty());
        assert_eq!(s.search("sea ocean", &[], 1).len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn changed_page_adds_a_version_and_show_returns_the_latest() {
        let dir = tmp("version");
        let s = DatasetStore::in_dir(&dir);
        s.append(&[rec("a", "Old title", &[], "h1", "2025-01-01")])
            .unwrap();
        assert_eq!(
            s.append(&[rec("a", "New title", &[], "h2", "2025-03-01")])
                .unwrap(),
            1
        );
        assert_eq!(s.show("a").unwrap()["title"], "New title");
        assert_eq!(s.show("https://e.org/a").unwrap()["title"], "New title");
        assert_eq!(s.search("title", &[], 10).len(), 1, "one hit per id");
        assert!(s.show("nope").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unreadable_lines_are_skipped_and_counted() {
        let dir = tmp("bad");
        let s = DatasetStore::in_dir(&dir);
        std::fs::write(s.path(), "not json\n{\"schema\":2}\n\n").unwrap();
        s.append(&[rec("a", "Good", &[], "h", "2025-01-01")])
            .unwrap();
        let l = s.load();
        assert_eq!((l.records.len(), l.skipped_lines), (1, 2));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_file_is_an_empty_archive() {
        let s = DatasetStore::in_dir(Path::new("/nonexistent/webfold-archive"));
        assert!(s.search("x", &[], 5).is_empty() && s.show("x").is_none());
    }
}
