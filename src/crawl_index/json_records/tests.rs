//! Tests over the real DevEx Compass dataset, fetched 2026-11-15 and frozen under
//! `examples/fixtures/devex/` (the live source is `https://devexcompass.com/data/`).

use super::*;

const DATA: &str = include_str!("../../../examples/fixtures/devex/data.json");
const IDS: &str = include_str!("../../../examples/fixtures/devex/source_ids.json");
const SITEMAP: &str = include_str!("../../../examples/fixtures/devex/sitemap.xml");

fn records() -> (Parsed, Vec<Value>) {
    let p = parse_devex(DATA, IDS, SITEMAP).expect("parse");
    let r = p.metrics.iter().map(|m| metric_record(m, 1)).collect();
    (p, r)
}

#[test]
fn every_metric_record_is_a_document_and_taxonomy_is_not() {
    let (p, recs) = records();
    let all: Vec<Value> = serde_json::from_str(DATA).unwrap();
    let described = all
        .iter()
        .filter(|r| r.get("description").is_some())
        .count();
    assert_eq!(p.metrics.len(), described);
    assert_eq!(recs.len(), described);
    assert_eq!(p.metrics.len() + p.taxonomy_nodes, all.len());
    // One document per metric: urls are unique.
    let mut urls: Vec<&str> = recs.iter().filter_map(|r| r["url"].as_str()).collect();
    urls.sort_unstable();
    urls.dedup();
    assert_eq!(urls.len(), recs.len());
}

#[test]
fn url_is_the_library_page_when_the_sitemap_has_it_else_the_record_id() {
    let (p, _) = records();
    let cfr = p
        .metrics
        .iter()
        .find(|m| m.name == "Change Failure Rate")
        .unwrap();
    assert_eq!(
        cfr.url,
        "https://devexcompass.com/library/change-failure-rate-metric.html"
    );
    assert!(cfr.canonical_page);
    let dau = p
        .metrics
        .iter()
        .find(|m| m.name == "DAU/WAU/MAU for AI tools")
        .unwrap();
    assert_eq!(
        dau.url,
        "https://devexcompass.com/library/dau-wau-mau-for-ai-tools-metric.html"
    );
    let cb = p.metrics.iter().find(|m| m.name == "Code Churn").unwrap();
    assert!(!cb.canonical_page);
    assert_eq!(cb.url, format!("{DATA_URL}#{}", cb.id));
    let canonical = p.metrics.iter().filter(|m| m.canonical_page).count();
    let in_sitemap = sitemap_locs(SITEMAP)
        .iter()
        .filter(|u| u.ends_with("-metric.html"))
        .count();
    assert_eq!(
        canonical, in_sitemap,
        "every sitemap metric page is matched to a record"
    );
}

#[test]
fn related_and_references_resolve_to_names_and_urls() {
    let (p, recs) = records();
    let cfr = p
        .metrics
        .iter()
        .find(|m| m.name == "Change Failure Rate")
        .unwrap();
    assert!(!cfr.related.is_empty() && cfr.related.iter().all(|r| !r.name.is_empty()));
    assert!(cfr.companies.iter().any(|c| c.name == "Amplitude"));
    assert!(cfr.companies.iter().all(|c| c.url.starts_with("http")));
    assert!(p.unresolved.is_empty(), "unresolved: {:?}", p.unresolved);
    let r = recs
        .iter()
        .find(|r| r["name"] == "Change Failure Rate")
        .unwrap();
    assert_eq!(r["source"], SOURCE_TAG);
    assert!(r["attribution"].as_str().unwrap().contains("HASEL"));
    assert_eq!(r["fetched_at_ms"], 1);
}

fn first(recs: &[Value], q: &str) -> Option<String> {
    rank_records(recs, q, 5)
        .first()
        .map(|h| recs[h.index]["name"].as_str().unwrap_or("").to_string())
}

#[test]
fn exact_name_queries_return_the_named_metric_first() {
    let (_, recs) = records();
    for (q, want) in [
        ("change failure rate", "Change Failure Rate"),
        ("diff authoring time", "Diff Authoring Time"),
        ("DAU/WAU/MAU for AI tools", "DAU/WAU/MAU for AI tools"),
        ("Cycle Time", "Cycle Time"),
        ("deployment frequency", "Deployment Frequency"),
        ("code churn", "Code Churn"),
        ("Developer Satisfaction", "Developer Satisfaction"),
        ("focus time", "Focus Time"),
        ("Ease of Delivery", "Ease of Delivery"),
        ("branch lifetime", "Branch Lifetime"),
        ("AI usage events", "DAU/WAU/MAU for AI tools"), // an alias
    ] {
        assert_eq!(first(&recs, q).as_deref(), Some(want), "query {q:?}");
    }
}

#[test]
fn every_metric_is_first_for_its_own_name() {
    let (p, recs) = records();
    for m in &p.metrics {
        let hits = rank_records(&recs, &m.name, 3);
        let got = &recs[hits[0].index];
        // Two records may share a normalized name; the first must at least carry it.
        assert_eq!(
            normalize_name(got["name"].as_str().unwrap()),
            normalize_name(&m.name),
            "metric {:?}",
            m.name
        );
        assert!(hits[0].name_boost > 0.0);
    }
}

#[test]
fn negative_control_unrelated_query_matches_nothing() {
    let (_, recs) = records();
    assert!(rank_records(&recs, "kubernetes pod autoscaling ingress", 5).is_empty());
    assert!(rank_records(&recs, "", 5).is_empty());
}

#[test]
fn control_the_name_boost_is_what_makes_the_difference() {
    // Without the boost the plain term score must fail for at least one metric, otherwise
    // the ranking tests above could not tell the boost from nothing.
    let (p, recs) = records();
    let unboosted_wrong = p
        .metrics
        .iter()
        .filter(|m| {
            let mut hits = rank_records(&recs, &m.name, 200);
            hits.sort_by(|a, b| {
                (b.score - b.name_boost)
                    .partial_cmp(&(a.score - a.name_boost))
                    .unwrap()
            });
            recs[hits[0].index]["name"] != json!(m.name)
        })
        .count();
    assert!(
        unboosted_wrong > 0,
        "the boost changed nothing: test is vacuous"
    );
}

#[test]
fn ordinary_pages_without_a_name_get_no_boost() {
    let page = json!({"url": "https://x/", "title": "Change Failure Rate"});
    assert_eq!(exact_name_boost(&page, "change failure rate"), 0.0);
}
