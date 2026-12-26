//! The `site_audit` tool: fetch a site, then hand the fetched facts to `crate::seo_audit`.
//!
//! This file owns the network. Every judgement lives in `crate::seo_audit`.

use super::*;
use crate::crawl_plan::{host_of, normalize, resolve, Robots};
use crate::fetch::{FetchBackend, FetchOptions};
use crate::html_extract::{render, to_blocks};
use crate::seo::SeoAnalysis;
use crate::seo_audit::{self, CrawledPage, Finding, LinkTarget, SiteInputs, SiteReport};
use std::collections::{BTreeMap, HashSet, VecDeque};

/// Internal link targets traced per audit. Targets beyond this are not checked.
const LINK_TARGET_CAP: usize = 300;
/// Redirects followed per link before the chain is reported as unresolved.
const TRACE_MAX_HOPS: usize = 5;
/// Sitemap documents fetched per audit, including sitemap indexes and their children.
const MAX_SITEMAPS: usize = 20;

/// The audit with explicit options. Tests pass `AuditOptions::offline()` and default report options.
pub(crate) fn run_with(
    backend: &dyn FetchBackend,
    rt: &tokio::runtime::Handle,
    start: &str,
    max_pages: usize,
    options: &crate::seo_probe::AuditOptions,
    reporting: &crate::seo_report::ReportOptions,
) -> Result<JsonValue, String> {
    let audit_started = std::time::Instant::now();
    let (inputs, facts, js_status) = crawl_inputs(backend, rt, start, max_pages, options, false)?;
    let report =
        crate::seo_report::policy::apply(&inputs, seo_audit::audit(&inputs), &reporting.policy);
    let audit_ms = audit_started.elapsed().as_millis() as u64;
    let mut json = report_json(
        start, &inputs, &report, &facts, js_status, audit_ms, options,
    );
    if let JsonValue::Object(fields) = &mut json {
        fields.extend(crate::seo_report::report_fields(
            &inputs, &report, reporting,
        ));
    }
    Ok(json)
}

/// The crawl and collectors behind `run_with`, as the inputs the rule families judge. When
/// `seed_sitemap` is set, the same-host URLs the sitemaps list are queued after the start page,
/// so they are fetched too (the site audit does not do this).
fn crawl_inputs(
    backend: &dyn FetchBackend,
    rt: &tokio::runtime::Handle,
    start: &str,
    max_pages: usize,
    options: &crate::seo_probe::AuditOptions,
    seed_sitemap: bool,
) -> Result<(SiteInputs, Facts, JsonValue), String> {
    let origin = site_origin(start).ok_or("start URL has no scheme and host")?;
    let plain = FetchOptions {
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: 30000,
        ..Default::default()
    };

    let robots_txt = fetch_body(rt, backend, &plain, &format!("{origin}/robots.txt"));
    let llms_txt = fetch_body(rt, backend, &plain, &format!("{origin}/llms.txt")).is_some();
    let sitemap = load_sitemap(rt, backend, &plain, robots_txt.as_deref(), &origin);

    // Breadth-first crawl of same-host pages. `sources` records every crawled page that links
    // to each internal target, so link checks can name the pages that need fixing.
    let host = host_of(start);
    let mut pages: Vec<CrawledPage> = Vec::new();
    let mut visited: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<String> = VecDeque::from([start.to_string()]);
    if seed_sitemap {
        queue.extend(
            sitemap
                .iter()
                .flatten()
                .filter(|u| host_of(u) == host)
                .cloned(),
        );
    }
    let mut sources: BTreeMap<String, Vec<String>> = BTreeMap::new();
    while let Some(url) = queue.pop_front() {
        if pages.len() >= max_pages {
            break;
        }
        let Some(key) = normalize(&url) else {
            continue;
        };
        if !visited.insert(key) {
            continue;
        }
        let started = std::time::Instant::now();
        let mut fetch_error: Option<String> = None;
        let (status, body, headers, final_url, protocol, ttfb_ms) =
            match rt.block_on(backend.fetch_with_metadata(&url, &plain)) {
                Ok(fetched) => (
                    fetched.response.status,
                    String::from_utf8_lossy(&fetched.response.body).into_owned(),
                    fetched.response.headers,
                    fetched.effective_url.filter(|u| *u != url),
                    fetched.protocol,
                    fetched.ttfb_ms,
                ),
                Err(e) => {
                    fetch_error = Some(e);
                    (0, String::new(), Vec::new(), None, None, None)
                }
            };
        let fetch_ms = started.elapsed().as_millis() as u64;
        let analysis = if (200..300).contains(&status) {
            analyze_html(&url, &body)
        } else {
            SeoAnalysis::default()
        };
        for link in analysis.links.iter().filter(|l| l.internal) {
            let Some(target) = resolve(&url, &link.href) else {
                continue;
            };
            if host_of(&target) != host {
                continue;
            }
            sources.entry(target.clone()).or_default().push(url.clone());
            queue.push_back(target);
        }
        pages.push(CrawledPage {
            url,
            status,
            analysis,
            html: body,
            headers,
            fetch_ms,
            fetch_error,
            final_url,
            protocol,
            ttfb_ms,
        });
    }

    let mut probes = collect_probes(
        rt,
        backend,
        start,
        &origin,
        pages.first().map(|p| p.html.as_str()).unwrap_or(""),
    );
    {
        use crate::seo_probe as sp;
        let cx = sp::ProbeCx {
            rt,
            backend,
            start,
            origin: &origin,
            options,
            max_pages,
        };
        probes.net = sp::net::collect(&cx, &pages);
        probes.sitemaps = sp::sitemap::collect(&cx, robots_txt.as_deref(), &pages);
        probes.linkscan = sp::linkscan::collect(&cx, &pages);
        if options.render {
            probes.render = sp::render::collect(&cx, &pages);
            probes.layout = sp::layoutfacts::collect(&cx, &pages, &probes.render);
            let vitals = sp::vitals::collect(&cx, &pages, &probes);
            probes.vitals = vitals;
        }
    }

    // The threat list is read once here; the rules only match against it. The judge runs only
    // when the audit asked for it, and its facts are index-aligned with the pages.
    probes.threat_list = match options.threat_list.as_deref() {
        Some(path) => Some(crate::seo_rules::security::threat_list::load(path)?),
        None => None,
    };
    probes.quality = crate::seo_rules::content::quality::collect(
        &crate::seo_rules::content::quality::ChatJudge,
        &pages,
        options.llm_quality,
    );

    let mut link_targets = Vec::new();
    for (target, srcs) in sources.iter().take(LINK_TARGET_CAP) {
        let mut srcs = srcs.clone();
        srcs.sort();
        srcs.dedup();
        let (status, hops, final_url) = trace_redirects(rt, backend, target);
        link_targets.push(LinkTarget {
            url: target.clone(),
            status,
            hops,
            final_url,
            sources: srcs,
        });
    }
    let links_checked = link_targets.len();

    let (js_status, js_findings) = js_render(&pages, &probes.render, options);

    let facts = Facts {
        robots_present: robots_txt.is_some(),
        sitemap_urls: sitemap.as_ref().map(Vec::len),
        llms_txt,
        links_checked,
    };
    let inputs = SiteInputs {
        start_url: start.to_string(),
        pages,
        robots_txt,
        sitemap,
        llms_txt,
        link_targets,
        extra_findings: js_findings,
        probes,
    };
    Ok((inputs, facts, js_status))
}

