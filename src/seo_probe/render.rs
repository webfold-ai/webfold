//! One entry per crawled page, index-aligned with `pages`. Runs the page's scripts in webfold's engine and records the rendered DOM, console output and script errors.
//!
//! Contract: this file owns `RenderFacts` and `collect`. Add fields to `RenderFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.

use super::ProbeCx;
use crate::seo_audit::CrawledPage;

/// See the module doc. Every field is empty or `None` when the fact was not collected.
#[derive(Debug, Clone, Default)]
pub struct RenderFacts {
    /// Why collection failed or was skipped, when it was.
    pub error: Option<String>,
}

/// One entry per crawled page, index-aligned with `pages`. Runs the page's scripts in webfold's engine and records the rendered DOM, console output and script errors.
#[allow(unused_variables)]
pub fn collect(cx: &ProbeCx<'_>, pages: &[CrawledPage]) -> Vec<RenderFacts> {
    Default::default()
}
