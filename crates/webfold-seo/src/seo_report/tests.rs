//! Offline tests for the reporting layer: the page table, the catalogue and its staleness checks,
//! the policy, the extractor, the link score parity, and the history store.

use std::collections::BTreeSet;

use super::catalogue;
use super::extract::{self, Selector};
use super::graph;
use super::pages;
use super::policy::{self, Policy};
use super::ReportOptions;
use crate::mcp::JsonValue;
use crate::seo_audit::{self, CrawledPage, LinkTarget, SiteInputs};
use crate::seo_score::CATEGORY_IDS;

fn page(url: &str, status: u16, html: &str) -> CrawledPage {
    CrawledPage {
        url: url.into(),
        status,
        analysis: crate::seo::analyze(url, url, "", html),
        html: html.into(),
        headers: Vec::new(),
        fetch_ms: 12,
        final_url: None,
        protocol: Some("h2".into()),
        ttfb_ms: Some(40),
        ..Default::default()
    }
}

fn inputs(pages: Vec<CrawledPage>) -> SiteInputs {
    SiteInputs {
        start_url: pages[0].url.clone(),
        pages,
        robots_txt: Some("User-agent: *\nAllow: /\nSitemap: https://ex.test/sitemap.xml\n".into()),
        sitemap: Some(vec!["https://ex.test/".into(), "https://ex.test/b".into()]),
        llms_txt: true,
        link_targets: Vec::new(),
        extra_findings: Vec::new(),
        probes: Default::default(),
    }
}

const HOME: &str = r#"<!DOCTYPE html><html lang="en"><head>
<title>Home</title><meta name="description" content="The home page of the example site">
<link rel="canonical" href="https://ex.test/"><meta name="viewport" content="width=device-width">
<meta property="og:title" content="Home"><script type="application/ld+json">{"@type":"WebSite"}</script>
<link rel="stylesheet" href="/site.css"></head><body>
<h1>Welcome</h1><h2>About</h2><p>Plain words make a page easy to read. Short sentences help.</p>
<img src="/a.png" alt="A"><img src="/b.png">
<script src="/app.js"></script><a href="/b">Second page</a><a href="https://other.test/">Out</a>
</body></html>"#;

const SECOND: &str = r#"<html><head><title>Second</title><meta name="robots" content="noindex">
</head><body><h1>Second</h1><p>Only here.</p><a href="/">Home</a></body></html>"#;

fn field(row: &pages::PageRow, name: &str) -> JsonValue {
    row.get(name)
        .cloned()
        .unwrap_or_else(|| panic!("missing column {name}"))
}

fn named_string<'a>(v: &'a JsonValue, name: &str) -> &'a str {
    match v {
        JsonValue::String(s) => s,
        other => panic!("column {name} should be a string, got {other:?}"),
    }
}

fn string(v: &JsonValue) -> &str {
    named_string(v, "value")
}

fn number(v: &JsonValue) -> f64 {
    match v {
        JsonValue::Number(n) => *n,
        other => panic!("expected a number, got {other:?}"),
    }
}

fn boolean(v: &JsonValue) -> bool {
    match v {
        JsonValue::Bool(b) => *b,
        other => panic!("expected a bool, got {other:?}"),
    }
}

