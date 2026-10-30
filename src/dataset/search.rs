//! `dataset_search`: webfold's own archive plus, when it is installed, the corpusforge CLI.
//!
//! Provider code (Hugging Face, Kaggle, NVIDIA, pirateface.co) lives in corpusforge and is not
//! duplicated here. webfold runs `corpusforge search QUERY --source S --json`, validates each
//! returned record against schema v1 and passes it through unchanged. When corpusforge is not on
//! `PATH` the answer is the archive's alone and says so.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::record::{validate_v1, SOURCES};
use super::store::DatasetStore;

pub const DEFAULT_LIMIT: usize = 10;
pub const MAX_LIMIT: usize = 100;
/// Environment variable naming a different corpusforge executable.
pub const CORPUSFORGE_ENV: &str = "WEBFOLD_CORPUSFORGE_BIN";
const EXTERNAL_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_EXTERNAL_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub enum External {
    /// The executable could not be started (not on `PATH`).
    Unavailable(String),
    Ran {
        records: Vec<Value>,
        rejected: usize,
    },
    Failed(String),
}

/// Runs one corpusforge provider search. A trait object so tests substitute a fixture.
pub type Runner<'a> = &'a dyn Fn(&str, Option<&str>, usize) -> External;

/// The real runner: `<program> search QUERY [--source S] --json`, killed after a minute.
pub fn corpusforge_cli(
    program: &str,
    query: &str,
    source: Option<&str>,
    _limit: usize,
) -> External {
    let mut cmd = Command::new(program);
    cmd.arg("search").arg(query);
    if let Some(s) = source {
        cmd.args(["--source", s]);
    }
    cmd.arg("--json")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return External::Unavailable(format!("{program}: {e}")),
    };
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(o) = out.as_mut() {
            let _ = o.take(MAX_EXTERNAL_BYTES as u64).read_to_end(&mut buf);
        }
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(e) = err.as_mut() {
            let _ = e.take(4096).read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + EXTERNAL_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return External::Failed(format!(
                    "{program} timed out after {}s",
                    EXTERNAL_TIMEOUT.as_secs()
                ));
            }
            Err(e) => return External::Failed(format!("{program}: {e}")),
        }
    };
    let stdout = reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    if !status.success() {
        let msg = String::from_utf8_lossy(&stderr);
        return External::Failed(format!("{program} exited with {status}: {}", msg.trim()));
    }
    parse_records(&String::from_utf8_lossy(&stdout))
}

/// Accepts a JSON array of records, an object with a `records`/`results` array, or JSON lines.
/// Records that are not valid schema v1 are counted in `rejected`, never passed on.
pub fn parse_records(text: &str) -> External {
    let candidates: Vec<Value> = match serde_json::from_str::<Value>(text) {
        Ok(Value::Array(a)) => a,
        Ok(Value::Object(m)) => match (m.get("records"), m.get("results")) {
            (Some(Value::Array(a)), _) | (_, Some(Value::Array(a))) => a.clone(),
            _ if m.contains_key("schema") => vec![Value::Object(m)],
            _ => return External::Failed("corpusforge --json output had no records array".into()),
        },
        Ok(_) => {
            return External::Failed("corpusforge --json output was not an object or array".into())
        }
        Err(_) => {
            let lines: Vec<Value> = text
                .lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect();
            if lines.is_empty() && !text.trim().is_empty() {
                return External::Failed("corpusforge --json output was not JSON".into());
            }
            lines
        }
    };
    let total = candidates.len();
    let records: Vec<Value> = candidates
        .into_iter()
        .filter(|v| validate_v1(v).is_ok())
        .collect();
    External::Ran {
        rejected: total - records.len(),
        records,
    }
}

#[derive(Debug, Default)]
pub struct SearchOutcome {
    pub records: Vec<Value>,
    pub archive_hits: usize,
    pub corpusforge: &'static str,
    pub notes: Vec<String>,
}

impl SearchOutcome {
    pub fn to_json(&self, query: &str) -> Value {
        json!({
            "kind": "dataset_search",
            "query": query,
            "count": self.records.len(),
            "archive_hits": self.archive_hits,
            "corpusforge": self.corpusforge,
            "notes": self.notes,
            "records": self.records,
        })
    }
}

/// Search the archive and corpusforge, interleaving the groups so one source cannot crowd out the
/// rest, and truncate to `limit`.
///
/// `sources` empty means everything: the archive plus corpusforge's providers. `schema-org` names
/// the archive; every other source is a corpusforge provider.
pub fn federated(
    store: &DatasetStore,
    query: &str,
    sources: &[String],
    limit: usize,
    run: Runner<'_>,
) -> Result<SearchOutcome, String> {
    if query.trim().is_empty() {
        return Err("query must not be empty".into());
    }
    if let Some(bad) = sources.iter().find(|s| !SOURCES.contains(&s.as_str())) {
        return Err(format!(
            "unknown source {bad:?}; expected one of {}",
            SOURCES.join(", ")
        ));
    }
    let limit = limit.clamp(1, MAX_LIMIT);
    let want_archive = sources.is_empty() || sources.iter().any(|s| s == "schema-org");
    let providers: Vec<&str> = sources
        .iter()
        .map(String::as_str)
        .filter(|s| *s != "schema-org")
        .collect();
    let want_external = sources.is_empty() || !providers.is_empty();

    let mut out = SearchOutcome {
        corpusforge: "not requested",
        ..Default::default()
    };
    let mut groups: Vec<Vec<Value>> = Vec::new();
    if want_archive {
        let hits = store.search(query, &[], limit);
        out.archive_hits = hits.len();
        groups.push(hits);
    }
    if want_external {
        if query.trim_start().starts_with('-') {
            out.corpusforge = "skipped";
            out.notes.push(
                "corpusforge skipped: a query beginning with '-' would be read as a flag".into(),
            );
        } else {
            let calls: Vec<Option<&str>> = if providers.is_empty() {
                vec![None]
            } else {
                providers.iter().map(|p| Some(*p)).collect()
            };
            out.corpusforge = "ok";
            for source in calls {
                match run(query, source, limit) {
                    External::Unavailable(why) => {
                        out.corpusforge = "unavailable";
                        out.notes.push(format!(
                            "corpusforge is not on PATH ({why}); only webfold's own archive was searched, so Hugging Face, Kaggle, NVIDIA and pirateface results are absent"
                        ));
                        break;
                    }
                    External::Failed(why) => {
                        out.corpusforge = "failed";
                        out.notes.push(format!(
                            "corpusforge {}: {why}",
                            source.map_or("search".to_string(), |s| format!("--source {s}"))
                        ));
                    }
                    External::Ran { records, rejected } => {
                        if rejected > 0 {
                            out.notes.push(format!("dropped {rejected} corpusforge record(s) that are not valid schema v1"));
                        }
                        groups.push(records);
                    }
                }
            }
        }
    }
    // Round-robin across groups, skipping repeats of an id already taken.
    let mut seen = std::collections::HashSet::new();
    let mut idx = 0;
    while out.records.len() < limit && groups.iter().any(|g| idx < g.len()) {
        for g in &groups {
            if let Some(v) = g.get(idx) {
                let key = (
                    v["source"].as_str().unwrap_or("").to_string(),
                    v["id"].as_str().unwrap_or("").to_string(),
                );
                if out.records.len() < limit && seen.insert(key) {
                    out.records.push(v.clone());
                }
            }
        }
        idx += 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
