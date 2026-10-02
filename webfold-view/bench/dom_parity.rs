//! `bench/dom_parity.rs` — structural landmark parity between fixture
//! HTML and its parsed `webfold::dom::Document`.
//!
//! Where `quality_parity` checks string-presence (does an expected
//! substring appear in the markdown?), `dom_parity` checks
//! structural fidelity (does the parsed DOM's structural landmark
//! counts match the raw HTML's?). A renderer that loses H2 sections
//! while keeping prose wording intact would pass `quality_parity`
//! and fail `dom_parity`.
//!
//! Two landmark counters per fixture:
//! - HTML side: regex over the raw HTML for `<title>`, `<h1>`, `<h2>`,
//!   `<p>`, `<a `, `<code>`, `<img>`.
//! - DOM side: walks `webfold::headless::build_dom_tree(html, base).document`
//!   for the same landmarks.
//!
//! Per-fixture score = matches / total landmarks. Each landmark is 1
//! if the two counts are equal, else 0. `--check` asserts every
//! fixture is at score 1.0.
//!
//! Negative mutation control:
//! `tools/webfold-view/mutants/dom_parity_empty_pass.sh` edits the
//! scorer to return 1.0 unconditionally, and expects `--check` to
//! flip RED.

#![allow(clippy::needless_raw_string_hashes)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const REGISTRY_JSON: &str = "bench/fixtures/registry.json";

const LANDMARKS: &[&str] = &["title", "h1", "h2", "p", "a", "code", "img"];

#[derive(Debug)]
struct Landmarks {
    counts: BTreeMap<&'static str, u64>,
}

fn count_html(html: &str) -> Landmarks {
    let mut counts: BTreeMap<&'static str, u64> = BTreeMap::new();
    for k in LANDMARKS {
        counts.insert(k, 0);
    }

    // title
    let lower = html.to_lowercase();
    if let Some(idx) = lower.find("<title>") {
        let after = idx + "<title>".len();
        if let Some(rel_end) = lower[after..].find("</title>") {
            let title = html[after..after + rel_end].trim();
            if !title.is_empty() {
                *counts.get_mut("title").unwrap() = 1;
            }
        }
    }

    // tags: count opening of <TAG ... > case-insensitively
    let html_lc = html.to_lowercase();
    for tag in ["h1", "h2", "p", "code"] {
        let needle = format!("<{tag}");
        let n = html_lc.matches(&needle).count() as u64;
        *counts.get_mut(tag).unwrap() = n;
    }
    let n_a = html_lc.matches("<a ").count() as u64;
    let n_img = html_lc.matches("<img").count() as u64;
    *counts.get_mut("a").unwrap() = n_a;
    *counts.get_mut("img").unwrap() = n_img;

    Landmarks { counts }
}

fn count_dom(doc: &webfold::dom::Document) -> Landmarks {
    let mut counts: BTreeMap<&'static str, u64> = BTreeMap::new();
    for k in LANDMARKS {
        counts.insert(k, 0);
    }

    // title — set on Document directly
    if !doc.title.is_empty() {
        *counts.get_mut("title").unwrap() = 1;
    }

    // elements: Vec<Element>; each Element exposes `tag_name: String`.
    // Count per-tag.
    for el in &doc.elements {
        let tag = el.tag_name.as_str();
        match tag {
            "h1" => *counts.get_mut("h1").unwrap() += 1,
            "h2" => *counts.get_mut("h2").unwrap() += 1,
            "p" => *counts.get_mut("p").unwrap() += 1,
            "a" => *counts.get_mut("a").unwrap() += 1,
            "code" => *counts.get_mut("code").unwrap() += 1,
            "img" => *counts.get_mut("img").unwrap() += 1,
            _ => {}
        }
    }

    Landmarks { counts }
}

#[derive(Debug, serde::Serialize)]
struct FixtureReport {
    id: String,
    path: String,
    domain: String,
    matches: u64,
    total: u64,
    quality: f64,
    landmarks: BTreeMap<&'static str, [u64; 2]>, // [html, dom]
}