#[test]
fn page_table_reports_the_per_page_fields() {
    let inp = inputs(vec![
        page("https://ex.test/", 200, HOME),
        page("https://ex.test/b", 200, SECOND),
    ]);
    let report = seo_audit::audit(&inp);
    let rows = pages::table(&inp, &report.findings);
    assert_eq!(rows.len(), 2);
    let home = &rows[0];

    // Names are unique and there are many of them.
    let names = pages::column_names(&rows);
    let unique: BTreeSet<&String> = names.iter().collect();
    assert_eq!(unique.len(), names.len());
    assert!(names.len() >= 25, "only {} columns", names.len());

    assert_eq!(named_string(&field(home, "url"), "url"), "https://ex.test/");
    assert_eq!(number(&field(home, "status")), 200.0);
    assert!(boolean(&field(home, "indexable")));
    assert!(matches!(field(home, "content_type"), JsonValue::Null));
    assert_eq!(named_string(&field(home, "protocol"), "protocol"), "h2");
    assert_eq!(number(&field(home, "ttfb_ms")), 40.0);
    assert_eq!(number(&field(home, "response_ms")), 12.0);
    assert_eq!(number(&field(home, "html_bytes")), HOME.len() as f64);
    assert_eq!(named_string(&field(home, "title"), "title"), "Home");
    assert_eq!(number(&field(home, "title_len")), 4.0);
    assert_eq!(named_string(&field(home, "h1"), "h1"), "Welcome");
    assert_eq!(number(&field(home, "h1_count")), 1.0);
    assert_eq!(number(&field(home, "h2_count")), 1.0);
    assert_eq!(
        named_string(&field(home, "canonical"), "canonical"),
        "https://ex.test/"
    );
    assert!(boolean(&field(home, "canonical_self")));
    assert_eq!(named_string(&field(home, "lang"), "lang"), "en");
    assert_eq!(number(&field(home, "images")), 2.0);
    assert_eq!(number(&field(home, "images_without_alt")), 1.0);
    assert_eq!(number(&field(home, "scripts")), 1.0);
    assert_eq!(number(&field(home, "stylesheets")), 1.0);
    assert_eq!(number(&field(home, "internal_links_out")), 1.0);
    assert_eq!(number(&field(home, "external_links_out")), 1.0);
    assert_eq!(
        named_string(&field(home, "json_ld_types"), "json_ld_types"),
        "WebSite"
    );
    assert!(boolean(&field(home, "open_graph")));
    assert!(!boolean(&field(home, "twitter_card")));
    assert!(boolean(&field(home, "in_sitemap")));
    assert_eq!(number(&field(home, "click_depth")), 0.0);
    assert!(number(&field(home, "text_html_ratio")) > 0.0);
    assert!(named_string(&field(home, "top_keywords"), "top_keywords").contains("easy"));
    assert_eq!(
        named_string(&field(home, "viewport_meta"), "viewport_meta"),
        "width=device-width"
    );
    assert_eq!(number(&field(home, "url_depth")), 0.0);
    assert!(boolean(&field(home, "https")));
    assert!(number(&field(home, "score")) <= 100.0);
    assert!(matches!(
        field(home, "category_scores"),
        JsonValue::Object(_)
    ));

    let second = &rows[1];
    assert!(!boolean(&field(second, "indexable")));
    assert_eq!(
        named_string(&field(second, "indexable_reason"), "indexable_reason"),
        "noindex (meta robots)"
    );
    assert_eq!(number(&field(second, "click_depth")), 1.0);
    assert_eq!(number(&field(second, "inbound_internal_links")), 1.0);
    assert!(boolean(&field(second, "in_sitemap")));
    assert_eq!(number(&field(second, "url_depth")), 1.0);
}

#[test]
fn page_table_marks_redirects_and_non_2xx_pages() {
    let mut start = page("https://ex.test/", 200, HOME);
    start.final_url = Some("https://ex.test/index".into());
    let gone = page("https://ex.test/gone", 404, "");
    let inp = inputs(vec![start, gone]);
    let report = seo_audit::audit(&inp);
    let rows = pages::table(&inp, &report.findings);
    assert_eq!(
        named_string(&field(&rows[0], "final_url"), "final_url"),
        "https://ex.test/index"
    );
    assert_eq!(number(&field(&rows[1], "status")), 404.0);
    assert!(!boolean(&field(&rows[1], "indexable")));
    assert_eq!(
        named_string(&field(&rows[1], "indexable_reason"), "indexable_reason"),
        "HTTP 404"
    );
    assert_eq!(number(&field(&rows[1], "score")), 0.0);
}