impl crate::lighthouse::site::Crawl {
    /// The site audit's crawl and collectors, as the inputs the Lighthouse rebuild reads, with
    /// the findings the rule families make of them. Same crawl as `site_audit`, with
    /// `seed_sitemap` as described on `crawl_inputs`.
    pub fn collect(
        backend: &dyn FetchBackend,
        rt: &tokio::runtime::Handle,
        start: &str,
        max_pages: usize,
        options: &crate::seo_probe::AuditOptions,
        seed_sitemap: bool,
    ) -> Result<Self, String> {
        let (inputs, _facts, _js) =
            crawl_inputs(backend, rt, start, max_pages, options, seed_sitemap)?;
        let findings = seo_audit::audit(&inputs).findings;
        Ok(Self { inputs, findings })
    }
}

/// Facts about the site that are reported beside the score.
struct Facts {
    robots_present: bool,
    sitemap_urls: Option<usize>,
    llms_txt: bool,
    links_checked: usize,
}

fn fetch_body(
    rt: &tokio::runtime::Handle,
    backend: &dyn FetchBackend,
    opts: &FetchOptions,
    url: &str,
) -> Option<String> {
    let resp = rt.block_on(backend.fetch(url, opts)).ok()?;
    (200..300)
        .contains(&resp.status)
        .then(|| String::from_utf8_lossy(&resp.body).into_owned())
}

/// URLs listed by the sitemaps robots.txt names, or by `/sitemap.xml` when it names none.
/// Sitemap indexes are followed breadth-first, bounded to `MAX_SITEMAPS` documents.
fn load_sitemap(
    rt: &tokio::runtime::Handle,
    backend: &dyn FetchBackend,
    opts: &FetchOptions,
    robots_txt: Option<&str>,
    origin: &str,
) -> Option<Vec<String>> {
    let named = robots_txt
        .map(|t| Robots::parse(t).sitemaps)
        .unwrap_or_default();
    let mut queue: VecDeque<String> = if named.is_empty() {
        VecDeque::from([format!("{origin}/sitemap.xml")])
    } else {
        named.into()
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut urls: Option<Vec<String>> = None;
    while let Some(sitemap) = queue.pop_front() {
        if seen.len() >= MAX_SITEMAPS || !seen.insert(sitemap.clone()) {
            continue;
        }
        let Some(xml) = fetch_body(rt, backend, opts, &sitemap) else {
            continue;
        };
        let (page_urls, children) = crate::crawl_plan::sitemap_locs(&xml);
        urls.get_or_insert_with(Vec::new).extend(page_urls);
        queue.extend(children);
    }
    urls
}

/// Follow redirects one hop at a time so each hop is counted. Returns the final status, the
/// number of hops and the URL reached. A chain longer than `TRACE_MAX_HOPS` stops with a 3xx.
fn trace_redirects(
    rt: &tokio::runtime::Handle,
    backend: &dyn FetchBackend,
    url: &str,
) -> (u16, usize, String) {
    let opts = FetchOptions {
        follow_redirects: false,
        max_redirects: 0,
        timeout_ms: 15000,
        ..Default::default()
    };
    let mut current = url.to_string();
    let mut hops = 0usize;
    loop {
        let resp = match rt.block_on(backend.fetch(&current, &opts)) {
            Ok(resp) => resp,
            Err(_) => return (0, hops, current),
        };
        let location = resp
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("location"))
            .map(|(_, v)| v.trim().to_string());
        match location {
            Some(loc) if (300..400).contains(&resp.status) && hops < TRACE_MAX_HOPS => {
                let Some(next) = resolve(&current, &loc) else {
                    return (resp.status, hops, current);
                };
                current = next;
                hops += 1;
            }
            _ => return (resp.status, hops, current),
        }
    }
}

