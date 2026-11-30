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

const REGISTRY_JSON: &str = "tools/webfold-view/bench/fixtures/registry.json";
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

/// The result of scoring one extraction.
#[derive(Debug, PartialEq)]
struct Scored {
    hits: usize,
    total: usize,
    quality: f64,
    note: &'static str,
}

/// Score one extraction against its expected substrings and character floor. This is
/// the production scorer (`score_one` calls it and the unit tests call it); the
/// negative mutation control mutates THIS function.
///
/// - no extraction, or an empty/whitespace-only one: 0.0.
/// - non-empty and at least `min_chars` long: the fraction of expected substrings
///   present (1.0 when none are expected).
/// - non-empty but shorter than `min_chars`: the same ratio scaled by
///   `chars / min_chars`, so a markdown half the floor with every substring present
///   reports 0.5, never 1.0.
fn score_markdown(md: Option<&str>, expected: &[&str], min_chars: usize) -> Scored {
    let total = expected.len();
    let Some(md) = md else {
        return Scored {
            hits: 0,
            total,
            quality: 0.0,
            note: "extractor returned no output",
        };
    };
    let hits = expected
        .iter()
        .filter(|needle| md.contains(**needle))
        .count();
    let chars = md.chars().count();
    let char_floor_ok = chars >= min_chars;
    let non_empty = !md.trim().is_empty();
    let quality = if non_empty && char_floor_ok {
        if total == 0 {
            1.0
        } else {
            hits as f64 / total as f64
        }
    } else if non_empty {
        if total == 0 {
            chars as f64 / min_chars as f64
        } else {
            (hits as f64 / total as f64) * (chars as f64 / min_chars as f64)
        }
    } else {
        0.0
    };
    let note = if non_empty && char_floor_ok && hits == total {
        "ok"
    } else if !non_empty {
        "empty markdown"
    } else if !char_floor_ok {
        "min_chars floor not met"
    } else {
        "missing expected substrings"
    };
    Scored {
        hits,
        total,
        quality,
        note,
    }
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

    let Scored {
        hits,
        total: expected_count,
        quality,
        note,
    } = score_markdown(
        markdown.as_deref(),
        &expected.substrings,
        expected.min_chars,
    );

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
    let root = Path::new("tools/webfold-view/bench/fixtures");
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
    use super::*;

    fn quality(md: Option<&str>, expected: &[&str], min_chars: usize) -> f64 {
        score_markdown(md, expected, min_chars).quality
    }

    #[test]
    fn empty_markdown_scores_zero() {
        // The empty-markdown branch must score 0.0, whatever the floor.
        assert_eq!(quality(Some(""), &["anything"], 100), 0.0);
        assert_eq!(quality(None, &["anything"], 100), 0.0);
        // Whitespace-only markdown counts as empty too.
        assert_eq!(quality(Some("   \n\t  "), &["x"], 1), 0.0);
        assert_eq!(score_markdown(Some(""), &[], 100).note, "empty markdown");
    }

    #[test]
    fn non_empty_partial_scores_partial_not_one() {
        // All expected substrings present but far below the floor: a small partial
        // (8/1000), not 1.0. The mutation control flips the char-floor multiplier to
        // 1.0 in `score_markdown`, which makes this test fail.
        let partial = quality(Some("only one"), &["only one"], 1000);
        assert!(partial > 0.0, "partial {partial} must be > 0.0");
        assert!(
            partial < 0.5,
            "partial {partial} must be far from 1.0 (char floor not met)"
        );
        // No substrings expected, below the floor: also partial.
        assert!(quality(Some("only one"), &[], 1000) < 0.5);
    }

    #[test]
    fn missing_substrings_score_the_hit_ratio_and_are_noted() {
        let md = "alpha beta";
        let s = score_markdown(Some(md), &["alpha", "gamma"], 1);
        assert_eq!((s.hits, s.total), (1, 2));
        assert_eq!(s.quality, 0.5);
        assert_eq!(s.note, "missing expected substrings");
        let full = score_markdown(Some(md), &["alpha", "beta"], 1);
        assert_eq!(full.quality, 1.0);
        assert_eq!(full.note, "ok");
    }

    #[test]
    fn extension_is_passed_without_a_dot() {
        // Regression: ".html" made webfold answer "unsupported document extension".
        let md = webfold::document::convert_bytes("html", b"<h1>T</h1><p>body</p>")
            .expect("bare extension must convert");
        assert!(md.contains("body"));
        assert!(webfold::document::convert_bytes(".html", b"<p>x</p>").is_err());
    }
}