#[test]
fn json_form_has_column_order_and_rows() {
    let inp = inputs(vec![page("https://ex.test/", 200, HOME)]);
    let report = seo_audit::audit(&inp);
    let rows = pages::table(&inp, &report.findings);
    let (columns, body) = pages::to_json(&rows);
    let JsonValue::Array(cols) = columns else {
        panic!("columns must be an array")
    };
    assert_eq!(cols.first().map(string), Some("url"));
    let JsonValue::Array(items) = body else {
        panic!("rows must be an array")
    };
    assert_eq!(items.len(), 1);
}

#[test]
fn catalogue_covers_every_coverage_code_and_core_code() {
    let known: BTreeSet<&str> = catalogue::table_codes().collect();
    let mut missing: BTreeSet<String> = BTreeSet::new();
    for (incumbent, code) in crate::seo_rules::coverage() {
        if !known.contains(code) {
            missing.insert(format!("{code} (covers {incumbent})"));
        }
    }
    for code in crate::seo_rules::CORE_CODES {
        if !known.contains(code) {
            missing.insert(format!("{code} (core)"));
        }
    }
    assert!(missing.is_empty(), "missing from catalogue.rs: {missing:?}");
}

/// A crawl with many kinds of problem, so that most families emit something.
fn bad_site() -> SiteInputs {
    let bad = r#"<html><head><title>This title is far too long to be a good search title at all, it keeps going</title>
        <meta name="description" content="x"></head><body><h1>One</h1><h1>Two</h1>
        <img src="/x.jpg"><a href="/gone">gone</a><a href="http://insecure.test/">x</a>
        <a href="/x">click here</a></body></html>"#;
    let mut inp = inputs(vec![
        page("https://ex.test/", 200, bad),
        page("https://ex.test/b", 200, SECOND),
        page("https://ex.test/x", 500, ""),
    ]);
    inp.link_targets = vec![LinkTarget {
        url: "https://ex.test/gone".into(),
        status: 404,
        hops: 0,
        final_url: "https://ex.test/gone".into(),
        sources: vec!["https://ex.test/".into()],
    }];
    inp
}

#[test]
fn catalogue_covers_every_code_an_audit_emits() {
    let known: BTreeSet<&str> = catalogue::table_codes().collect();
    let report = seo_audit::audit(&bad_site());
    assert!(!report.findings.is_empty());
    let missing: BTreeSet<&str> = report
        .findings
        .iter()
        .map(|f| f.code)
        .filter(|c| !known.contains(c))
        .collect();
    assert!(
        missing.is_empty(),
        "emitted but missing from catalogue.rs: {missing:?}"
    );
    for f in &report.findings {
        assert!(
            CATEGORY_IDS.contains(&f.category),
            "{} files {} under {}, which is not canonical",
            f.code,
            f.code,
            f.category
        );
    }
}

#[test]
fn catalogue_entries_are_unique_and_well_formed() {
    let entries = catalogue::entries();
    let codes: BTreeSet<&str> = entries.iter().map(|e| e.code).collect();
    assert_eq!(codes.len(), entries.len(), "duplicate code in catalogue.rs");
    for e in &entries {
        assert!(
            CATEGORY_IDS.contains(&e.category),
            "{}: category {}",
            e.code,
            e.category
        );
        assert!(matches!(e.severity, "fail" | "warn" | "info"), "{}", e.code);
        assert!(!e.description.is_empty(), "{} has no description", e.code);
    }
    let linked = entries.iter().find(|e| e.code == "LINK_EQUITY_LOW");
    assert!(linked.is_some_and(|e| e.incumbents.iter().any(|i| i.starts_with("rustyseo:"))));
}

