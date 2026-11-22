//! The `site_audit` tool: fetch a site, then hand the fetched facts to `crate::seo_audit`.
//!
//! This file owns the network. Every judgement lives in `crate::seo_audit`.

use super::*;
use crate::crawl_plan::{host_of, normalize, resolve, Robots};
use crate::fetch::{FetchBackend, FetchOptions};
use crate::seo::SeoAnalysis;
use crate::seo_audit::{self, CrawledPage, Finding, LinkTarget, SiteInputs, SiteReport};
use std::collections::{BTreeMap, HashSet, VecDeque};

/// Internal link targets traced per audit. Targets beyond this are not checked.
const LINK_TARGET_CAP: usize = 300;
/// Redirects followed per link before the chain is reported as unresolved.
const TRACE_MAX_HOPS: usize = 5;
/// Sitemap documents fetched per audit, including sitemap indexes and their children.
const MAX_SITEMAPS: usize = 20;

pub(super) fn run(
    backend: &dyn FetchBackend,
    rt: &tokio::runtime::Handle,
    start: &str,
    max_pages: usize,
) -> Result<JsonValue, String> {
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
        let (status, body) = match rt.block_on(backend.fetch(&url, &plain)) {
            Ok(resp) => (
                resp.status,
                String::from_utf8_lossy(&resp.body).into_owned(),
            ),
            Err(_) => (0, String::new()),
        };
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
        });
    }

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

    let start_analysis = pages
        .first()
        .filter(|p| (200..300).contains(&p.status))
        .map(|p| p.analysis.clone());
    let (js_status, js_findings) = js_render(rt, start, start_analysis.as_ref());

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
    };
    let report = seo_audit::audit(&inputs);
    Ok(report_json(start, &report, &facts, js_status))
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

/// Rendered-DOM comparison through the configured browser endpoint. Without one, the check is
/// reported as unavailable instead of silently skipped.
fn js_render(
    rt: &tokio::runtime::Handle,
    url: &str,
    static_page: Option<&SeoAnalysis>,
) -> (JsonValue, Vec<Finding>) {
    let endpoint = std::env::var(crate::acquisition::browser::ENDPOINT_ENV).unwrap_or_default();
    if endpoint.trim().is_empty() {
        return (
            status_obj(
                "unavailable",
                "no browser endpoint configured (set WEBFOLD_BROWSER_CDP_URL)",
            ),
            Vec::new(),
        );
    }
    let Some(static_page) = static_page else {
        return (
            status_obj("skipped", "the start page did not return 2xx"),
            Vec::new(),
        );
    };
    let opts = crate::acquisition::browser::BrowserOptions::default();
    match rt.block_on(crate::acquisition::browser::acquire(url, &opts)) {
        Ok(snapshot) => {
            let rendered = analyze_html(url, &snapshot.html);
            (
                status_obj("ok", ""),
                seo_audit::js_render_findings(static_page, &rendered),
            )
        }
        Err(reason) => (status_obj("error", &reason), Vec::new()),
    }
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

fn report_json(start: &str, report: &SiteReport, facts: &Facts, js: JsonValue) -> JsonValue {
    let num = |n: usize| JsonValue::Number(n as f64);
    let text = |s: &str| JsonValue::String(s.to_string());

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
            ])
        })
        .collect();

    let findings: Vec<JsonValue> = report.findings.iter().map(finding_json).collect();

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
        ("robots_txt".into(), JsonValue::Bool(facts.robots_present)),
        (
            "sitemap_urls".into(),
            facts.sitemap_urls.map_or(JsonValue::Null, num),
        ),
        ("llms_txt".into(), JsonValue::Bool(facts.llms_txt)),
        ("links_checked".into(), num(facts.links_checked)),
        ("js_render".into(), js),
    ])
}

fn finding_json(f: &Finding) -> JsonValue {
    let severity = match f.severity {
        crate::seo::SignalSeverity::Pass => "Pass",
        crate::seo::SignalSeverity::Warn => "Warn",
        crate::seo::SignalSeverity::Fail => "Fail",
    };
    JsonValue::Object(vec![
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
    ])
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

    #[test]
    fn audits_a_whole_site_through_the_backend() {
        let mock = site();
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let handle = runtime.handle().clone();
        let result = run(&mock, &handle, "https://ex.test/", 50).expect("audit runs");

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
        let result = run(&mock, &handle, "https://ex.test/", 50).expect("audit runs");
        let codes = finding_codes(&result);
        assert!(codes.iter().any(|c| c == "ROBOTS_MISSING"), "{codes:?}");
        assert!(codes.iter().any(|c| c == "SITEMAP_MISSING"), "{codes:?}");
        assert!(matches!(result.get("sitemap_urls"), Some(JsonValue::Null)));
    }
}