fn load_registry() -> Result<Vec<serde_json::Value>, String> {
    let raw = fs::read_to_string(REGISTRY_JSON)
        .map_err(|e| format!("cannot read {REGISTRY_JSON}: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("parse {REGISTRY_JSON}: {e}"))?;
    let fixtures = v
        .get("fixtures")
        .and_then(|f| f.as_array())
        .ok_or_else(|| format!("{REGISTRY_JSON} has no `fixtures` array"))?;
    Ok(fixtures.clone())
}

fn score_one(fixture: &serde_json::Value, root: &Path) -> Option<FixtureReport> {
    let id = fixture.get("id")?.as_str()?.to_string();
    let path = fixture.get("path")?.as_str()?.to_string();
    let domain = fixture.get("domain")?.as_str()?.to_string();
    let abs = root.join(&path);
    let raw = fs::read(&abs).ok()?;
    let raw_str = String::from_utf8_lossy(&raw).into_owned();
    let html_land = count_html(&raw_str);
    let doc = webfold::headless::build_dom_tree(&raw_str, "about:blank");
    let dom_land = count_dom(&doc);

    let mut matches = 0u64;
    let mut total = 0u64;
    let mut landmarks: BTreeMap<&'static str, [u64; 2]> = BTreeMap::new();
    for k in LANDMARKS {
        let h = html_land.counts.get(k).copied().unwrap_or(0);
        let m = dom_land.counts.get(k).copied().unwrap_or(0);
        landmarks.insert(k, [h, m]);
        total += 1;
        if h == m {
            matches += 1;
        }
    }
    let quality = if total == 0 { 1.0 } else { matches as f64 / total as f64 };
    Some(FixtureReport {
        id,
        path,
        domain,
        matches,
        total,
        quality,
        landmarks,
    })
}

fn render_report(reports: &[FixtureReport]) -> String {
    let total_quality: f64 = if reports.is_empty() {
        1.0
    } else {
        reports.iter().map(|r| r.quality).sum::<f64>() / reports.len() as f64
    };
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"schema_version\": \"1.0.0\",\n");
    out.push_str("  \"tool\": \"bench/dom_parity.rs\",\n");
    out.push_str("  \"scores\": [\n");
    for (i, r) in reports.iter().enumerate() {
        let comma = if i + 1 < reports.len() { "," } else { "" };
        out.push_str(&format!(
            "    {{ \"id\": \"{id}\", \"path\": \"{p}\", \"domain\": \"{d}\", \
             \"matches\": {m}, \"total\": {t}, \"quality\": {q:.4}, \
             \"landmarks\": {{\n",
            id = json_escape(&r.id),
            p = json_escape(&r.path),
            d = json_escape(&r.domain),
            m = r.matches,
            t = r.total,
            q = r.quality,
        ));
        let entries: Vec<String> = r
            .landmarks
            .iter()
            .map(|(k, v)| format!("      \"{}\": [{}, {}]", json_escape(k), v[0], v[1]))
            .collect();
        out.push_str(&entries.join(",\n"));
        out.push_str("\n    }");
        out.push_str(&format!(" }}{comma}\n"));
    }
    out.push_str("  ],\n");
    out.push_str(&format!(
        "  \"summary\": {{ \"mean_quality\": {q:.4}, \"fixture_count\": {n} }}\n",
        q = total_quality,
        n = reports.len()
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

fn check(reports: &[FixtureReport]) -> Result<(), String> {
    let mut errors = Vec::new();
    for r in reports {
        if r.quality < 1.0 {
            let mismatches: Vec<String> = r
                .landmarks
                .iter()
                .filter(|(_, v)| v[0] != v[1])
                .map(|(k, v)| format!("{k} html={} dom={}", v[0], v[1]))
                .collect();
            errors.push(format!(
                "{}: quality {:.4} < 1.0 (mismatches: {})",
                r.id,
                r.quality,
                mismatches.join(", ")
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} structural-parity violation(s):\n  - {}",
            errors.len(),
            errors.join("\n  - ")
        ))
    }
}

fn main() -> ExitCode {
    let mut check_mode = false;
    let mut out_path: Option<PathBuf> = None;
    for a in std::env::args().skip(1) {
        if a == "--check" {
            check_mode = true;
        } else if let Some(rest) = a.strip_prefix("--out=") {
            out_path = Some(PathBuf::from(rest));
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
    let mut reports = Vec::new();
    let mut errors = Vec::new();
    for f in &fixtures {
        match score_one(f, root) {
            Some(r) => reports.push(r),
            None => errors.push(format!(
                "scoring failed for {}",
                f.get("id").map(|v| v.to_string()).unwrap_or_default()
            )),
        }
    }
    if !errors.is_empty() {
        eprintln!("FAIL: scoring errors:\n  - {}", errors.join("\n  - "));
        return ExitCode::from(2);
    }

    if check_mode {
        match check(&reports) {
            Ok(()) => {
                println!(
                    "PASS: {} fixture(s) at structural quality 1.0",
                    reports.len()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("FAIL: {e}");
                ExitCode::from(1)
            }
        }
    } else {
        let json = render_report(&reports);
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