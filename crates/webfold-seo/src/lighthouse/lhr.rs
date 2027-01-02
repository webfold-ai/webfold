//! The result of a run, and its JSON in Lighthouse's shape (`lhr`), plus a markdown report and a
//! CSV table. This file owns everything here.

use serde_json::{json, Map, Value};

use super::config::{self, AuditRef};
use super::scoring;
use super::{AuditResult, FormFactor, ScoreDisplayMode, Settings};

/// One category's score and the audits it is made of.
#[derive(Debug, Clone)]
pub struct CategoryResult {
    pub id: &'static str,
    pub title: &'static str,
    /// 0.0 to 1.0; `None` when no weighted audit produced a score.
    pub score: Option<f64>,
}

/// The result of auditing one page.
#[derive(Debug, Clone)]
pub struct Lhr {
    pub requested_url: String,
    pub final_url: String,
    pub fetch_time: String,
    pub settings: Settings,
    pub audits: Vec<AuditResult>,
    pub categories: Vec<CategoryResult>,
    /// Native full rule artifact, separate from Lighthouse category scoring.
    pub accessibility: super::artifacts::Accessibility,
    /// Problems with the run as a whole.
    pub run_warnings: Vec<String>,
    pub runtime_error: Option<String>,
    pub total_ms: u64,
    /// Execution provenance, independent of category scores.
    pub rendered: bool,
    pub main_document_status: u16,
}

/// The Lighthouse version this rebuild follows, with the webfold suffix.
pub const LIGHTHOUSE_VERSION: &str = "13.6.0-webfold";

/// The score threshold of the passing band (`PASS_THRESHOLD`).
const PASS_THRESHOLD: f64 = 0.9;

fn form_factor_name(form_factor: FormFactor) -> &'static str {
    match form_factor {
        FormFactor::Mobile => "mobile",
        FormFactor::Desktop => "desktop",
    }
}

fn find_audit<'a>(lhr: &'a Lhr, id: &str) -> Option<&'a AuditResult> {
    lhr.audits.iter().find(|a| a.id == id)
}

fn category_config(id: &str) -> Option<&'static config::Category> {
    config::categories().iter().find(|c| c.id == id)
}

/// The audit ref's weight as Lighthouse writes it: 0 for a not-applicable, informative or manual
/// audit, otherwise the configured weight (`scoreAllCategories` in `core/scoring.js`). An audit
/// with no result keeps its configured weight.
fn written_weight(lhr: &Lhr, r: &AuditRef) -> f64 {
    match find_audit(lhr, r.id) {
        Some(a) => scoring::effective_weight(r.weight, a.score_display_mode),
        None => r.weight,
    }
}

fn audit_json(a: &AuditResult, form_factor: FormFactor) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(a.id));
    m.insert("title".into(), json!(a.title));
    m.insert("description".into(), json!(a.description));
    m.insert("score".into(), json!(a.score));
    m.insert(
        "scoreDisplayMode".into(),
        json!(a.score_display_mode.as_str()),
    );
    if let Some(v) = a.numeric_value {
        m.insert("numericValue".into(), json!(v));
    }
    if let Some(unit) = a.numeric_unit {
        m.insert("numericUnit".into(), json!(unit));
    }
    if let Some(dv) = &a.display_value {
        m.insert("displayValue".into(), json!(dv));
    }
    if let Some(details) = &a.details {
        m.insert("details".into(), details.clone());
    }
    if a.score_display_mode == ScoreDisplayMode::Numeric {
        if let Some((p10, median)) = config::score_curve(a.id, form_factor) {
            m.insert(
                "scoringOptions".into(),
                json!({"p10": p10, "median": median}),
            );
        }
    }
    if !a.metric_savings.is_empty() {
        let savings: Map<String, Value> = a
            .metric_savings
            .iter()
            .map(|&(k, v)| (k.to_string(), json!(v)))
            .collect();
        m.insert("metricSavings".into(), Value::Object(savings));
    }
    if !a.warnings.is_empty() {
        m.insert("warnings".into(), json!(a.warnings));
    }
    if let Some(msg) = &a.error_message {
        m.insert("errorMessage".into(), json!(msg));
    }
    if a.modelled {
        m.insert("modelled".into(), json!(true));
    }
    Value::Object(m)
}

