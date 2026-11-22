//! Site-level network facts: TLS certificate and protocol, negotiated HTTP version, compression, user-agent variants, well-known paths, and read-only API exposure probes.
//!
//! Contract: this file owns `NetFacts` and `collect`. Add fields to `NetFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.

use super::ProbeCx;
use crate::seo_audit::CrawledPage;

/// See the module doc. Every field is empty or `None` when the fact was not collected.
#[derive(Debug, Clone, Default)]
pub struct NetFacts {
    /// Why collection failed or was skipped, when it was.
    pub error: Option<String>,
}

/// Site-level network facts: TLS certificate and protocol, negotiated HTTP version, compression, user-agent variants, well-known paths, and read-only API exposure probes.
#[allow(unused_variables)]
pub fn collect(cx: &ProbeCx<'_>, pages: &[CrawledPage]) -> NetFacts {
    Default::default()
}
