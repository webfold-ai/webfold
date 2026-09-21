//! webfold jobs — one fetch, many pluggable checks, one-shot or recurring.
//!
//! Closes the "webfold should be able to run jobs like this" gap raised against web-check
//! (34.9k stars, 40+ website checks — DNS/SSL/WHOIS/security-headers/tech-stack/screenshots)
//! and BrowserSkill (agent-drives-a-real-browser tool, different category — see
//! `docs/SWOT-BROWSERSKILL-WEBCHECK-BROWSERPANE.md`). web-check itself is explicitly
//! request-only, no scheduling; webfold already had the recurring-check primitive
//! (`watch.rs`'s `ChangeWatch`, one URL → diff-only) — this generalizes that shape from
//! "diff-watch only" to "any combination of webfold's existing analysis modules," one-shot
//! or on an interval, without inventing new fetch/scheduling machinery.
//!
//! Composition, not new analysis logic: every [`CheckKind`] maps directly onto an existing
//! webfold module (`seo`, `tells`, `pii`, `brand`). What's NOT here yet, honestly flagged
//! rather than faked: DNS records, WHOIS, SSL/TLS chain, security headers, tech-stack
//! fingerprinting, and screenshots (the last needs the headless/rendering path — see
//! `a11y.rs`'s own note that it requires a rendered `Document`, not just fetched HTML — these
//! are real webfold gaps against web-check's check list, not implemented in this pass).

use crate::brand::{self, BrandAssets};
use crate::fetch::{FetchBackend, FetchOptions};
use crate::pii::{self, PiiFinding};
use crate::seo::{self, SeoAnalysis};
use crate::tells::{self, TellReport};
use crate::{render, to_blocks};

/// One pluggable check a job can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CheckKind {
    Seo,
    AiTells,
    Pii,
    Brand,
}

impl CheckKind {
    pub fn label(&self) -> &'static str {
        match self {
            CheckKind::Seo => "seo",
            CheckKind::AiTells => "tells",
            CheckKind::Pii => "pii",
            CheckKind::Brand => "brand",
        }
    }

    pub fn parse(s: &str) -> Option<CheckKind> {
        match s {
            "seo" => Some(CheckKind::Seo),
            "tells" => Some(CheckKind::AiTells),
            "pii" => Some(CheckKind::Pii),
            "brand" => Some(CheckKind::Brand),
            _ => None,
        }
    }

    /// All checks that only need a plain fetch — no headless/rendering engine required.
    /// (Everything this module implements today; `a11y`/screenshot checks would extend this
    /// list once wired, since they need a rendered `Document`, not just fetched HTML.)
    pub fn all() -> [CheckKind; 4] {
        [CheckKind::Seo, CheckKind::AiTells, CheckKind::Pii, CheckKind::Brand]
    }
}

#[derive(Debug, Clone)]
pub enum CheckResult {
    Seo(SeoAnalysis),
    AiTells(TellReport),
    Pii(Vec<PiiFinding>),
    Brand(BrandAssets),
}

/// The outcome of running one job once.
#[derive(Debug, Clone)]
pub struct JobReport {
    pub url: String,
    pub results: Vec<(CheckKind, CheckResult)>,
}

/// Run the requested checks against `url` — one fetch, N checks, no redundant network calls
/// (the same "chrome paid once" discipline `crawl`'s template fold already uses).
pub async fn run_job<B: FetchBackend>(
    backend: &B,
    url: &str,
    checks: &[CheckKind],
) -> Result<JobReport, String> {
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: 30000,
        ..Default::default()
    };
    let resp = backend.fetch(url, &opts).await?;
    let html = String::from_utf8_lossy(&resp.body).into_owned();
    let blocks = to_blocks(&html, url);
    let (markdown, _, _) = render(&blocks, None, 1);

    let mut results = Vec::with_capacity(checks.len());
    for &check in checks {
        let result = match check {
            CheckKind::Seo => CheckResult::Seo(seo::analyze(url, url, &markdown, &html)),
            CheckKind::AiTells => CheckResult::AiTells(tells::scan(&markdown)),
            CheckKind::Pii => CheckResult::Pii(pii::detect(&markdown)),
            CheckKind::Brand => CheckResult::Brand(brand::extract_brand(&html, url)),
        };
        results.push((check, result));
    }

    Ok(JobReport {
        url: url.to_string(),
        results,
    })
}

/// A job that re-runs on a fixed interval — the actual differentiator against web-check
/// (request-only, per its own docs) rather than a feature web-check already has. `on_report`
/// fires after every run, including the first; the caller decides what to do with each
/// [`JobReport`] (log it, diff it against the previous one, push it somewhere) — this module
/// doesn't persist anything itself, matching webfold's existing "no S3/rustfs client yet"
/// state (see `docs/CUSTOMER-ASSET-INDEX.md` in webfold-bench).
#[cfg(feature = "native")]
pub async fn watch_job<B, F>(
    backend: &B,
    url: &str,
    checks: &[CheckKind],
    interval: std::time::Duration,
    mut on_report: F,
) -> !
where
    B: FetchBackend,
    F: FnMut(Result<JobReport, String>),
{
    let mut ticker = tokio::time::interval(interval);
    loop {
        ticker.tick().await;
        let report = run_job(backend, url, checks).await;
        on_report(report);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::FetchResponse;

    struct StaticBackend(&'static str);

    impl Clone for StaticBackend {
        fn clone(&self) -> Self {
            StaticBackend(self.0)
        }
    }

    impl FetchBackend for StaticBackend {
        fn fetch<'a>(
            &'a self,
            _url: &'a str,
            _opts: &'a FetchOptions,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>>
        {
            Box::pin(async move {
                Ok(FetchResponse {
                    status: 200,
                    headers: vec![],
                    body: self.0.as_bytes().to_vec(),
                })
            })
        }
    }

    const PAGE: &str = r#"<html><head><title>Example</title>
        <meta name="description" content="An example page">
        </head><body><h1>Hello</h1><p>Contact us at test@example.com</p></body></html>"#;

    #[tokio::test]
    async fn run_job_executes_all_requested_checks_from_one_fetch() {
        let backend = StaticBackend(PAGE);
        let report = run_job(&backend, "https://example.com", &CheckKind::all())
            .await
            .expect("job should succeed");

        assert_eq!(report.results.len(), 4);
        let kinds: Vec<CheckKind> = report.results.iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, CheckKind::all());

        for (kind, result) in &report.results {
            match (kind, result) {
                (CheckKind::Seo, CheckResult::Seo(seo)) => {
                    assert_eq!(seo.title, "Example");
                }
                (CheckKind::Pii, CheckResult::Pii(findings)) => {
                    assert!(
                        findings.iter().any(|f| f.entity == crate::pii::EMAIL),
                        "should detect the email in the page body"
                    );
                }
                (CheckKind::AiTells, CheckResult::AiTells(_)) => {}
                (CheckKind::Brand, CheckResult::Brand(_)) => {}
                _ => panic!("check kind / result variant mismatch"),
            }
        }
    }

    #[test]
    fn check_kind_parse_round_trips_through_label() {
        for kind in CheckKind::all() {
            assert_eq!(CheckKind::parse(kind.label()), Some(kind));
        }
        assert_eq!(CheckKind::parse("not-a-real-check"), None);
    }
}
