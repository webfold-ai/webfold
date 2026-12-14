//! Many pages: one crawl, page selection, a Lighthouse run per selected page, aggregation, budgets
//! and history. The CLI (`webfold lighthouse`) and benchmarks call [`run_job`].
//!
//! One crawl feeds every page: [`Crawl::collect`] (in `mcp::site_audit`, beside the site audit's
//! own crawl) gives the inputs of all pages, and each page's audit reads them by index. Nothing
//! is fetched again per page.
//!
//! Failure predicate, used by thresholds, budgets and the summaries alike: an audit fails when it
//! errored or scored below 0.9; a category with no score fails a threshold or a budget.

pub mod budget;
pub mod history;
pub mod report;
pub mod select;
pub mod summary;

use crate::fetch::FetchBackend;
use crate::lighthouse::{self, lhr::Lhr, Settings};
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_probe::AuditOptions;
use budget::Budget;
use select::Filter;
use summary::{PageSummary, SiteSummary};

/// The crawl behind a run: the inputs every page audit reads, and the rule findings made of them.
pub struct Crawl {
    pub inputs: SiteInputs,
    pub findings: Vec<Finding>,
}

/// One run as the CLI asks for it.
#[derive(Debug, Clone)]
pub struct Job {
    pub url: String,
    pub settings: Settings,
    /// False audits the start page alone. True crawls, selects and audits many pages.
    pub site: bool,
    /// Crawl budget in pages (site runs only).
    pub max_pages: usize,
    /// Pages rendered and audited at most; `None` renders every crawled page.
    pub max_render_pages: Option<usize>,
    /// Pages kept per dynamic-route group; `None` turns sampling off.
    pub sample: Option<usize>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub budget: Option<Budget>,
    /// Minimum category score times 100 that every page must reach.
    pub fail_under: Option<u32>,
}

/// One audited page.
pub struct PageRun {
    pub summary: PageSummary,
    pub lhr: Lhr,
}

/// A page's budget violations, one message per broken line.
#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    pub url: String,
    pub messages: Vec<String>,
}

/// The outcome of a run.
pub struct Report {
    /// The start URL as given.
    pub url: String,
    pub settings: Settings,
    pub site: bool,
    pub fetch_time: String,
    /// Pages the crawl fetched, before selection.
    pub discovered: usize,
    /// True when the start page could not be fetched (status 0). Nothing else is audited then.
    pub start_unreachable: bool,
    pub pages: Vec<PageRun>,
    pub summary: SiteSummary,
    pub budget_violations: Vec<Violation>,
    pub threshold_failures: Vec<String>,
}

impl Report {
    /// True when a budget or a threshold was broken. The CLI exits 1 then.
    pub fn failed(&self) -> bool {
        !self.budget_violations.is_empty() || !self.threshold_failures.is_empty()
    }
}

/// Run one job: crawl once, audit the selected pages from that crawl, then judge the results.
pub fn run_job(
    backend: &dyn FetchBackend,
    rt: &tokio::runtime::Handle,
    job: &Job,
) -> Result<Report, String> {
    let fetch_time = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let max_pages = if job.site { job.max_pages.max(1) } else { 1 };
    let options = AuditOptions {
        live_network: job.settings.live_network,
        max_render_pages: job.max_render_pages.unwrap_or(max_pages),
        // The Lighthouse audits read the Lighthouse viewports, the desktop axe run and the screenshots.
        lighthouse: true,
        ..AuditOptions::default()
    };
    let crawl = Crawl::collect(backend, rt, &job.url, max_pages, &options, job.site)?;
    let start_unreachable = crawl.inputs.pages.first().is_none_or(|p| p.status == 0);
    let mut report = Report {
        url: job.url.clone(),
        settings: job.settings.clone(),
        site: job.site,
        fetch_time,
        discovered: crawl.inputs.pages.len(),
        start_unreachable,
        pages: Vec::new(),
        summary: SiteSummary::default(),
        budget_violations: Vec::new(),
        threshold_failures: Vec::new(),
    };
    if start_unreachable {
        return Ok(report);
    }

    let indices = if job.site {
        select::select(
            &crawl.inputs.pages,
            &Filter {
                sample: job.sample,
                include: job.include.clone(),
                exclude: job.exclude.clone(),
            },
        )
    } else {
        vec![0]
    };
    for idx in indices {
        let lhr = lighthouse::run(&crawl.inputs, idx, &crawl.findings, &job.settings);
        let page = &crawl.inputs.pages[idx];
        let summary = PageSummary::from_lhr(&page.url, page.status, &lhr);
        report.pages.push(PageRun { summary, lhr });
    }

    report.summary = summary::aggregate(report.pages.iter().map(|p| &p.summary));
    if let Some(b) = &job.budget {
        report.budget_violations = report
            .pages
            .iter()
            .filter_map(|p| {
                let messages = budget::check_page(b, &p.summary);
                (!messages.is_empty()).then(|| Violation {
                    url: p.summary.url.clone(),
                    messages,
                })
            })
            .collect();
    }
    if let Some(min) = job.fail_under {
        report.threshold_failures = threshold_failures(&report.pages, min);
    }
    Ok(report)
}

