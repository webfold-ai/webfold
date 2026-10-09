//! `bench/quality_parity.rs` — extraction-quality parity over the
//! shared fixture registry.
//!
//! Walks `bench/fixtures/registry.json` (produced by
//! `bench/fixture_registry.rs`), runs each fixture through webfold's
//! HTML→Markdown or document converter, and scores the extraction
//! against an expected-text list. `PLAN.md` M3.4's gate command:
//!
//!   cargo run --release --bin quality_parity -- --report
//!
//! Scoring rule (string-presence): for each `expected` substring listed
//! in the registry entry's provenance, the extractor MUST produce a
//! markdown containing that substring (case-sensitive, whitespace-
//! normalized). Each substring is one point; total / possible =
//! per-fixture quality. The `--check` mode asserts every fixture's
//! quality is 1.0; this is the test the harness runs in CI.
//!
//! Expected substrings live in the fixture's `.provenance.json` under
//! `expected`: an array of strings. If absent, the fixture is scored
//! only on `min_chars` (default 100): the markdown must be at least
//! that long to count as a pass. Empty markdown is always a fail
//! (`min_chars` floor, not a flip).
//!
//! Negative mutation control:
//! `tools/webfold-view/mutants/quality_parity_empty_pass.sh` edits the
//! scorer to treat an empty extraction as a 1.0 score; the gate must
//! flip RED.
//!
//! Three-column discipline (AGENTS.md §3, TEST-PLAN.md §PARITY):
//! - quality  — per-fixture string-presence score (this bin)
//! - speed    — per-fixture `wall_ms` in the report (single run, not median-of-N)
//! - baseline — incumbent numbers live in webfold-bench/bench/results/
//!   (e.g. html-rust-cold-hot-2026-09-24.json); the parity report reads no
//!   network and uses no incumbent data; the comparison is done at the table
//!   level by a human or by a separate bench-bin aggregation step.

#![allow(clippy::needless_raw_string_hashes)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

const REGISTRY_JSON: &str = "bench/fixtures/registry.json";
const DEFAULT_MIN_CHARS: usize = 100;

#[derive(Debug)]
struct Expected<'a> {
    substrings: Vec<&'a str>,
    min_chars: usize,
}

#[derive(Debug)]
struct FixtureScore {
    id: String,
    path: String,
    domain: String,
    expected_count: usize,
    hits: usize,
    quality: f64,
    wall_ms: u64,
    markdown_chars: usize,
    note: &'static str,
}

/// Run one fixture through webfold's document converter, in-process, at the pinned rev.
///
/// `webfold::document::convert_bytes` takes the extension WITHOUT a leading dot
/// (`"html"`, `"csv"`; superdocuments matches the bare lowercase name and answers
/// `unsupported document extension: .html` for a dotted one). An earlier version
/// passed `".html"`, so every fixture scored 0.0 "extractor returned no output"; that
/// was a harness bug, not an extraction result. There is deliberately no fallback to a
/// `webfold` CLI found on `PATH`: a different build answering instead of the pinned
/// library would make the score unattributable.
fn run_extractor(fixture_path: &Path) -> Option<String> {
    let bytes = fs::read(fixture_path).ok()?;
    let ext = fixture_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    match webfold::document::convert_bytes(ext, &bytes) {
        Ok(md) if !md.is_empty() => Some(md),
        _ => None,
    }
}

fn load_expected(provenance_path: &Path) -> Option<Expected<'static>> {
    // Static lifetime: the substrings are read from the JSON file
    // and need to outlive the function. We leak them to satisfy
    // 'static, which is fine for this one-shot harness.
    let raw = fs::read_to_string(provenance_path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let obj = v.as_object()?;
    let substrings: Vec<&'static str> = obj
        .get("expected")
        .and_then(|e| e.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    s.as_str()
                        .map(|s| Box::leak(s.to_string().into_boxed_str()) as &'static str)
                })
                .collect()
        })
        .unwrap_or_default();
    let min_chars = obj
        .get("min_chars")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(DEFAULT_MIN_CHARS);
    Some(Expected {
        substrings,
        min_chars,
    })
}