/// What webfold's own renderer saw, compared with the served HTML. For every page whose scripts
/// ran, the rendered document's title, description, robots directives, canonical and content are
/// compared with the static ones (`seo_audit::js_render_findings`). The status object says how many
/// pages were rendered and what limited the others, so "no finding" can be told from "not rendered".
fn js_render(
    pages: &[seo_audit::CrawledPage],
    render: &[crate::seo_probe::render::RenderFacts],
    options: &crate::seo_probe::AuditOptions,
) -> (JsonValue, Vec<Finding>) {
    if !options.render {
        return (
            status_obj("disabled", "rendering is off in the audit options"),
            Vec::new(),
        );
    }
    let mut findings = Vec::new();
    let (mut rendered_pages, mut not_rendered, mut with_errors) = (0usize, 0usize, 0usize);
    let (mut script_budget, mut request_budget) = (0usize, 0usize);
    let (mut blocked, mut navigations) = (0usize, 0usize);
    let mut unsupported: Vec<String> = Vec::new();
    for (page, facts) in pages.iter().zip(render) {
        let rendered = match (&facts.rendered, facts.ran, &facts.error) {
            (Some(rendered), true, None) => rendered,
            _ => {
                not_rendered += 1;
                continue;
            }
        };
        rendered_pages += 1;
        findings.extend(seo_audit::js_render_findings(&page.analysis, rendered));
        with_errors += usize::from(!facts.js_errors.is_empty());
        script_budget += usize::from(facts.script_budget_exhausted);
        request_budget += usize::from(facts.script_request_budget_exhausted);
        blocked += facts
            .script_requests
            .iter()
            .filter(|r| r.blocked.is_some())
            .count();
        navigations += facts.script_navigations.len();
        for feature in &facts.unsupported_features {
            if unsupported.len() < 20 && !unsupported.contains(feature) {
                unsupported.push(feature.clone());
            }
        }
    }
    let number = |n: usize| JsonValue::Number(n as f64);
    let status = JsonValue::Object(vec![
        ("status".into(), JsonValue::String("ok".into())),
        ("reason".into(), JsonValue::String(String::new())),
        ("rendered_pages".into(), number(rendered_pages)),
        ("pages_not_rendered".into(), number(not_rendered)),
        (
            "render_cap".into(),
            number(options.max_render_pages.min(pages.len())),
        ),
        ("pages_with_script_errors".into(), number(with_errors)),
        (
            "pages_script_budget_exhausted".into(),
            number(script_budget),
        ),
        (
            "pages_request_budget_exhausted".into(),
            number(request_budget),
        ),
        ("script_requests_blocked".into(), number(blocked)),
        ("script_navigations_recorded".into(), number(navigations)),
        (
            "unsupported_features".into(),
            JsonValue::Array(unsupported.into_iter().map(JsonValue::String).collect()),
        ),
    ]);
    (status, findings)
}

fn status_obj(status: &str, reason: &str) -> JsonValue {
    JsonValue::Object(vec![
        ("status".into(), JsonValue::String(status.into())),
        ("reason".into(), JsonValue::String(reason.into())),
    ])
}

fn analyze_html(url: &str, html: &str) -> SeoAnalysis {
    let blocks = to_blocks(html, url);
    let (md, _, _) = render(&blocks, None, 1);
    seo::analyze(url, url, &md, html)
}

/// `scheme://host[:port]` of an absolute URL.
fn site_origin(url: &str) -> Option<String> {
    let scheme_end = url.find("://")? + 3;
    let host_end = url[scheme_end..]
        .find('/')
        .map_or(url.len(), |i| scheme_end + i);
    Some(url[..host_end].to_string())
}

