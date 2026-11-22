//! Every sitemap document with its parse status, size, URL count and per-URL lastmod, plus the status of sitemap URLs the crawl did not reach.
//!
//! Contract: this file owns `SitemapFacts` and `collect`. Add fields to `SitemapFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.

use super::ProbeCx;
use crate::seo_audit::CrawledPage;

/// See the module doc. Every field is empty or `None` when the fact was not collected.
#[derive(Debug, Clone, Default)]
pub struct SitemapFacts {
    /// Why collection failed or was skipped, when it was.
    pub error: Option<String>,
}

/// Every sitemap document with its parse status, size, URL count and per-URL lastmod, plus the status of sitemap URLs the crawl did not reach.
#[allow(unused_variables)]
pub fn collect(cx: &ProbeCx<'_>, robots_txt: Option<&str>, pages: &[CrawledPage]) -> SitemapFacts {
    Default::default()
}
