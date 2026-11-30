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

const REGISTRY_JSON: &str = "tools/webfold-view/bench/fixtures/registry.json";

const LANDMARKS: &[&str] = &["title", "h1", "h2", "p", "a", "code", "img"];

#[derive(Debug)]
struct Landmarks {
    counts: BTreeMap<&'static str, u64>,
}

/// Count opening tags by exact tag name in raw HTML, the way a tokenizer sees them:
/// `<p>` / `<p class=..>` / `<p/>` count as `p`, `<pre>` and `<param>` do not (a
/// substring match on `"<p"` over-counts those), and the contents of comments,
/// `<script>` and `<style>` are text, not markup (`<h2>` inside a JS string literal is
/// not a heading). Closing tags and `<!doctype>` are ignored.
fn open_tag_counts(html: &str) -> BTreeMap<String, u64> {
    let lc = html.to_ascii_lowercase();
    let b = lc.as_bytes();
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        if lc[i..].starts_with("<!--") {
            i = lc[i + 4..].find("-->").map_or(b.len(), |e| i + 4 + e + 3);
            continue;
        }
        let name_start = i + 1;
        let mut j = name_start;
        while j < b.len() && (b[j].is_ascii_alphanumeric()) {
            j += 1;
        }
        let name = &lc[name_start..j];
        // A tag name must be followed by whitespace, `>` or `/` (or end of input).
        let boundary = j >= b.len() || matches!(b[j], b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/');
        if name.is_empty() || !boundary || !b[name_start].is_ascii_alphabetic() {
            i += 1;
            continue;
        }
        *counts.entry(name.to_string()).or_insert(0) += 1;
        i = j;
        if name == "script" || name == "style" {
            let close = format!("</{name}");
            i = lc[i..].find(&close).map_or(b.len(), |e| i + e);
        }
    }
    counts
}

fn count_html(html: &str) -> Landmarks {
    let mut counts: BTreeMap<&'static str, u64> = BTreeMap::new();
    for k in LANDMARKS {
        counts.insert(k, 0);
    }

    // title: 1 if a non-empty <title> element exists outside comments/script/style.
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

    let tags = open_tag_counts(html);
    for tag in ["h1", "h2", "p", "code", "a", "img"] {
        *counts.get_mut(tag).unwrap() = tags.get(tag).copied().unwrap_or(0);
    }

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

#[derive(Debug)]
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
    let v: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("parse {REGISTRY_JSON}: {e}"))?;
    let fixtures = v
        .get("fixtures")
        .and_then(|f| f.as_array())
        .ok_or_else(|| format!("{REGISTRY_JSON} has no `fixtures` array"))?;
    Ok(fixtures.clone())
}

struct Comparison {
    matches: u64,
    total: u64,
    quality: f64,
    landmarks: BTreeMap<&'static str, [u64; 2]>, // [html, dom]
}

/// Compare the raw-HTML landmark counts with the parsed-DOM landmark counts. This is
/// the production scorer (`score_one` calls it and the unit tests call it); the
/// negative mutation control mutates THIS function's quality expression, and the
/// unit test `compare_scores_a_mismatch_below_one` (a hand-built mismatch) must then
/// go RED. A corpus-level `--check` cannot detect that mutation once every fixture
/// really is at 1.0.
fn compare(html_land: &Landmarks, dom_land: &Landmarks) -> Comparison {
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
    let quality = if total == 0 {
        1.0
    } else {
        matches as f64 / total as f64
    };
    Comparison {
        matches,
        total,
        quality,
        landmarks,
    }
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

    let Comparison {
        matches,
        total,
        quality,
        landmarks,
    } = compare(&html_land, &dom_land);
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
    let root = Path::new("tools/webfold-view/bench/fixtures");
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
#[cfg(test)]
mod tests {
    use super::*;

    fn n(html: &str, tag: &str) -> u64 {
        open_tag_counts(html).get(tag).copied().unwrap_or(0)
    }

    #[test]
    fn tag_names_match_exactly_not_by_prefix() {
        let html = "<p>a</p><pre>b</pre><param name=x><P class=c>d</P><p/>";
        assert_eq!(
            n(html, "p"),
            3,
            "<p>, <P class>, <p/> count; <pre>/<param> do not"
        );
        assert_eq!(n(html, "pre"), 1);
        assert_eq!(n(html, "param"), 1);
    }

    #[test]
    fn script_style_and_comment_contents_are_not_markup() {
        let html = "<h2>real</h2><script>var s = '<h2>fake</h2><p>x</p>';</script>\
                    <style>/* <h2> */</style><!-- <h2>commented</h2> --><h2>real2</h2>";
        assert_eq!(n(html, "h2"), 2);
        assert_eq!(n(html, "p"), 0);
        assert_eq!(n(html, "script"), 1);
    }

    #[test]
    fn anchors_with_and_without_attributes_count() {
        assert_eq!(n("<a href=x>1</a><a>2</a><abbr>3</abbr>", "a"), 2);
    }

    #[test]
    fn closing_tags_and_non_tags_are_ignored() {
        let html = "</p> 1 < 2 <3 <!doctype html><img src=a><img/>";
        assert_eq!(n(html, "p"), 0);
        assert_eq!(n(html, "img"), 2);
    }

    #[test]
    fn dom_landmarks_agree_with_html_on_a_minimal_document() {
        let html =
            "<html><head><title>T</title></head><body><h1>H</h1><p>a</p><p>b</p></body></html>";
        let doc = webfold::headless::build_dom_tree(html, "about:blank");
        let h = count_html(html);
        let d = count_dom(&doc);
        assert_eq!(h.counts, d.counts);
        assert_eq!(h.counts["p"], 2);
    }

    #[test]
    fn compare_scores_a_mismatch_below_one() {
        let mut html = count_html("<h1>a</h1><p>x</p><p>y</p>");
        let dom = count_html("<h1>a</h1><p>x</p>"); // one <p> lost in the "DOM"
        let c = compare(&html, &dom);
        assert_eq!(c.landmarks["p"], [2, 1]);
        assert!(
            c.quality < 1.0,
            "a lost <p> must score below 1.0, got {}",
            c.quality
        );
        assert_eq!(c.matches, c.total - 1);
        // and identical counts score exactly 1.0
        html = count_html("<h1>a</h1><p>x</p>");
        assert_eq!(compare(&html, &dom).quality, 1.0);
    }
}