#[test]
fn readiness_fix_prompts_are_attached_to_observed_findings_only() {
    let inp = inputs(vec![page("https://ex.test/", 200, HOME)]);
    let mut report = seo_audit::audit(&inp);
    report.findings.clear();
    let fields = super::report_fields(&inp, &report, &ReportOptions::default());
    assert!(fields.iter().any(|(key, value)| key == "remediations"
        && matches!(value, JsonValue::Array(items) if items.is_empty())));
    report.findings.push(
        crate::seo_rules::geo::page_checks(
            &inp,
            &page(
                "https://ex.test/",
                200,
                "<form toolname=\"bad name!\"></form>",
            ),
            true,
        )
        .into_iter()
        .find(|f| f.code == "AGENT_WEBMCP_INVALID")
        .expect("invalid legacy declaration is observed"),
    );
    let fields = super::report_fields(&inp, &report, &ReportOptions::default());
    let JsonValue::Array(rows) = &fields
        .iter()
        .find(|(key, _)| key == "remediations")
        .unwrap()
        .1
    else {
        panic!("remediations must be an array")
    };
    assert_eq!(rows.len(), 1);
    let JsonValue::Object(row) = &rows[0] else {
        panic!("remediation must be an object")
    };
    assert!(row.iter().any(
        |(key, value)| key == "automatic_execution" && matches!(value, JsonValue::Bool(false))
    ));
    assert!(row
        .iter()
        .any(|(key, value)| key == "finding_index" && matches!(value, JsonValue::Number(0.0))));
    assert!(row.iter().any(|(key, value)| key == "verification"
        && matches!(value, JsonValue::String(text) if text.contains("invoke"))));
    assert!(catalogue::remediation("NOT_A_REAL_CODE").is_none());
    let json = catalogue::to_json(&catalogue::entries());
    let rule = json["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["code"] == "AGENT_WEBMCP_INVALID")
        .unwrap();
    assert!(rule["remediation"]["evidence_limit"]
        .as_str()
        .unwrap()
        .contains("Static HTML"));
}

#[test]
fn rules_markdown_file_matches_the_catalogue() {
    let expected = catalogue::to_markdown(&catalogue::entries());
    let on_disk = include_str!("../../../../docs/seo/RULES.md");
    assert_eq!(
        on_disk, expected,
        "docs/seo/RULES.md is stale: regenerate it with `webfold seo-rules --format md > docs/seo/RULES.md`"
    );
}

#[test]
fn rescoring_with_an_empty_policy_matches_the_audit() {
    let inp = bad_site();
    let report = seo_audit::audit(&inp);
    let again = policy::rescore(&inp, report.findings.clone());
    assert_eq!(again.score, report.score);
    assert_eq!(again.category_scores, report.category_scores);
    assert_eq!(again.categories, report.categories);
    assert_eq!(again.pages.len(), report.pages.len());
    for (a, b) in again.pages.iter().zip(&report.pages) {
        assert_eq!((a.score, a.fails, a.warns), (b.score, b.fails, b.warns));
        assert_eq!(a.category_scores, b.category_scores);
    }
    let untouched = policy::apply(&inp, report.clone(), &Policy::default());
    assert_eq!(untouched.score, report.score);
}

#[test]
fn policy_parses_warns_on_unknown_codes_and_applies_before_scoring() {
    let text = r#"{"disable": ["NOT_A_CODE", "LINK_BROKEN"],
                   "severity": {"CORE_TITLE_LENGTH": "info"},
                   "unscored": ["MISSING_H1"],
                   "disable_categories": ["legal", "nonsense"]}"#;
    let policy = Policy::from_json(text).expect("policy parses");
    assert!(
        policy.warnings.iter().any(|w| w.contains("NOT_A_CODE")),
        "{:?}",
        policy.warnings
    );
    assert!(policy.warnings.iter().any(|w| w.contains("nonsense")));
    assert!(!policy.warnings.iter().any(|w| w.contains("LINK_BROKEN")));

    let inp = bad_site();
    let before = seo_audit::audit(&inp);
    assert!(before.findings.iter().any(|f| f.code == "LINK_BROKEN"));
    let after = policy::apply(&inp, before.clone(), &policy);
    assert!(
        !after.findings.iter().any(|f| f.code == "LINK_BROKEN"),
        "disabled code kept"
    );
    let long = after
        .findings
        .iter()
        .filter(|f| f.code == "CORE_TITLE_LENGTH")
        .collect::<Vec<_>>();
    assert!(!long.is_empty());
    assert!(long
        .iter()
        .all(|f| !f.penalized && f.severity == crate::seo::SignalSeverity::Pass));
    let unscored = after
        .findings
        .iter()
        .filter(|f| f.code == "MISSING_H1")
        .collect::<Vec<_>>();
    assert!(unscored.iter().all(|f| !f.penalized));
    assert!(
        after.score >= before.score,
        "dropping penalties cannot lower the score"
    );
}

