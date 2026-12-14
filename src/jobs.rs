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
//! webfold module (`tells`, `pii`, `brand`, `security_headers`, `tech_stack`, `dns`).
//! What's NOT here yet, honestly flagged rather than faked: WHOIS and the SSL/TLS certificate
//! chain — both real remaining gaps against web-check's check list (see
//! `docs/SWOT-BROWSERSKILL-WEBCHECK-BROWSERPANE.md`), and screenshots (that one needs the
//! headless/rendering path, now real via `Page.captureScreenshot` — see `cdp.rs` — but not
//! wired into this fetch-only job shape, since a job here is "one HTTP fetch," not "one
//! rendered page").

#[cfg(feature = "scanner")]
use crate::brand::{self, BrandAssets};
use crate::fetch::{FetchBackend, FetchOptions};
use crate::pii::{self, PiiFinding};
use crate::security_headers::{self, SecurityHeadersReport};
#[cfg(feature = "scanner")]
use crate::tech_stack::{self, TechFinding};
use crate::tells::{self, TellReport};
use crate::{render, to_blocks};

#[cfg(feature = "native")]
use crate::dns::{self, DnsReport};
#[cfg(feature = "native")]
use crate::ssl_chain::{self, SslChainReport};
#[cfg(feature = "native")]
use crate::whois::{self, WhoisReport};

/// One pluggable check a job can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CheckKind {
    AiTells,
    Pii,
    #[cfg(feature = "scanner")]
    Brand,
    SecurityHeaders,
    #[cfg(feature = "scanner")]
    TechStack,
    Dns,
    Whois,
    SslChain,
}

impl CheckKind {
    pub fn label(&self) -> &'static str {
        match self {
            CheckKind::AiTells => "tells",
            CheckKind::Pii => "pii",
            #[cfg(feature = "scanner")]
            CheckKind::Brand => "brand",
            CheckKind::SecurityHeaders => "security_headers",
            #[cfg(feature = "scanner")]
            CheckKind::TechStack => "tech_stack",
            CheckKind::Dns => "dns",
            CheckKind::Whois => "whois",
            CheckKind::SslChain => "ssl_chain",
        }
    }

    pub fn parse(s: &str) -> Option<CheckKind> {
        match s {
            "tells" => Some(CheckKind::AiTells),
            "pii" => Some(CheckKind::Pii),
            #[cfg(feature = "scanner")]
            "brand" => Some(CheckKind::Brand),
            "security_headers" => Some(CheckKind::SecurityHeaders),
            #[cfg(feature = "scanner")]
            "tech_stack" => Some(CheckKind::TechStack),
            "dns" => Some(CheckKind::Dns),
            "whois" => Some(CheckKind::Whois),
            "ssl_chain" => Some(CheckKind::SslChain),
            _ => None,
        }
    }

    /// All checks that only need a plain fetch — no headless/rendering engine required.
    /// (`Dns`/`Whois`/`SslChain` don't need the fetch's *body* at all, just the URL's host,
    /// but they compose into the same one-job-many-checks shape rather than needing their own
    /// entry point.)
    pub fn all() -> Vec<CheckKind> {
        vec![
            CheckKind::AiTells,
            CheckKind::Pii,
            #[cfg(feature = "scanner")]
            CheckKind::Brand,
            CheckKind::SecurityHeaders,
            #[cfg(feature = "scanner")]
            CheckKind::TechStack,
            CheckKind::Dns,
            CheckKind::Whois,
            CheckKind::SslChain,
        ]
    }
}

#[derive(Debug, Clone)]
pub enum CheckResult {
    AiTells(TellReport),
    Pii(Vec<PiiFinding>),
    #[cfg(feature = "scanner")]
    Brand(BrandAssets),
    SecurityHeaders(SecurityHeadersReport),
    #[cfg(feature = "scanner")]
    TechStack(Vec<TechFinding>),
    #[cfg(feature = "native")]
    Dns(DnsReport),
    /// `CheckKind::Dns` was requested on a non-`native` build, where there's no tokio/UDP
    /// socket to resolve with — an honest "can't" result rather than silently dropping the
    /// check from the report or (worse) not compiling `CheckKind::Dns` out of a build where
    /// a caller might still reasonably want to parse it back from a stored job spec.
    #[cfg(not(feature = "native"))]
    Dns(String),
    #[cfg(feature = "native")]
    Whois(Result<WhoisReport, String>),
    #[cfg(not(feature = "native"))]
    Whois(String),
    #[cfg(feature = "native")]
    SslChain(Result<SslChainReport, String>),
    #[cfg(not(feature = "native"))]
    SslChain(String),
}

/// Bare hostname for a DNS lookup — deliberately narrower than [`crate::syscall::url_to_origin`]
/// (which keeps the scheme and is used for origin/security-boundary checks elsewhere): DNS
/// doesn't care about scheme or port, only the host label sequence.
fn host_from_url(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host_part = rest.split('/').next().unwrap_or(rest);
    let host = host_part.rsplit_once('@').map_or(host_part, |(_, h)| h);
    // Strip a `:port` suffix, but not an IPv6 literal's own colons — `[::1]:8080` vs `[::1]`.
    if let Some(bracket_end) = host.rfind(']') {
        return host[..=bracket_end].to_string();
    }
    host.rsplit_once(':').map_or(host, |(h, _)| h).to_string()
}