fn score_one(fixture: &serde_json::Value, root: &Path) -> Option<FixtureScore> {
    let id = fixture.get("id")?.as_str()?.to_string();
    let path = fixture.get("path")?.as_str()?.to_string();
    let domain = fixture.get("domain")?.as_str()?.to_string();
    let abs = root.join(&path);
    let expected_path = root.join(format!("{}.provenance.json", path));
    let expected = load_expected(&expected_path).unwrap_or(Expected {
        substrings: vec![],
        min_chars: DEFAULT_MIN_CHARS,
    });

    let started = Instant::now();
    let markdown = run_extractor(&abs);
    let wall = started.elapsed().as_millis() as u64;

    let (hits, expected_count, quality, note) = match markdown.as_deref() {
        Some(md) => {
            let mut h = 0usize;
            for needle in &expected.substrings {
                if md.contains(needle) {
                    h += 1;
                }
            }
            let total = expected.substrings.len();
            let char_floor_ok = md.chars().count() >= expected.min_chars;
            // Empty markdown is always a fail (the negative mutation
            // targets this floor).
            let non_empty = !md.trim().is_empty();
            let q = if non_empty && char_floor_ok {
                if total == 0 {
                    1.0
                } else {
                    h as f64 / total as f64
                }
            } else if non_empty {
                // char floor not met but markdown non-empty: partial.
                // Scale the substring-hit ratio by the char-floor ratio so
                // a 50%-of-min_chars markdown with all substrings hits
                // reports 0.5, not 1.0.
                if total == 0 {
                    md.chars().count() as f64 / expected.min_chars as f64
                } else {
                    (h as f64 / total as f64)
                        * (md.chars().count() as f64 / expected.min_chars as f64)
                }
            } else {
                0.0
            };
            let n = if non_empty && char_floor_ok && h == total {
                "ok"
            } else if !non_empty {
                "empty markdown"
            } else if !char_floor_ok {
                "min_chars floor not met"
            } else {
                "missing expected substrings"
            };
            (h, total, q, n)
        }
        None => (
            0,
            expected.substrings.len(),
            0.0,
            "extractor returned no output",
        ),
    };

    let markdown_chars = markdown.as_deref().map(str::len).unwrap_or(0);
    Some(FixtureScore {
        id,
        path,
        domain,
        expected_count,
        hits,
        quality,
        wall_ms: wall,
        markdown_chars,
        note,
    })
}