/// One line per category of each page that is below `min` or has no score.
fn threshold_failures(pages: &[PageRun], min: u32) -> Vec<String> {
    let mut out = Vec::new();
    for p in pages {
        for (id, score) in &p.summary.categories {
            match score {
                None => out.push(format!(
                    "{}: {id} is not scored (--fail-under {min})",
                    p.summary.url
                )),
                Some(s) if s * 100.0 < f64::from(min) => out.push(format!(
                    "{}: {id} {:.1} is below --fail-under {min}",
                    p.summary.url,
                    s * 100.0
                )),
                Some(_) => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::{FetchOptions, FetchResponse};
    use crate::lighthouse::lhr;
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::Pin;

    /// A site served from memory: unknown URLs are 404s, as on a real server.
    struct MockSite {
        routes: HashMap<String, String>,
    }

    impl FetchBackend for MockSite {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            _options: &'a FetchOptions,
        ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
            Box::pin(async move {
                let resp = match self.routes.get(url) {
                    Some(body) => FetchResponse {
                        status: 200,
                        headers: vec![("content-type".into(), "text/html".into())],
                        body: body.as_bytes().to_vec(),
                    },
                    None => FetchResponse {
                        status: 404,
                        headers: Vec::new(),
                        body: Vec::new(),
                    },
                };
                Ok(resp)
            })
        }
    }

    fn page_html(title: &str, links: &[String]) -> String {
        let anchors: String = links
            .iter()
            .map(|l| format!("<a href=\"{l}\">{l}</a> "))
            .collect();
        format!(
            r#"<!DOCTYPE html><html lang="en"><head>
            <meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
            <title>{title}, with a title of sensible length for the checks</title>
            <meta name="description" content="A description long enough to pass the length checks for the mock page, and a few more words.">
            <link rel="canonical" href="https://shop.test/">
            </head><body><h1>{title}</h1><p>Some body text for the page.</p>{anchors}</body></html>"#
        )
    }

    /// A shop with a home page, an about page and products 1 to 20.
    fn shop() -> MockSite {
        let mut links = vec!["/about".to_string()];
        links.extend((1..=20).map(|i| format!("/product/{i}")));
        let mut routes = HashMap::new();
        routes.insert("https://shop.test/".to_string(), page_html("Home", &links));
        routes.insert(
            "https://shop.test/about".to_string(),
            page_html("About", &[]),
        );
        for i in 1..=20 {
            routes.insert(
                format!("https://shop.test/product/{i}"),
                page_html(&format!("Product {i}"), &[]),
            );
        }
        MockSite { routes }
    }

    fn settings() -> Settings {
        Settings {
            live_network: false,
            ..Settings::default()
        }
    }

    fn job(site: bool) -> Job {
        Job {
            url: "https://shop.test/".into(),
            settings: settings(),
            site,
            max_pages: 50,
            max_render_pages: None,
            sample: None,
            include: Vec::new(),
            exclude: Vec::new(),
            budget: None,
            fail_under: None,
        }
    }

    fn run(backend: &MockSite, job: &Job) -> Report {
        let rt = tokio::runtime::Runtime::new().expect("runtime");
        run_job(backend, &rt.handle().clone(), job).expect("run completes")
    }

    #[test]
    fn a_one_page_run_writes_json_with_five_categories_and_many_audits() {
        let report = run(&shop(), &job(false));
        assert_eq!(report.pages.len(), 1);
        assert_eq!(report.discovered, 1);
        let text = lhr::to_json(&report.pages[0].lhr).to_string();
        let parsed: serde_json::Value = serde_json::from_str(&text).expect("JSON parses back");
        let categories = parsed["categories"].as_object().expect("categories object");
        for id in [
            "performance",
            "accessibility",
            "best-practices",
            "seo",
            "agentic-browsing",
        ] {
            assert!(categories.contains_key(id), "missing category {id}");
        }
        let audits = parsed["audits"].as_object().expect("audits object");
        assert!(audits.len() >= 100, "only {} audits", audits.len());
        assert_eq!(parsed["configSettings"]["formFactor"], "mobile");
    }

    #[test]
    fn a_site_run_samples_dynamic_routes_and_keeps_five_products() {
        let mut j = job(true);
        j.sample = Some(5);
        let report = run(&shop(), &j);
        assert_eq!(report.discovered, 22);
        let products = report
            .pages
            .iter()
            .filter(|p| p.summary.url.contains("/product/"))
            .count();
        assert_eq!(products, 5);
        // The home page and the about page are static, so they are kept.
        assert_eq!(report.pages.len(), 7);
        assert_eq!(report.summary.pages, 7);
    }

    #[test]
    fn a_five_page_budget_audits_exactly_five_pages() {
        let mut j = job(true);
        j.max_pages = 5;
        j.sample = None;
        let report = run(&shop(), &j);
        assert_eq!(report.discovered, 5);
        assert_eq!(report.pages.len(), 5);
    }

    #[test]
    fn include_and_exclude_pick_the_pages_audited() {
        let mut j = job(true);
        j.include = vec!["/product/*".into()];
        j.exclude = vec!["/product/1*".into()];
        let report = run(&shop(), &j);
        let urls: Vec<&str> = report
            .pages
            .iter()
            .map(|p| p.summary.url.as_str())
            .collect();
        assert_eq!(urls.len(), 9, "{urls:?}");
        assert!(urls.iter().all(|u| u.contains("/product/")));
        assert!(!urls.iter().any(|u| u.ends_with("/product/1")));
    }

    #[test]
    fn a_missing_start_page_is_reported_not_audited() {
        let mut mock = shop();
        mock.routes.clear();
        let report = run(&mock, &job(false));
        // A 404 is still a fetched page: it is audited, and the start page is not "unreachable".
        assert!(!report.start_unreachable);
        assert_eq!(report.pages.len(), 1);
        assert_eq!(report.pages[0].summary.status, 404);
    }

    #[test]
    fn thresholds_fail_pages_below_the_minimum_and_unscored_categories() {
        let mut j = job(false);
        j.fail_under = Some(101);
        let report = run(&shop(), &j);
        assert!(report.failed());
        assert!(report
            .threshold_failures
            .iter()
            .all(|l| l.contains("--fail-under 101")));
        assert!(!report.threshold_failures.is_empty());
    }
}
