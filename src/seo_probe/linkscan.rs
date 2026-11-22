//! Hop-by-hop redirect chains, external link statuses, subresource probes for every page, image natural sizes, and Open Graph image probes.
//!
//! Contract: this file owns `LinkScanFacts` and `collect`. Add fields to `LinkScanFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.

use super::ProbeCx;
use crate::seo_audit::CrawledPage;

/// See the module doc. Every field is empty or `None` when the fact was not collected.
#[derive(Debug, Clone, Default)]
pub struct LinkScanFacts {
    /// Why collection failed or was skipped, when it was.
    pub error: Option<String>,
}

/// Hop-by-hop redirect chains, external link statuses, subresource probes for every page, image natural sizes, and Open Graph image probes.
#[allow(unused_variables)]
pub fn collect(cx: &ProbeCx<'_>, pages: &[CrawledPage]) -> LinkScanFacts {
    Default::default()
}