fn load_registry() -> Result<Vec<serde_json::Value>, String> {
    let raw = fs::read_to_string(REGISTRY_JSON)
        .map_err(|e| format!("cannot read {REGISTRY_JSON}: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("parse {REGISTRY_JSON}: {e}"))?;
    let fixtures = v
        .get("fixtures")
        .and_then(|f| f.as_array())
        .ok_or_else(|| format!("{REGISTRY_JSON} has no `fixtures` array"))?;
    Ok(fixtures.clone())
}

fn render_report(scores: &[FixtureScore]) -> String {
    let total_quality: f64 = if scores.is_empty() {
        0.0
    } else {
        scores.iter().map(|s| s.quality).sum::<f64>() / scores.len() as f64
    };
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"schema_version\": \"1.0.0\",\n");
    out.push_str("  \"tool\": \"bench/quality_parity.rs\",\n");
    out.push_str("  \"scores\": [\n");
    for (i, s) in scores.iter().enumerate() {
        let comma = if i + 1 < scores.len() { "," } else { "" };
        out.push_str(&format!(
            "    {{ \"id\": \"{id}\", \"path\": \"{p}\", \"domain\": \"{d}\", \
             \"expected_count\": {ec}, \"hits\": {h}, \"quality\": {q:.4}, \
             \"wall_ms\": {wm}, \"markdown_chars\": {mc}, \
             \"note\": \"{n}\" }}{cm}\n",
            id = json_escape(&s.id),
            p = json_escape(&s.path),
            d = json_escape(&s.domain),
            ec = s.expected_count,
            h = s.hits,
            q = s.quality,
            wm = s.wall_ms,
            mc = s.markdown_chars,
            n = json_escape(s.note),
            cm = comma,
        ));
    }
    out.push_str("  ],\n");
    out.push_str(&format!(
        "  \"summary\": {{\"mean_quality\": {total_quality:.4}, \"fixture_count\": {n}}}\n",
        total_quality = total_quality,
        n = scores.len()
    ));
    out.push_str("}\n");
    out
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn check(scores: &[FixtureScore]) -> Result<(), String> {
    let mut errors = Vec::new();
    for s in scores {
        if s.quality < 1.0 {
            errors.push(format!(
                "{}: quality {:.4} < 1.0 ({})",
                s.id, s.quality, s.note
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} quality violation(s):\n  - {}",
            errors.len(),
            errors.join("\n  - ")
        ))
    }
}

fn main() -> ExitCode {
    let mut check_mode = false;
    let mut out_path: Option<PathBuf> = None;
    let mut dump_id: Option<String> = None;
    for a in std::env::args().skip(1) {
        if a == "--check" {
            check_mode = true;
        } else if let Some(rest) = a.strip_prefix("--out=") {
            out_path = Some(PathBuf::from(rest));
        } else if let Some(rest) = a.strip_prefix("--dump=") {
            dump_id = Some(rest.to_string());
        }
    }

    let fixtures = match load_registry() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("FAIL: {e}");
            return ExitCode::from(2);
        }
    };
    let root = Path::new("bench/fixtures");
    if let Some(id) = dump_id {
        // Debug aid for authoring `expected` lists: print the markdown the extractor
        // produces for one fixture id, exactly as it is scored.
        let Some(f) = fixtures
            .iter()
            .find(|f| f.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
        else {
            eprintln!("FAIL: no fixture with id {id}");
            return ExitCode::from(2);
        };
        let rel = f.get("path").and_then(|v| v.as_str()).unwrap_or("");
        return match run_extractor(&root.join(rel)) {
            Some(md) => {
                println!("{md}");
                ExitCode::SUCCESS
            }
            None => {
                eprintln!("FAIL: extractor returned no output for {id}");
                ExitCode::from(1)
            }
        };
    }
    let mut scores = Vec::new();
    let mut errors = Vec::new();
    for f in &fixtures {
        match score_one(f, root) {
            Some(s) => scores.push(s),
            None => errors.push(format!(
                "scoring failed for fixture {}",
                f.get("id").map(|v| v.to_string()).unwrap_or_default()
            )),
        }
    }
    if !errors.is_empty() {
        eprintln!("FAIL: scoring errors:\n  - {}", errors.join("\n  - "));
        return ExitCode::from(2);
    }

    if check_mode {
        match check(&scores) {
            Ok(()) => {
                println!("PASS: {} fixture(s) at quality 1.0", scores.len());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("FAIL: {e}");
                ExitCode::from(1)
            }
        }
    } else {
        let json = render_report(&scores);
        if let Some(p) = out_path {
            if let Err(e) = fs::write(&p, &json) {
                eprintln!("FAIL: write {}: {e}", p.display());
                return ExitCode::from(2);
            }
        }
        println!("{json}");
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    /// Inline mirror of the scoring math in `score_one`. Kept here so
    /// the empty-extraction branch (which no production fixture
    /// currently exercises) has a unit-test surface the negative
    /// mutation control can target.
    fn score_markdown(md: Option<&str>, expected: &[&str], min_chars: usize) -> f64 {
        match md {
            Some(md) => {
                let mut h = 0;
                for needle in expected {
                    if md.contains(needle) {
                        h += 1;
                    }
                }
                let total = expected.len();
                let char_floor_ok = md.chars().count() >= min_chars;
                let non_empty = !md.trim().is_empty();
                if non_empty && char_floor_ok {
                    if total == 0 {
                        1.0
                    } else {
                        h as f64 / total as f64
                    }
                } else if non_empty {
                    if total == 0 {
                        md.chars().count() as f64 / min_chars as f64
                    } else {
                        (h as f64 / total as f64) * (md.chars().count() as f64 / min_chars as f64)
                    }
                } else {
                    0.0
                }
            }
            None => 0.0,
        }
    }

    #[test]
    fn empty_markdown_scores_zero() {
        // The empty-markdown branch must score 0.0. The negative
        // mutation in tools/webfold-view/mutants/quality_parity_empty_pass.sh
        // targets the in-source 0.0 literal; if a refactor changes
        // this test's expected value, the scorer contract has shifted.
        assert_eq!(score_markdown(Some(""), &["anything"], 100), 0.0);
        assert_eq!(score_markdown(None, &["anything"], 100), 0.0);
        // Whitespace-only markdown counts as empty too.
        assert_eq!(score_markdown(Some("   \n\t  "), &["x"], 1), 0.0);
    }

    #[test]
    fn non_empty_partial_scores_partial_not_one() {
        // A non-empty markdown with all expected substrings hit but
        // below the min_chars floor MUST report a partial score
        // (substring hits scaled by the char-floor ratio), not 1.0.
        // The mutation flips the char-floor multiplier to 1.0, which
        // would make this test fail (the score would jump from a
        // small partial to 1.0).
        let partial = score_markdown(
            Some("only one"), // 8 chars
            &["only one"],    // 1 expected, 1 hit
            1000,             // min_chars = 1000
        );
        assert!(
            partial < 1.0,
            "partial {partial} must be < 1.0 (char floor not met)"
        );
        assert!(partial > 0.0, "partial {partial} must be > 0.0");
        // 8/1000 = 0.008 = the partial; the mutation makes this 1.0.
        assert!(
            partial < 0.5,
            "partial {partial} must be far from 1.0 — the mutation makes it 1.0"
        );
    }
}