#[test]
fn policy_rejects_bad_documents() {
    assert!(Policy::from_json("[]").is_err());
    assert!(Policy::from_json(r#"{"disable": "LINK_BROKEN"}"#).is_err());
    assert!(Policy::from_json(r#"{"severity": {"LINK_BROKEN": "fatal"}}"#).is_err());
    assert!(Policy::from_json(r#"{"bogus": []}"#).is_err());
    assert!(Policy::from_json("not json").is_err());
}

#[test]
fn policy_is_echoed_in_the_report_json() {
    let policy =
        Policy::from_json(r#"{"disable": ["LINK_BROKEN"], "severity": {"X_CODE": "warn"}}"#)
            .expect("parses");
    let json = policy.to_json();
    let JsonValue::Object(fields) = json else {
        panic!("policy is an object")
    };
    assert!(fields.iter().any(|(k, _)| k == "disable"));
    assert!(fields.iter().any(|(k, _)| k == "severity"));
}

#[test]
fn extractor_returns_first_matches_and_search_hits() {
    let html = r#"<html><body><div class="price">$10</div><p class="price">  $12  </p>
        <span class="price">$14</span><span class="price">$16</span><span class="price">$18</span>
        <span class="price">$20</span><p>Hello   World</p></body></html>"#;
    let inp = inputs(vec![page("https://ex.test/", 200, html)]);
    let opts = ReportOptions {
        policy: Policy::default(),
        extract: vec![Selector {
            name: "price".into(),
            css: ".price".into(),
        }],
        search: vec!["hello world".into(), "missing text".into()],
        ..Default::default()
    };
    let results = extract::run(&inp, &opts.extract, &opts.search);
    assert_eq!(results.len(), 1);
    let values = &results[0].selectors[0].1;
    assert_eq!(values.len(), extract::MAX_MATCHES);
    assert_eq!(values[0], "$10");
    assert_eq!(values[1], "$12");
    assert_eq!(
        results[0].searches,
        vec![("hello world".into(), true), ("missing text".into(), false)]
    );

    let rows = pages::table_with(&inp, &[], &results);
    assert_eq!(
        string(rows[0].get("extract:price").expect("column")),
        "$10 | $12 | $14 | $16 | $18"
    );
    assert!(boolean(rows[0].get("search:hello world").expect("column")));
}

#[test]
fn extractor_caps_text_length() {
    let long = "x".repeat(500);
    let html = format!("<p class=\"t\">{long}</p>");
    let inp = inputs(vec![page(
        "https://ex.test/",
        200,
        &format!("<html><body>{html}</body></html>"),
    )]);
    let sel = Selector {
        name: "t".into(),
        css: "p.t".into(),
    };
    let results = extract::run(&inp, &[sel], &[]);
    let class_only = extract::run(
        &inp,
        &[Selector {
            name: "t".into(),
            css: ".t".into(),
        }],
        &[],
    );
    assert_eq!(
        class_only[0].selectors[0].1.len(),
        1,
        "class-only selector '.t' should match: {:?}",
        class_only[0].selectors
    );
    assert_eq!(
        results[0].selectors[0].1.len(),
        1,
        "compound selector 'p.t' should match: {:?}",
        results[0].selectors
    );
    assert_eq!(
        results[0].selectors[0].1[0].chars().count(),
        extract::MAX_TEXT_CHARS
    );
}

#[test]
fn extract_option_parsing_reports_errors() {
    assert_eq!(
        extract::parse_extract("price=.price").map(|s| (s.name, s.css)),
        Ok(("price".to_string(), ".price".to_string()))
    );
    assert!(extract::parse_extract("no-equals").is_err());
    assert!(extract::parse_extract("=.price").is_err());
    assert!(extract::parse_extract("name=").is_err());
    assert!(extract::parse_extract("bad name=.x").is_err());
    assert!(extract::parse_search("   ").is_err());
    assert!(extract::parse_search("hello").is_ok());
}

#[test]
fn internal_link_score_matches_the_rule_message() {
    let mut pages_vec = vec![page(
        "https://ex.test/",
        200,
        &hub_html(&["a", "b", "c", "d", "e", "f", "g"]),
    )];
    for name in ["a", "b", "c", "d", "e", "f", "g"] {
        let links: Vec<String> = if name == "a" || name == "b" {
            vec!["/".into(), "/x".into()]
        } else {
            vec!["/".into()]
        };
        pages_vec.push(page(
            &format!("https://ex.test/{name}"),
            200,
            &links_html(&links),
        ));
    }
    pages_vec.push(page("https://ex.test/x", 200, &links_html(&[])));
    let inp = inputs(pages_vec);
    let report = seo_audit::audit(&inp);
    let emitted: Vec<&seo_audit::Finding> = report
        .findings
        .iter()
        .filter(|f| f.code == "LINK_EQUITY_LOW")
        .collect();
    let link_codes: Vec<(&str, String)> = report
        .findings
        .iter()
        .filter(|f| f.code.starts_with("LINK_"))
        .map(|f| (f.code, f.url.clone().unwrap_or_default()))
        .collect();
    assert!(
        !emitted.is_empty(),
        "fixture must trigger LINK_EQUITY_LOW; link findings: {link_codes:?}"
    );
    let rows = pages::table(&inp, &report.findings);
    for f in emitted {
        let url = f.url.as_deref().unwrap_or_default();
        let row = rows
            .iter()
            .find(|r| r.url == url)
            .expect("row for the page");
        let shown = number(&field(row, "internal_link_score"));
        let stated: f64 = f
            .message
            .split_whitespace()
            .nth(3)
            .and_then(|s| s.parse().ok())
            .unwrap_or(-1.0);
        assert_eq!(
            format!("{shown:.0}"),
            format!("{stated:.0}"),
            "{}",
            f.message
        );
    }
    let g = graph::build(&inp);
    assert_eq!(graph::link_scores(&g).len(), inp.pages.len());
}

fn hub_html(links: &[&str]) -> String {
    let anchors: Vec<String> = links
        .iter()
        .map(|l| format!("<a href=\"/{l}\">{l}</a>"))
        .collect();
    format!(
        "<html><head><title>Hub</title></head><body><h1>Hub</h1>{}</body></html>",
        anchors.join("")
    )
}

fn links_html(links: &[String]) -> String {
    let anchors: Vec<String> = links
        .iter()
        .map(|l| format!("<a href=\"{l}\">link</a>"))
        .collect();
    format!(
        "<html><head><title>Page</title></head><body><h1>Page</h1>{}</body></html>",
        anchors.join("")
    )
}

/// A unique directory under the system temp dir, removed by the caller.
fn scratch_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("webfold-seo-{tag}-{}-{nanos}", std::process::id()))
}

#[test]
fn history_stores_reports_and_prunes_to_the_newest() {
    use super::history;
    let dir = scratch_dir("history");
    let base = 1_700_000_000u64;
    for i in 0..(history::KEEP as u64 + 5) {
        let json = format!("{{\"n\":{i}}}");
        history::store(&dir, "Ex.test", &json, base + i * 60).expect("store");
    }
    let host_dir = dir.join("ex.test");
    let files = history::list(&host_dir).expect("list");
    assert_eq!(files.len(), history::KEEP);
    let newest = std::fs::read_to_string(files.last().expect("newest")).expect("read");
    assert_eq!(newest, format!("{{\"n\":{}}}", history::KEEP as u64 + 4));
    // Five reports were pruned: the oldest kept is the sixth one stored, 300 seconds after the first.
    let oldest = files
        .first()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str());
    assert_eq!(oldest, Some("20231114T221820Z.json"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn history_same_second_never_overwrites_and_ignores_foreign_files() {
    use super::history;
    let dir = scratch_dir("history-same");
    let host_dir = dir.join("ex.test");
    std::fs::create_dir_all(&host_dir).expect("mkdir");
    std::fs::write(host_dir.join("notes.txt"), "keep me").expect("write");
    let t = 1_700_000_000u64;
    let a = history::store(&dir, "ex.test", "one", t).expect("first");
    let b = history::store(&dir, "ex.test", "two", t).expect("second");
    assert_ne!(a, b);
    assert_eq!(std::fs::read_to_string(&a).expect("read"), "one");
    assert_eq!(std::fs::read_to_string(&b).expect("read"), "two");
    assert_eq!(
        b.file_name().and_then(|n| n.to_str()),
        Some("20231114T221320Z-2.json")
    );
    assert_eq!(
        std::fs::read_to_string(host_dir.join("notes.txt")).expect("still there"),
        "keep me"
    );
    let (older, newer) = history::last_two(&dir, "ex.test").expect("two reports");
    assert_eq!((older, newer), (a, b));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn history_names_and_stamps() {
    use super::history;
    assert_eq!(history::timestamp_stem(0), "19700101T000000Z");
    assert_eq!(history::timestamp_stem(1_700_000_000), "20231114T221320Z");
    assert_eq!(
        history::host_dir_name("Ex.test:8080").as_deref(),
        Some("ex.test_8080")
    );
    assert_eq!(history::host_dir_name(""), None);
    assert_eq!(history::host_dir_name("..evil"), None);
}

#[test]
fn history_last_two_needs_two_reports() {
    let dir = scratch_dir("history-few");
    std::fs::create_dir_all(dir.join("ex.test")).expect("mkdir");
    assert!(super::history::last_two(&dir, "ex.test").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn report_fields_carry_table_policy_and_extractions() {
    let inp = inputs(vec![page("https://ex.test/", 200, HOME)]);
    let report = seo_audit::audit(&inp);
    let opts = ReportOptions::default();
    let fields = super::report_fields(&inp, &report, &opts);
    let keys: Vec<&str> = fields.iter().map(|(k, _)| k.as_str()).collect();
    for key in [
        "pages_table_columns",
        "pages_table",
        "extractions",
        "policy",
        "policy_warnings",
    ] {
        assert!(keys.contains(&key), "missing {key}");
    }
}

#[test]
fn report_fields_use_the_options_they_are_given() {
    let inp = inputs(vec![page("https://ex.test/", 200, HOME)]);
    let report = seo_audit::audit(&inp);
    let opts = ReportOptions {
        policy: super::policy::Policy {
            warnings: vec!["no-such-rule".into()],
            ..Default::default()
        },
        ..ReportOptions::default()
    };
    let fields = super::report_fields(&inp, &report, &opts);
    let warnings = fields
        .iter()
        .find(|(k, _)| k == "policy_warnings")
        .map(|(_, v)| v.clone());
    let listed = match warnings {
        Some(JsonValue::Array(items)) => items
            .iter()
            .any(|v| matches!(v, JsonValue::String(s) if s == "no-such-rule")),
        _ => false,
    };
    assert!(listed, "the policy given is the one reported");
}
