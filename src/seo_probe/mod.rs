//! Data collectors for the site audit. Everything here gathers facts; no collector judges them.
//! The rule families in `crate::seo_rules` read these facts and emit findings.
//!
//! Each collector owns one file, defines its own output types there, and exposes one `collect`
//! function. Collectors use webfold's own stack: the fetch backend and transport for the network,
//! `crate::engine` for script execution, `crate::layout` and `crate::css` for geometry and
//! computed style, and `crate::a11y` for the WCAG rule engine. No external browser is involved.
//!
//! Collectors never fail the audit. A request that errors, or a page the engine cannot run,
//! leaves the matching fact empty and records the reason in the fact's own `error` field.

pub mod layoutfacts;
pub mod linkscan;
pub mod net;
pub mod render;
pub mod sitemap;
pub mod vitals;

use crate::fetch::FetchBackend;

/// What an audit run is allowed to spend.
#[derive(Debug, Clone)]
pub struct AuditOptions {
    /// False in unit tests with an in-memory backend: collectors that open their own sockets
    /// (TLS inspection, raw transport requests) are skipped, and only `backend` is used.
    pub live_network: bool,
    /// Run page scripts in webfold's engine and compute layout facts.
    pub render: bool,
    /// Pages rendered and laid out (the start page first). The default is no cap of its own: every crawled page is
    /// rendered, and the crawl's `max_pages` is the bound. Lower it to render only the first N pages.
    pub max_render_pages: usize,
    /// External link targets checked.
    pub max_external_links: usize,
    /// Subresources probed across all pages.
    pub max_assets: usize,
    /// Sitemap URLs fetched to read their status.
    pub max_sitemap_urls: usize,
    /// Read-only API exposure probes (GraphQL introspection, actuator, and similar).
    pub api_probes: bool,
    /// Path to a threat list (hosts or URLs, one per line). Read by the audit; no request is made.
    pub threat_list: Option<String>,
    /// Ask a model to judge the main text of up to 10 pages. Needs a configured provider.
    pub llm_quality: bool,
    /// Let a rendered page's own scripts send POST requests (fetch, XMLHttpRequest). Off: such a request is not sent and
    /// the script gets a network error. On: the request is sent, guarded before the socket and without credentials.
    /// PUT, PATCH and DELETE are never sent.
    pub script_post: bool,
    /// Run the work only the Lighthouse audits read: the Lighthouse viewports' layouts, the desktop
    /// accessibility run, the final screenshots, and the per-page Lantern simulation. Off for the
    /// plain SEO audit, which does not read them.
    pub lighthouse: bool,
}

impl Default for AuditOptions {
    fn default() -> Self {
        Self {
            live_network: true,
            render: true,
            max_render_pages: usize::MAX,
            max_external_links: 100,
            max_assets: 300,
            max_sitemap_urls: 200,
            api_probes: true,
            threat_list: None,
            llm_quality: false,
            script_post: false,
            lighthouse: false,
        }
    }
}

impl AuditOptions {
    /// Options for tests that run against an in-memory backend.
    pub fn offline() -> Self {
        Self {
            live_network: false,
            ..Self::default()
        }
    }
}

/// Shared handles every collector receives.
pub struct ProbeCx<'a> {
    pub rt: &'a tokio::runtime::Handle,
    pub backend: &'a dyn FetchBackend,
    /// The URL the audit started from.
    pub start: &'a str,
    /// `scheme://host[:port]` of the start URL.
    pub origin: &'a str,
    pub options: &'a AuditOptions,
    /// The crawl's page limit. A crawl that reached it did not see the whole site.
    pub max_pages: usize,
}