/// The outcome of running one job once.
#[derive(Debug, Clone)]
pub struct JobReport {
    pub url: String,
    pub results: Vec<(CheckKind, CheckResult)>,
}

/// Run the requested checks against `url` — one fetch, N checks, no redundant network calls
/// (the same "chrome paid once" discipline `crawl`'s template fold already uses).
pub async fn run_job<B: FetchBackend + ?Sized>(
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
            CheckKind::AiTells => CheckResult::AiTells(tells::scan(&markdown)),
            CheckKind::Pii => CheckResult::Pii(pii::detect(&markdown)),
            #[cfg(feature = "scanner")]
            CheckKind::Brand => CheckResult::Brand(brand::extract_brand(&html, url)),
            CheckKind::SecurityHeaders => {
                CheckResult::SecurityHeaders(security_headers::analyze(&resp.headers))
            }
            #[cfg(feature = "scanner")]
            CheckKind::TechStack => {
                CheckResult::TechStack(tech_stack::analyze(&html, &resp.headers))
            }
            #[cfg(feature = "native")]
            CheckKind::Dns => CheckResult::Dns(dns::resolve(&host_from_url(url)).await),
            #[cfg(not(feature = "native"))]
            CheckKind::Dns => {
                CheckResult::Dns("DNS check needs the native feature (tokio UDP)".to_string())
            }
            #[cfg(feature = "native")]
            CheckKind::Whois => CheckResult::Whois(whois::lookup(&host_from_url(url)).await),
            #[cfg(not(feature = "native"))]
            CheckKind::Whois => {
                CheckResult::Whois("WHOIS check needs the native feature (tokio TCP)".to_string())
            }
            #[cfg(feature = "native")]
            CheckKind::SslChain => {
                CheckResult::SslChain(ssl_chain::inspect(&host_from_url(url)).await)
            }
            #[cfg(not(feature = "native"))]
            CheckKind::SslChain => CheckResult::SslChain(
                "SSL chain check needs the native feature (tokio-rustls)".to_string(),
            ),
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
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>,
        > {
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

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn run_job_executes_all_requested_checks_from_one_fetch() {
        let backend = StaticBackend(PAGE);
        let report = run_job(&backend, "https://example.com", &CheckKind::all())
            .await
            .expect("job should succeed");

        assert_eq!(report.results.len(), CheckKind::all().len());
        let kinds: Vec<CheckKind> = report.results.iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, CheckKind::all());

        for (kind, result) in &report.results {
            match (kind, result) {
                (CheckKind::Pii, CheckResult::Pii(findings)) => {
                    assert!(
                        findings.iter().any(|f| f.entity == crate::pii::EMAIL),
                        "should detect the email in the page body"
                    );
                }
                (CheckKind::AiTells, CheckResult::AiTells(_)) => {}
                #[cfg(feature = "scanner")]
                (CheckKind::Brand, CheckResult::Brand(_)) => {}
                (CheckKind::SecurityHeaders, CheckResult::SecurityHeaders(report)) => {
                    // StaticBackend never sets any headers — every check should report absent.
                    assert_eq!(report.present_count, 0);
                }
                #[cfg(feature = "scanner")]
                (CheckKind::TechStack, CheckResult::TechStack(_)) => {}
                // DNS genuinely hits the network (or, on a non-native build, can't at all) —
                // this test asserts the check ran and produced the right result shape, not
                // that resolution succeeded, since that depends on this test environment
                // actually having outbound UDP/53 available.
                #[cfg(feature = "native")]
                (CheckKind::Dns, CheckResult::Dns(_)) => {}
                #[cfg(not(feature = "native"))]
                (CheckKind::Dns, CheckResult::Dns(msg)) => {
                    assert!(msg.contains("native"));
                }
                // Same network-dependence caveat as DNS above.
                #[cfg(feature = "native")]
                (CheckKind::Whois, CheckResult::Whois(_)) => {}
                #[cfg(not(feature = "native"))]
                (CheckKind::Whois, CheckResult::Whois(msg)) => {
                    assert!(msg.contains("native"));
                }
                // Same network-dependence caveat as DNS/WHOIS above.
                #[cfg(feature = "native")]
                (CheckKind::SslChain, CheckResult::SslChain(_)) => {}
                #[cfg(not(feature = "native"))]
                (CheckKind::SslChain, CheckResult::SslChain(msg)) => {
                    assert!(msg.contains("native"));
                }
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

    #[test]
    fn host_from_url_strips_scheme_path_port_and_userinfo() {
        assert_eq!(host_from_url("https://example.com/a/b?c=1"), "example.com");
        assert_eq!(host_from_url("https://example.com:8443/"), "example.com");
        assert_eq!(
            host_from_url("http://user:pass@example.com/"),
            "example.com"
        );
        assert_eq!(host_from_url("example.com"), "example.com");
        assert_eq!(host_from_url("https://[::1]:8080/"), "[::1]");
    }
}