fn report_json(
    start: &str,
    inputs: &SiteInputs,
    report: &SiteReport,
    facts: &Facts,
    js: JsonValue,
    audit_ms: u64,
    options: &crate::seo_probe::AuditOptions,
) -> JsonValue {
    let num = |n: usize| JsonValue::Number(n as f64);
    let text = |s: &str| JsonValue::String(s.to_string());
    let rules = crate::seo_rules::coverage()
        .iter()
        .map(|(_, code)| *code)
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let options_json = JsonValue::Object(vec![
        ("live_network".into(), JsonValue::Bool(options.live_network)),
        ("render".into(), JsonValue::Bool(options.render)),
        ("max_render_pages".into(), num(options.max_render_pages)),
        ("max_external_links".into(), num(options.max_external_links)),
        ("max_assets".into(), num(options.max_assets)),
        ("max_sitemap_urls".into(), num(options.max_sitemap_urls)),
        ("api_probes".into(), JsonValue::Bool(options.api_probes)),
    ]);

    let total_fails = report
        .findings
        .iter()
        .filter(|f| f.penalized && f.severity == crate::seo::SignalSeverity::Fail)
        .count();
    let total_warns = report
        .findings
        .iter()
        .filter(|f| f.penalized && f.severity == crate::seo::SignalSeverity::Warn)
        .count();

    let pages: Vec<JsonValue> = report
        .pages
        .iter()
        .map(|p| {
            JsonValue::Object(vec![
                ("url".into(), text(&p.url)),
                ("status".into(), num(p.status as usize)),
                ("score".into(), num(p.score as usize)),
                ("fails".into(), num(p.fails)),
                ("warns".into(), num(p.warns)),
                ("category_scores".into(), score_map(&p.category_scores)),
            ])
        })
        .collect();

    let findings: Vec<JsonValue> = report.findings.iter().map(finding_json).collect();
    let health = crate::seo_report::health::health_report(report);
    let action_plan = crate::seo_report::health::action_plan(&health);
    let fix_estimate = crate::seo_report::health::fix_estimate(report);
    // The one checklist item that reads presence: the JSON-LD @type values of the home page.
    let home_types = home_page(inputs, start).map_or_else(Vec::new, |page| {
        crate::seo_rules::geo::scan::PageFacts::new(page).types
    });
    let launch = crate::seo_report::launch::launch_check(report, &home_types);

    let categories = JsonValue::Object(
        report
            .categories
            .iter()
            .map(|(name, (fails, warns))| {
                (
                    name.to_string(),
                    JsonValue::Object(vec![
                        ("fails".into(), num(*fails)),
                        ("warns".into(), num(*warns)),
                    ]),
                )
            })
            .collect(),
    );

    JsonValue::Object(vec![
        ("url".into(), text(start)),
        ("overall_score".into(), num(report.score as usize)),
        ("score".into(), num(report.score as usize)),
        ("pages_analyzed".into(), num(report.pages.len())),
        ("total_fails".into(), num(total_fails)),
        ("total_warns".into(), num(total_warns)),
        ("pages".into(), JsonValue::Array(pages)),
        ("findings".into(), JsonValue::Array(findings)),
        ("categories".into(), categories),
        ("category_scores".into(), score_map(&report.category_scores)),
        ("health".into(), health_json(&health)),
        ("action_plan".into(), action_plan_json(&action_plan)),
        (
            "fix_estimate".into(),
            fix_estimate
                .as_ref()
                .map_or(JsonValue::Null, fix_estimate_json),
        ),
        ("launch_check".into(), launch_json(&launch)),
        ("robots_txt".into(), JsonValue::Bool(facts.robots_present)),
        (
            "sitemap_urls".into(),
            facts.sitemap_urls.map_or(JsonValue::Null, num),
        ),
        ("llms_txt".into(), JsonValue::Bool(facts.llms_txt)),
        ("links_checked".into(), num(facts.links_checked)),
        ("js_render".into(), js),
        ("audit_ms".into(), JsonValue::Number(audit_ms as f64)),
        ("webfold_version".into(), text(env!("CARGO_PKG_VERSION"))),
        ("rules".into(), num(rules)),
        ("options".into(), options_json),
    ])
}

/// A category-score map as a JSON object: canonical id to 0..=100.
fn score_map(scores: &crate::seo_score::Scores) -> JsonValue {
    JsonValue::Object(
        scores
            .iter()
            .map(|(id, s)| (id.to_string(), JsonValue::Number(f64::from(*s))))
            .collect(),
    )
}

/// The action plan as JSON, in the shape of the source suite's envelope contract: three phases
/// by name, each listing the checks (`code`, `severity`, `hits`, `impact`), and the quick wins.
fn action_plan_json(plan: &crate::seo_report::health::ActionPlan) -> JsonValue {
    use crate::seo_report::health::PlanItem;
    let items = |list: &[PlanItem]| {
        JsonValue::Array(
            list.iter()
                .map(|i| {
                    JsonValue::Object(vec![
                        ("rule_id".into(), JsonValue::String(i.code.clone())),
                        ("severity".into(), JsonValue::String(i.severity.to_string())),
                        ("affected".into(), JsonValue::Number(i.hits as f64)),
                        ("impact".into(), JsonValue::Number(i.impact)),
                    ])
                })
                .collect(),
        )
    };
    JsonValue::Object(vec![
        (
            "phases".into(),
            JsonValue::Array(vec![
                JsonValue::Object(vec![
                    ("name".into(), JsonValue::String("this_week".into())),
                    ("items".into(), items(&plan.this_week)),
                ]),
                JsonValue::Object(vec![
                    ("name".into(), JsonValue::String("this_month".into())),
                    ("items".into(), items(&plan.this_month)),
                ]),
                JsonValue::Object(vec![
                    ("name".into(), JsonValue::String("ongoing".into())),
                    ("items".into(), items(&plan.ongoing)),
                ]),
            ]),
        ),
        ("quick_wins".into(), items(&plan.quick_wins)),
    ])
}