fn category_json(lhr: &Lhr, c: &CategoryResult) -> Value {
    let refs: Vec<Value> = category_config(c.id)
        .map(|cfg| {
            cfg.audit_refs
                .iter()
                .map(|r| {
                    let mut m = Map::new();
                    m.insert("id".into(), json!(r.id));
                    m.insert("weight".into(), json!(written_weight(lhr, r)));
                    if let Some(g) = r.group {
                        m.insert("group".into(), json!(g));
                    }
                    if let Some(acr) = r.acronym {
                        m.insert("acronym".into(), json!(acr));
                    }
                    Value::Object(m)
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "id": c.id,
        "title": c.title,
        "score": c.score,
        "auditRefs": refs,
    })
}

/// The result as Lighthouse's JSON (`lighthouseVersion`, `requestedUrl`, `finalDisplayedUrl`,
/// `audits`, `categories`, `categoryGroups`, `configSettings`, `timing`, ...), with
/// `"webfoldVersion"` added and every modelled audit marked `"modelled": true`.
///
/// Keys that Lighthouse leaves undefined (`numericValue`, `displayValue`, `details`,
/// `errorMessage`, `warnings`, `metricSavings`) are omitted when empty. Category audit refs carry
/// the weight Lighthouse writes: zero for not-applicable, informative and manual audits.
/// `mainDocumentUrl` is the final URL, since the result has no separate main-document field.
pub fn to_json(lhr: &Lhr) -> Value {
    let settings = &lhr.settings;
    let ff = settings.form_factor;
    let throttling = config::throttling(ff);
    let emulation = config::screen_emulation(ff);

    let audits: Map<String, Value> = lhr
        .audits
        .iter()
        .map(|a| (a.id.to_string(), audit_json(a, ff)))
        .collect();
    let categories: Map<String, Value> = lhr
        .categories
        .iter()
        .map(|c| (c.id.to_string(), category_json(lhr, c)))
        .collect();
    let category_groups: Map<String, Value> = config::groups()
        .iter()
        .filter(|g| g.id != "hidden")
        .map(|g| (g.id.to_string(), json!({"title": g.title})))
        .collect();

    let only_categories = if settings.only_categories.is_empty() {
        Value::Null
    } else {
        json!(settings.only_categories)
    };

    let mut root = json!({
        "lighthouseVersion": LIGHTHOUSE_VERSION,
        "webfoldVersion": env!("CARGO_PKG_VERSION"),
        "requestedUrl": lhr.requested_url,
        "mainDocumentUrl": lhr.final_url,
        "finalDisplayedUrl": lhr.final_url,
        "fetchTime": lhr.fetch_time,
        "gatherMode": "navigation",
        "webfoldExecution": {
            "engine": "native",
            "rendered": lhr.rendered,
            "mainDocumentStatus": lhr.main_document_status,
            "liveNetwork": settings.live_network,
        },
        "runWarnings": lhr.run_warnings,
        "audits": audits,
        "configSettings": {
            "formFactor": form_factor_name(ff),
            "throttlingMethod": "simulate",
            "throttling": {
                "rttMs": throttling.rtt_ms,
                "throughputKbps": throttling.throughput_kbps,
                "requestLatencyMs": throttling.request_latency_ms,
                "downloadThroughputKbps": throttling.download_throughput_kbps,
                "uploadThroughputKbps": throttling.upload_throughput_kbps,
                "cpuSlowdownMultiplier": throttling.cpu_slowdown_multiplier,
            },
            "screenEmulation": {
                "mobile": emulation.mobile,
                "width": emulation.width,
                "height": emulation.height,
                "deviceScaleFactor": emulation.device_scale_factor,
                "disabled": emulation.disabled,
            },
            "onlyCategories": only_categories,
        },
        "categories": categories,
        "categoryGroups": category_groups,
        "timing": { "total": lhr.total_ms as f64 },
    });
    if settings.only_categories.is_empty()
        || settings
            .only_categories
            .iter()
            .any(|x| x == "accessibility")
    {
        root["webfoldAccessibility"] = accessibility_json(&lhr.accessibility);
    }
    if let (Some(msg), Value::Object(m)) = (&lhr.runtime_error, &mut root) {
        m.insert(
            "runtimeError".into(),
            json!({"code": "RUNTIME_ERROR", "message": msg}),
        );
    }
    root
}

/// Machine-readable rule coverage; missing, duplicate or unknown rules cannot masquerade as a
/// complete audit. Raw DOM snippets are intentionally not exported in this extension.
fn accessibility_json(a: &super::artifacts::Accessibility) -> Value {
    use std::collections::BTreeMap;
    let expected = super::axe::rules();
    let mut states = BTreeMap::new();
    let mut invalid = false;
    for (ids, state) in [
        (
            a.passes.iter().map(String::as_str).collect::<Vec<_>>(),
            "passed",
        ),
        (
            a.not_applicable.iter().map(String::as_str).collect(),
            "inapplicable",
        ),
        (
            a.violations.iter().map(|r| r.id.as_str()).collect(),
            "failed",
        ),
        (
            a.incomplete.iter().map(|r| r.id.as_str()).collect(),
            "incomplete",
        ),
    ] {
        for id in ids {
            if states.insert(id, state).is_some() || !expected.iter().any(|r| r.id == id) {
                invalid = true;
            }
        }
    }
    let complete = !a.version.is_empty() && !invalid && states.len() == expected.len();
    let rules: Vec<_> = expected.iter().map(|r| {
        let nodes = a.violations.iter().chain(&a.incomplete).find(|x| x.id == r.id).map(|x| x.nodes.len()).unwrap_or(0);
        json!({"id": r.id, "state": states.get(r.id).copied().unwrap_or("not_measured"), "reportedNodes": nodes, "tags": r.tags})
    }).collect();
    json!({
        "schema": "webfold-accessibility-v1",
        "engine": a.version,
        "catalogue": "axe-core-4.14.0",
        "state": if complete {"complete"} else if a.version.is_empty() {"not_measured"} else {"partial"},
        "expectedRules": expected.len(),
        "rules": rules,
        "techniqueObservations": a.technique_observations.iter().map(|x| json!({"id": x.id, "criterion": x.criterion, "state": "needs_review", "selector": x.node.selector, "message": x.node.explanation})).collect::<Vec<_>>(),
        "techniqueCatalogue": super::axe::techniques::IDS,
        "wcagConformance": "not_assessed",
    })
}

/// The score as a whole number from 0 to 100, or `n/a`.
fn percent(score: Option<f64>) -> String {
    match score {
        Some(s) => format!("{:.0}", s * 100.0),
        None => "n/a".to_string(),
    }
}

/// A short markdown report: the run's URLs, category scores out of 100, then, per category, the
/// weighted audits that fail (score below 0.9) or errored, with their display values.
pub fn to_markdown(lhr: &Lhr) -> String {
    let mut out = String::new();
    out.push_str("# Lighthouse report (webfold)\n\n");
    out.push_str(&format!("- Requested URL: {}\n", lhr.requested_url));
    out.push_str(&format!("- Final URL: {}\n", lhr.final_url));
    out.push_str(&format!(
        "- Form factor: {}\n",
        form_factor_name(lhr.settings.form_factor)
    ));
    if !lhr.fetch_time.is_empty() {
        out.push_str(&format!("- Fetched: {}\n", lhr.fetch_time));
    }
    out.push_str(&format!("- Total time: {} ms\n\n", lhr.total_ms));

    out.push_str("## Scores\n\n| Category | Score |\n|---|---|\n");
    for c in &lhr.categories {
        out.push_str(&format!("| {} | {} |\n", c.title, percent(c.score)));
    }
    out.push('\n');

    for c in &lhr.categories {
        out.push_str(&format!("## {}\n\n", c.title));
        let mut failing = Vec::new();
        if let Some(cfg) = category_config(c.id) {
            for r in cfg.audit_refs.iter().filter(|r| r.weight > 0.0) {
                let Some(a) = find_audit(lhr, r.id) else {
                    continue;
                };
                if a.score_display_mode == ScoreDisplayMode::Error {
                    let msg = a.error_message.as_deref().unwrap_or("error");
                    failing.push(format!("- {} (`{}`): error: {}\n", a.title, a.id, msg));
                } else if let Some(s) = a.score.filter(|s| *s < PASS_THRESHOLD) {
                    let dv = a
                        .display_value
                        .as_deref()
                        .map(|d| format!(" ({d})"))
                        .unwrap_or_default();
                    failing.push(format!(
                        "- {} (`{}`): {}/100{}\n",
                        a.title,
                        a.id,
                        percent(Some(s)),
                        dv
                    ));
                }
            }
        }
        if failing.is_empty() {
            out.push_str("No failing audits.\n\n");
        } else {
            for line in failing {
                out.push_str(&line);
            }
            out.push('\n');
        }
    }

    if !lhr.run_warnings.is_empty() {
        out.push_str("## Warnings\n\n");
        for w in &lhr.run_warnings {
            out.push_str(&format!("- {w}\n"));
        }
        out.push('\n');
    }
    if let Some(err) = &lhr.runtime_error {
        out.push_str(&format!("## Runtime error\n\n{err}\n"));
    }
    out
}

/// One CSV field, quoted when it holds a comma, a quote or a line break.
fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// A CSV table with one row per audit: `category,id,score,numeric_value,display_value`. An audit
/// listed in several categories is written under the first one in report order; an audit in no
/// category has an empty category field. Missing values are empty fields.
pub fn to_csv(lhr: &Lhr) -> String {
    let mut out = String::from("category,id,score,numeric_value,display_value\n");
    for a in &lhr.audits {
        let category = config::categories()
            .iter()
            .find(|c| c.audit_refs.iter().any(|r| r.id == a.id))
            .map(|c| c.id)
            .unwrap_or("");
        let score = a.score.map(|s| s.to_string()).unwrap_or_default();
        let numeric = a.numeric_value.map(|v| v.to_string()).unwrap_or_default();
        let display = a.display_value.as_deref().unwrap_or("");
        let fields = [
            csv_field(category),
            csv_field(a.id),
            score,
            numeric,
            csv_field(display),
        ];
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_lhr() -> Lhr {
        let mut fcp = AuditResult::new("first-contentful-paint", ScoreDisplayMode::Numeric);
        fcp.title = "First Contentful Paint".into();
        fcp.description = "Time until the first text or image is painted.".into();
        fcp.score = Some(0.02);
        fcp.numeric_value = Some(6795.362);
        fcp.numeric_unit = Some("millisecond");
        fcp.display_value = Some("6.8 s".into());

        let mut crawl = AuditResult::new("is-crawlable", ScoreDisplayMode::Binary);
        crawl.title = "Page is blocked from indexing".into();
        crawl.score = Some(0.0);
        crawl.display_value = Some("noindex, found, twice".into());

        let mut redirects = AuditResult::new("redirects-http", ScoreDisplayMode::NotApplicable);
        redirects.title = "Redirects HTTP to HTTPS".into();
        redirects.score = None;

        let mut broken = AuditResult::new("is-on-https", ScoreDisplayMode::Error);
        broken.title = "Uses HTTPS".into();
        broken.error_message = Some("missing the final URL".into());

        let mut tbt = AuditResult::new("total-blocking-time", ScoreDisplayMode::Numeric);
        tbt.title = "Total Blocking Time".into();
        tbt.score = Some(1.0);
        tbt.numeric_value = Some(0.0);
        tbt.modelled = true;
        tbt.metric_savings = vec![("TBT", 0.0)];

        Lhr {
            rendered: false,
            main_document_status: 200,
            requested_url: "https://example.test/".into(),
            final_url: "https://example.test/".into(),
            fetch_time: "2026-01-01T00:00:00.000Z".into(),
            settings: Settings {
                form_factor: FormFactor::Mobile,
                only_categories: Vec::new(),
                live_network: false,
            },
            audits: vec![fcp, crawl, redirects, broken, tbt],
            categories: vec![
                CategoryResult {
                    id: "performance",
                    title: "Performance",
                    score: Some(0.5),
                },
                CategoryResult {
                    id: "seo",
                    title: "SEO",
                    score: None,
                },
            ],
            accessibility: Default::default(),
            run_warnings: vec!["robots.txt missing".into()],
            runtime_error: None,
            total_ms: 1234,
        }
    }

    #[test]
    fn json_has_the_lighthouse_top_level_shape() {
        let v = to_json(&sample_lhr());
        assert_eq!(v["lighthouseVersion"], "13.6.0-webfold");
        assert_eq!(v["webfoldVersion"], env!("CARGO_PKG_VERSION"));
        assert_eq!(v["requestedUrl"], "https://example.test/");
        assert_eq!(v["mainDocumentUrl"], "https://example.test/");
        assert_eq!(v["finalDisplayedUrl"], "https://example.test/");
        assert_eq!(v["fetchTime"], "2026-01-01T00:00:00.000Z");
        assert_eq!(v["gatherMode"], "navigation");
        assert_eq!(v["runWarnings"][0], "robots.txt missing");
        assert!(v.get("runtimeError").is_none());
        assert_eq!(v["timing"]["total"], 1234.0);
        assert!(v["categoryGroups"]["metrics"]["title"].is_string());
        assert!(v["categoryGroups"].get("hidden").is_none());
    }

    #[test]
    fn accessibility_extension_requires_complete_distinct_catalogue() {
        let mut lhr = sample_lhr();
        let a = &mut lhr.accessibility;
        a.version = "webfold-axe/1".into();
        a.passes = super::super::axe::rules()
            .iter()
            .map(|r| r.id.to_string())
            .collect();
        let v = to_json(&lhr);
        assert_eq!(v["webfoldAccessibility"]["state"], "complete");
        assert_eq!(v["webfoldAccessibility"]["expectedRules"], 105);
        assert_eq!(v["webfoldAccessibility"]["wcagConformance"], "not_assessed");
        lhr.accessibility.passes.pop();
        assert_eq!(to_json(&lhr)["webfoldAccessibility"]["state"], "partial");
        lhr.accessibility
            .passes
            .push(lhr.accessibility.passes[0].clone());
        assert_eq!(to_json(&lhr)["webfoldAccessibility"]["state"], "partial");
        assert_eq!(
            to_json(&sample_lhr())["webfoldAccessibility"]["state"],
            "not_measured"
        );
    }

    #[test]
    fn json_audit_fields_and_optional_keys() {
        let v = to_json(&sample_lhr());
        let fcp = &v["audits"]["first-contentful-paint"];
        assert_eq!(fcp["id"], "first-contentful-paint");
        assert_eq!(fcp["scoreDisplayMode"], "numeric");
        assert_eq!(fcp["numericUnit"], "millisecond");
        assert_eq!(fcp["displayValue"], "6.8 s");
        assert_eq!(fcp["scoringOptions"]["p10"], 1800.0);
        assert_eq!(fcp["scoringOptions"]["median"], 3000.0);
        assert!(fcp.get("modelled").is_none());

        let crawl = &v["audits"]["is-crawlable"];
        assert_eq!(crawl["scoreDisplayMode"], "binary");
        assert!(crawl.get("numericValue").is_none());
        assert!(crawl.get("scoringOptions").is_none());

        let broken = &v["audits"]["is-on-https"];
        assert!(broken["score"].is_null());
        assert_eq!(broken["scoreDisplayMode"], "error");
        assert_eq!(broken["errorMessage"], "missing the final URL");

        let tbt = &v["audits"]["total-blocking-time"];
        assert_eq!(tbt["modelled"], true);
        assert_eq!(tbt["metricSavings"]["TBT"], 0.0);
    }

    #[test]
    fn json_config_settings_and_categories() {
        let v = to_json(&sample_lhr());
        let cfg = &v["configSettings"];
        assert_eq!(cfg["formFactor"], "mobile");
        assert_eq!(cfg["throttlingMethod"], "simulate");
        assert_eq!(cfg["throttling"]["rttMs"], 150.0);
        assert_eq!(cfg["throttling"]["cpuSlowdownMultiplier"], 4.0);
        assert_eq!(cfg["screenEmulation"]["width"], 412);
        assert_eq!(cfg["screenEmulation"]["mobile"], true);
        assert!(cfg["onlyCategories"].is_null());

        let perf = &v["categories"]["performance"];
        assert_eq!(perf["title"], "Performance");
        assert_eq!(perf["score"], 0.5);
        let refs = perf["auditRefs"].as_array().map(Vec::len).unwrap_or(0);
        assert_eq!(refs, 50);
        let fcp_ref = perf["auditRefs"]
            .as_array()
            .and_then(|a| a.iter().find(|r| r["id"] == "first-contentful-paint"));
        assert_eq!(fcp_ref.map(|r| r["weight"].clone()), Some(json!(10.0)));
        assert_eq!(fcp_ref.map(|r| r["acronym"].clone()), Some(json!("FCP")));
        assert!(v["categories"]["seo"]["score"].is_null());
    }

    #[test]
    fn json_zeroes_weights_of_not_applicable_audits() {
        let v = to_json(&sample_lhr());
        // The SEO config gives is-crawlable weight 93/23; it is a binary audit here, so it keeps it.
        let seo = v["categories"]["seo"]["auditRefs"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let crawl = seo.iter().find(|r| r["id"] == "is-crawlable");
        assert!(crawl.is_some_and(|r| r["weight"].as_f64().unwrap_or(0.0) > 4.0));
        // redirects-http is not applicable in this run, so its weight is written as 0.
        let bp = {
            let mut lhr = sample_lhr();
            lhr.categories.push(CategoryResult {
                id: "best-practices",
                title: "Best Practices",
                score: Some(1.0),
            });
            to_json(&lhr)
        };
        let redirects = bp["categories"]["best-practices"]["auditRefs"]
            .as_array()
            .and_then(|a| a.iter().find(|r| r["id"] == "redirects-http").cloned());
        assert_eq!(redirects.map(|r| r["weight"].clone()), Some(json!(0.0)));
    }

    #[test]
    fn json_runtime_error_and_only_categories() {
        let mut lhr = sample_lhr();
        lhr.runtime_error = Some("browser crashed".into());
        lhr.settings.only_categories = vec!["seo".into()];
        let v = to_json(&lhr);
        assert_eq!(v["runtimeError"]["message"], "browser crashed");
        assert_eq!(v["configSettings"]["onlyCategories"][0], "seo");
    }

    #[test]
    fn markdown_lists_scores_and_failing_audits() {
        let md = to_markdown(&sample_lhr());
        assert!(md.contains("| Performance | 50 |"));
        assert!(md.contains("| SEO | n/a |"));
        assert!(md.contains("## Performance"));
        assert!(md.contains("First Contentful Paint"));
        assert!(md.contains("0/100"));
        assert!(md.contains("6.8 s"));
        // Passing audits are not listed.
        assert!(!md.contains("Total Blocking Time"));
        assert!(md.contains("robots.txt missing"));
        assert!(!md.contains("Runtime error"));
    }

    #[test]
    fn markdown_reports_runtime_error_and_errored_audits() {
        let mut lhr = sample_lhr();
        lhr.runtime_error = Some("boom".into());
        lhr.categories.push(CategoryResult {
            id: "best-practices",
            title: "Best Practices",
            score: None,
        });
        let md = to_markdown(&lhr);
        assert!(md.contains("## Runtime error\n\nboom"));
        assert!(md.contains("error: missing the final URL"));
    }

    #[test]
    fn csv_has_one_row_per_audit_with_quoting() {
        let mut lhr = sample_lhr();
        lhr.audits[1].display_value = Some("found, \"twice\"".into());
        let csv = to_csv(&lhr);
        let mut lines = csv.lines();
        assert_eq!(
            lines.next(),
            Some("category,id,score,numeric_value,display_value")
        );
        let rows: Vec<&str> = lines.collect();
        assert_eq!(rows.len(), 5);
        assert_eq!(
            rows[0],
            "performance,first-contentful-paint,0.02,6795.362,6.8 s"
        );
        assert!(rows[1].ends_with(",\"found, \"\"twice\"\"\""));
        // A modelled audit with no display value: empty trailing field.
        assert_eq!(rows[4], "performance,total-blocking-time,1,0,");
        // is-on-https is a best-practices audit with no score, value or display value.
        assert_eq!(rows[3], "best-practices,is-on-https,,,");
    }
}