/// The fix estimate as JSON: the score before, the estimated score after fixing every scored
/// category, and the gain per category. Null when nothing scored was found.
fn fix_estimate_json(e: &crate::seo_report::health::FixEstimate) -> JsonValue {
    JsonValue::Object(vec![
        ("before".into(), JsonValue::Number(f64::from(e.before))),
        ("after".into(), JsonValue::Number(f64::from(e.after))),
        (
            "breakdown".into(),
            JsonValue::Array(
                e.breakdown
                    .iter()
                    .map(|(category, gain)| {
                        JsonValue::Object(vec![
                            ("category".into(), JsonValue::String(category.to_string())),
                            ("gain".into(), JsonValue::Number(*gain)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// The page the audit started from: the one whose address is the start address, or failing that
/// the first page the crawl recorded.
fn home_page<'a>(inputs: &'a SiteInputs, start: &str) -> Option<&'a crate::seo_audit::CrawledPage> {
    let key = |url: &str| crate::crawl_plan::normalize(url);
    inputs
        .pages
        .iter()
        .find(|p| p.final_url.is_none() && key(&p.url) == key(start))
        .or_else(|| inputs.pages.first())
}

/// The pre-launch checklist as JSON: the automatic items with the audit's verdict and the codes
/// that failed each, the manual items with their owner, and the blocking items that are open.
fn launch_json(l: &crate::seo_report::launch::LaunchReport) -> JsonValue {
    use crate::seo_report::launch::{AutoItem, ManualItem};
    let text = |s: &str| JsonValue::String(s.to_string());
    let item = |i: &AutoItem| {
        JsonValue::Object(vec![
            ("id".into(), text(i.id)),
            ("title".into(), text(i.title)),
            ("owner".into(), text(i.owner)),
            ("weight".into(), text(i.weight.name())),
            ("verdict".into(), text(i.verdict.name())),
            (
                "codes".into(),
                JsonValue::Array(i.verdict.codes().iter().map(|c| text(c)).collect()),
            ),
        ])
    };
    let manual = |i: &ManualItem| {
        JsonValue::Object(vec![
            ("id".into(), text(i.id)),
            ("title".into(), text(i.title)),
            ("owner".into(), text(i.owner)),
            ("weight".into(), text(i.weight.name())),
        ])
    };
    JsonValue::Object(vec![
        (
            "auto".into(),
            JsonValue::Array(l.auto.iter().map(item).collect()),
        ),
        (
            "manual".into(),
            JsonValue::Array(l.manual.iter().map(manual).collect()),
        ),
        (
            "blocking_open".into(),
            JsonValue::Array(l.blocking.iter().map(|id| text(id)).collect()),
        ),
    ])
}

/// The health view as JSON, keyed as the source suite's `health_score.py --json` contract
/// where the two agree (`main_score`, `band`, `warn_score`, `info_score`, `composite_score`,
/// `category_scores`, `urls_total`, `urls_clean`, `urls_refused`, `unmapped`,
/// `coverage_note`). A pillar lists only the checks that hit; `opportunities` is a count of
/// the mapped checks that did not, which with some 750 codes is the useful size.
fn health_json(h: &crate::seo_report::health::HealthReport) -> JsonValue {
    use crate::seo_report::health::{CheckHit, Pillar};
    let number = |n: f64| JsonValue::Number(n);
    let count = |n: usize| JsonValue::Number(n as f64);
    let text = |s: &str| JsonValue::String(s.to_string());
    let check = |c: &CheckHit| {
        JsonValue::Object(vec![
            ("code".into(), text(&c.code)),
            ("hits".into(), count(c.hits)),
            ("severity".into(), text(c.severity)),
            ("impact".into(), number(c.impact)),
        ])
    };
    let option = |v: Option<f64>| v.map(number).unwrap_or(JsonValue::Null);
    let pillar = |p: &Pillar| {
        JsonValue::Object(vec![
            ("score".into(), option(p.score)),
            ("weight".into(), number(p.weight)),
            (
                "subgroups".into(),
                JsonValue::Object(
                    p.subgroups
                        .iter()
                        .filter(|s| s.checks.iter().any(|c| c.hits > 0))
                        .map(|s| {
                            (
                                s.id.to_string(),
                                JsonValue::Array(
                                    s.checks.iter().filter(|c| c.hits > 0).map(check).collect(),
                                ),
                            )
                        })
                        .collect(),
                ),
            ),
        ])
    };
    JsonValue::Object(vec![
        ("main_score".into(), number(h.main_score)),
        ("band".into(), text(h.band)),
        ("warn_score".into(), number(h.warn_score)),
        ("info_score".into(), number(h.info_score)),
        ("composite_score".into(), option(h.composite)),
        ("urls_total".into(), count(h.urls_total)),
        ("urls_clean".into(), count(h.urls_clean)),
        ("urls_refused".into(), count(h.urls_refused)),
        (
            "category_scores".into(),
            JsonValue::Object(
                h.pillars
                    .iter()
                    .map(|p| (p.id.to_string(), pillar(p)))
                    .collect(),
            ),
        ),
        (
            "act_now".into(),
            JsonValue::Array(h.act_now.iter().map(check).collect()),
        ),
        ("opportunities".into(), count(h.opportunities.len())),
        (
            "unmapped".into(),
            JsonValue::Array(h.unmapped_codes.iter().map(|c| text(c)).collect()),
        ),
        ("coverage_note".into(), text(h.coverage_note)),
    ])
}

fn finding_json(f: &Finding) -> JsonValue {
    let severity = match f.severity {
        // A rule finding with this severity is an observation: reported, never scored.
        crate::seo::SignalSeverity::Pass => "Info",
        crate::seo::SignalSeverity::Warn => "Warn",
        crate::seo::SignalSeverity::Fail => "Fail",
    };
    JsonValue::Object(
        vec![
            ("category".into(), JsonValue::String(f.category.into())),
            ("code".into(), JsonValue::String(f.code.into())),
            ("severity".into(), JsonValue::String(severity.into())),
            ("message".into(), JsonValue::String(f.message.clone())),
            (
                "url".into(),
                f.url
                    .as_ref()
                    .map_or(JsonValue::Null, |u| JsonValue::String(u.clone())),
            ),
            ("penalized".into(), JsonValue::Bool(f.penalized)),
        ]
        .into_iter()
        .chain((!f.also.is_empty()).then(|| {
            (
                "also".into(),
                JsonValue::Array(
                    f.also
                        .iter()
                        .map(|c| JsonValue::String((*c).into()))
                        .collect(),
                ),
            )
        }))
        .collect(),
    )
}

/// Largest body kept from one probe response.
const PROBE_BODY_CAP: usize = 64 * 1024;
/// Subresources of the start page that are probed.
const ASSET_CAP: usize = 60;
/// Paths that should never be public on a site.
const EXPOSED_PATHS: [&str; 8] = [
    "/.git/HEAD",
    "/.env",
    "/.DS_Store",
    "/.htaccess",
    "/wp-admin/",
    "/phpinfo.php",
    "/server-status",
    "/config.json",
];

/// One probe request. `None` when the request fails outright.
fn probe(
    rt: &tokio::runtime::Handle,
    backend: &dyn FetchBackend,
    url: &str,
    follow: bool,
    extra_headers: Option<Vec<(String, String)>>,
) -> Option<crate::seo_rules::Probe> {
    let opts = FetchOptions {
        follow_redirects: follow,
        max_redirects: if follow { 10 } else { 0 },
        timeout_ms: 15000,
        extra_headers,
        ..Default::default()
    };
    let resp = rt.block_on(backend.fetch(url, &opts)).ok()?;
    let mut body = String::from_utf8_lossy(&resp.body).into_owned();
    if body.len() > PROBE_BODY_CAP {
        let cut = (0..=PROBE_BODY_CAP)
            .rev()
            .find(|&i| body.is_char_boundary(i))
            .unwrap_or(0);
        body.truncate(cut);
    }
    Some(crate::seo_rules::Probe {
        url: url.to_string(),
        status: resp.status,
        headers: resp.headers,
        body,
    })
}

/// Every request made beyond the crawl. See `seo_rules::Probes` for what each field means.
fn collect_probes(
    rt: &tokio::runtime::Handle,
    backend: &dyn FetchBackend,
    start: &str,
    origin: &str,
    start_html: &str,
) -> crate::seo_rules::Probes {
    use crate::seo_rules::{AssetProbe, Probes};
    let mut p = Probes {
        robots: probe(rt, backend, &format!("{origin}/robots.txt"), true, None),
        llms_txt: probe(rt, backend, &format!("{origin}/llms.txt"), true, None),
        agents_md: probe(rt, backend, &format!("{origin}/agents.md"), true, None),
        security_txt: probe(
            rt,
            backend,
            &format!("{origin}/.well-known/security.txt"),
            true,
            None,
        ),
        favicon: probe(rt, backend, &format!("{origin}/favicon.ico"), true, None),
        not_found: probe(
            rt,
            backend,
            &format!("{origin}/webfold-audit-probe-404"),
            true,
            None,
        ),
        ..Default::default()
    };

    if let Some(host) = origin.strip_prefix("https://") {
        p.http_root = probe(rt, backend, &format!("http://{host}/"), false, None);
    }
    if let Some(scheme_end) = origin.find("://") {
        let (scheme, host) = (&origin[..scheme_end], &origin[scheme_end + 3..]);
        let other = match host.strip_prefix("www.") {
            Some(bare) => bare.to_string(),
            None => format!("www.{host}"),
        };
        p.www_variant = probe(rt, backend, &format!("{scheme}://{other}/"), false, None);
    }
    let toggled = match start.strip_suffix('/') {
        Some(trimmed) => trimmed.to_string(),
        None => format!("{start}/"),
    };
    p.trailing_slash = probe(rt, backend, &toggled, false, None);
    p.markdown = probe(
        rt,
        backend,
        start,
        true,
        Some(vec![("Accept".to_string(), "text/markdown".to_string())]),
    );

    p.exposed = EXPOSED_PATHS
        .iter()
        .filter_map(|path| probe(rt, backend, &format!("{origin}{path}"), false, None))
        .collect();

    p.assets = subresources(start_html, start)
        .into_iter()
        .take(ASSET_CAP)
        .filter_map(|(kind, url)| {
            probe(rt, backend, &url, true, None).map(|probe| AssetProbe { kind, probe })
        })
        .collect();
    p
}

/// Images, scripts, stylesheets and icons referenced by the HTML, resolved against `base`.
fn subresources(html: &str, base: &str) -> Vec<(crate::seo_rules::AssetKind, String)> {
    use crate::seo::attr_in;
    use crate::seo_rules::AssetKind;
    let lower = html.to_ascii_lowercase();
    let mut out: Vec<(AssetKind, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut from = 0usize;
    while let Some(idx) = lower[from..].find('<') {
        let start = from + idx;
        let Some(end) = lower[start..].find('>') else {
            break;
        };
        let tag = &html[start..start + end + 1];
        let t = tag.to_ascii_lowercase();
        let rel = attr_in(tag, "rel")
            .map(|r| r.to_ascii_lowercase())
            .unwrap_or_default();
        let found = if t.starts_with("<img") {
            Some((AssetKind::Image, "src"))
        } else if t.starts_with("<script") {
            Some((AssetKind::Script, "src"))
        } else if t.starts_with("<link") && rel.contains("stylesheet") {
            Some((AssetKind::Stylesheet, "href"))
        } else if t.starts_with("<link") && rel.contains("icon") {
            Some((AssetKind::Icon, "href"))
        } else {
            None
        };
        if let Some((kind, attr)) = found {
            if let Some(value) = attr_in(tag, attr) {
                if !value.is_empty() && !value.starts_with("data:") {
                    if let Some(url) = resolve(base, &value) {
                        if seen.insert(url.clone()) {
                            out.push((kind, url));
                        }
                    }
                }
            }
        }
        from = start + end + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::FetchResponse;
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::Pin;

    /// A site served from memory. Redirects are followed only when the caller asks for them,
    /// as the real backend does, so the trace code sees the hops it has to count.
    struct MockSite {
        routes: HashMap<&'static str, (u16, Vec<(&'static str, &'static str)>, &'static str)>,
    }

    impl MockSite {
        fn lookup(&self, url: &str) -> FetchResponse {
            match self.routes.get(url) {
                Some((status, headers, body)) => FetchResponse {
                    status: *status,
                    headers: headers
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect(),
                    body: body.as_bytes().to_vec(),
                },
                None => FetchResponse {
                    status: 404,
                    headers: Vec::new(),
                    body: Vec::new(),
                },
            }
        }
    }

    impl FetchBackend for MockSite {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            options: &'a FetchOptions,
        ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
            Box::pin(async move {
                let mut current = url.to_string();
                for _ in 0..=10 {
                    let resp = self.lookup(&current);
                    let location = resp
                        .headers
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case("location"))
                        .map(|(_, v)| v.clone());
                    match location {
                        Some(loc)
                            if options.follow_redirects && (300..400).contains(&resp.status) =>
                        {
                            current = resolve(&current, &loc).unwrap_or(loc);
                        }
                        _ => return Ok(resp),
                    }
                }
                Err("too many redirects".to_string())
            })
        }
    }

    const HOME: &str = r#"<html lang="en"><head>
        <title>Home page for the mock site, a reasonable length</title>
        <meta name="description" content="A description long enough to pass the length checks for the mock home page, and then some more words to reach the band.">
        <link rel="canonical" href="https://ex.test/">
        <meta property="og:title" content="Home">
        <meta property="og:description" content="Home description">
        <meta property="og:image" content="https://ex.test/i.png">
        <meta name="twitter:card" content="summary">
        <link rel="icon" href="/favicon.ico">
        </head><body><h1>Home</h1>
        <a href="/a">A</a><a href="/old">Old</a><a href="/chain">Chain</a><a href="/gone">Gone</a>
        </body></html>"#;

    fn site() -> MockSite {
        let mut routes = HashMap::new();
        routes.insert("https://ex.test/", (200, vec![], HOME));
        routes.insert(
            "https://ex.test/robots.txt",
            (
                200,
                vec![],
                "User-agent: *\nAllow: /\nSitemap: https://ex.test/sitemap.xml\n",
            ),
        );
        routes.insert(
            "https://ex.test/sitemap.xml",
            (
                200,
                vec![],
                "<urlset><url><loc>https://ex.test/</loc></url><url><loc>https://ex.test/a</loc></url><url><loc>https://ex.test/lost</loc></url></urlset>",
            ),
        );
        routes.insert(
            "https://ex.test/a",
            (200, vec![], "<html lang=\"en\"><head><title>Page A, with a title of sensible length</title></head><body><h1>A</h1><a href=\"/\">home</a></body></html>"),
        );
        routes.insert(
            "https://ex.test/new",
            (200, vec![], "<html><body><h1>New</h1></body></html>"),
        );
        routes.insert("https://ex.test/old", (301, vec![("Location", "/new")], ""));
        routes.insert(
            "https://ex.test/chain",
            (301, vec![("Location", "/old")], ""),
        );
        MockSite { routes }
    }

    fn finding_codes(result: &JsonValue) -> Vec<String> {
        match result.get("findings") {
            Some(JsonValue::Array(items)) => items
                .iter()
                .filter_map(|f| match f.get("code") {
                    Some(JsonValue::String(c)) => Some(c.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// No two findings on one URL report the same check: after folding, a group keeps one finding
    /// per URL, and every folded code is listed in `also` of the kept finding.
    #[test]
    fn no_two_findings_on_one_url_share_an_alias_group() {
        let mock = site();
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let handle = runtime.handle().clone();
        let result = run_with(
            &mock,
            &handle,
            "https://ex.test/",
            50,
            &crate::seo_probe::AuditOptions::offline(),
            &crate::seo_report::ReportOptions::default(),
        )
        .expect("audit runs");
        let Some(JsonValue::Array(items)) = result.get("findings") else {
            panic!("no findings array");
        };
        let groups = crate::seo_rules::alias_groups();
        let group_of = |code: &str| {
            groups
                .iter()
                .position(|(p, a)| *p == code || a.contains(&code))
        };
        let text = |f: &JsonValue, key: &str| match f.get(key) {
            Some(JsonValue::String(v)) => v.clone(),
            _ => String::new(),
        };
        let mut seen: std::collections::HashSet<(String, usize)> = std::collections::HashSet::new();
        for f in items {
            let url = text(f, "url");
            let code = text(f, "code");
            let mut members = vec![code.clone()];
            if let Some(JsonValue::Array(also)) = f.get("also") {
                for c in also {
                    if let JsonValue::String(c) = c {
                        members.push(c.clone());
                    }
                }
            }
            // A finding and its own aliases are one group: count each group once per finding.
            let mut own: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
            own.extend(members.iter().filter_map(|m| group_of(m)));
            for g in own {
                assert!(
                    seen.insert((url.clone(), g)),
                    "two findings on {url} report alias group {g}"
                );
            }
        }
    }

    /// A page whose script adds `noindex`, changes the canonical and the title, and inserts the
    /// article text: the audit must report each change, because only webfold's own renderer can see
    /// them. This is the end-to-end guard for the `JS_*` codes.
    #[test]
    fn changes_made_by_page_script_are_reported() {
        let mut routes: HashMap<
            &'static str,
            (u16, Vec<(&'static str, &'static str)>, &'static str),
        > = HashMap::new();
        routes.insert(
            "https://ex.test/",
            (
                200,
                vec![("content-type", "text/html; charset=utf-8")],
                "<!doctype html><html lang=\"en\"><head><title>Static title for the page</title>\
                 <meta name=\"description\" content=\"A static description of the page.\">\
                 <link rel=\"canonical\" href=\"https://ex.test/\"></head>\
                 <body><h1>Guide</h1><article id=\"a\"></article>\
                 <script>\
                 document.title = 'Title set by script';\
                 var m = document.createElement('meta'); m.setAttribute('name', 'robots');\
                 m.setAttribute('content', 'noindex'); document.head.appendChild(m);\
                 document.querySelector('link[rel=canonical]').setAttribute('href', 'https://ex.test/other');\
                 var p = document.createElement('p');\
                 p.textContent = 'This paragraph exists only after the script has run, and it is long enough to count as the main content of the page for the comparison between the served and the rendered document.';\
                 document.getElementById('a').appendChild(p);\
                 </script></body></html>",
            ),
        );
        let mock = MockSite { routes };
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let handle = runtime.handle().clone();
        let result = run_with(
            &mock,
            &handle,
            "https://ex.test/",
            5,
            &crate::seo_probe::AuditOptions::offline(),
            &crate::seo_report::ReportOptions::default(),
        )
        .expect("audit runs");
        let codes: Vec<String> = match result.get("findings") {
            Some(JsonValue::Array(items)) => items
                .iter()
                .filter_map(|f| match f.get("code") {
                    Some(JsonValue::String(code)) => Some(code.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        for wanted in [
            "JS_NOINDEX_ADDED",
            "JS_CANONICAL_CHANGED",
            "JS_TITLE_CHANGED",
        ] {
            assert!(
                codes.iter().any(|c| c == wanted),
                "{wanted} missing from {codes:?}"
            );
        }
        match result.get("js_render") {
            Some(js) => {
                assert!(matches!(js.get("status"), Some(JsonValue::String(s)) if s == "ok"));
                assert!(
                    matches!(js.get("rendered_pages"), Some(JsonValue::Number(n)) if *n == 1.0)
                );
            }
            None => panic!("the report has no js_render field"),
        }
    }

    /// Prints the three-page mock site's scores. Run with `--nocapture` to read them.
    #[test]
    fn three_page_fixture_scores_are_printed() {
        let mock = site();
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let handle = runtime.handle().clone();
        let result = run_with(
            &mock,
            &handle,
            "https://ex.test/",
            50,
            &crate::seo_probe::AuditOptions::offline(),
            &crate::seo_report::ReportOptions::default(),
        )
        .expect("audit runs");
        let mut cats: Vec<(String, f64)> = match result.get("category_scores") {
            Some(JsonValue::Object(items)) => items
                .iter()
                .filter_map(|(k, v)| match v {
                    JsonValue::Number(n) => Some((k.clone(), *n)),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        cats.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let overall = match result.get("overall_score") {
            Some(JsonValue::Number(n)) => *n,
            _ => f64::NAN,
        };
        println!("FIXTURE overall_score={overall}");
        for (name, score) in cats.iter().take(3) {
            println!("FIXTURE lowest {name}={score}");
        }
        assert!(overall.is_finite() && overall > 0.0);
    }

    #[test]
    fn audits_a_whole_site_through_the_backend() {
        let mock = site();
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let handle = runtime.handle().clone();
        let result = run_with(
            &mock,
            &handle,
            "https://ex.test/",
            50,
            &crate::seo_probe::AuditOptions::offline(),
            &crate::seo_report::ReportOptions::default(),
        )
        .expect("audit runs");

        assert!(matches!(
            result.get("robots_txt"),
            Some(JsonValue::Bool(true))
        ));
        assert!(matches!(result.get("sitemap_urls"), Some(JsonValue::Number(n)) if *n == 3.0));
        assert!(matches!(
            result.get("llms_txt"),
            Some(JsonValue::Bool(false))
        ));
        assert!(matches!(result.get("pages_analyzed"), Some(JsonValue::Number(n)) if *n == 5.0));

        let codes = finding_codes(&result);
        for expected in [
            "AI_LLMS_TXT_MISSING",
            "SITEMAP_ORPHANS",
            "LINK_BROKEN",
            "LINK_REDIRECT_CHAIN",
            "PAGE_HTTP_ERROR",
        ] {
            assert!(
                codes.iter().any(|c| c == expected),
                "missing {expected}: {codes:?}"
            );
        }
        assert!(
            !codes.iter().any(|c| c == "AI_CRAWLER_BLOCKED"),
            "{codes:?}"
        );
        assert!(
            !codes.iter().any(|c| c == "ROBOTS_BLOCKS_SITE"),
            "{codes:?}"
        );
        assert!(matches!(
            result.get("js_render"),
            Some(JsonValue::Object(_))
        ));
        assert!(
            matches!(result.get("score"), Some(JsonValue::Number(n)) if *n >= 0.0 && *n <= 100.0)
        );
    }

    #[test]
    fn a_missing_robots_and_sitemap_are_reported_not_fatal() {
        let mut mock = site();
        mock.routes.remove("https://ex.test/robots.txt");
        mock.routes.remove("https://ex.test/sitemap.xml");
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let handle = runtime.handle().clone();
        let result = run_with(
            &mock,
            &handle,
            "https://ex.test/",
            50,
            &crate::seo_probe::AuditOptions::offline(),
            &crate::seo_report::ReportOptions::default(),
        )
        .expect("audit runs");
        let codes = finding_codes(&result);
        assert!(codes.iter().any(|c| c == "ROBOTS_MISSING"), "{codes:?}");
        assert!(codes.iter().any(|c| c == "SITEMAP_MISSING"), "{codes:?}");
        assert!(matches!(result.get("sitemap_urls"), Some(JsonValue::Null)));
    }
}
