//! One entry per crawled page, index-aligned with `pages`. Fetches linked stylesheets, lays the page out at a desktop and a mobile viewport, runs the a11y rule engine, and records element geometry and computed-style facts.
//!
//! Contract: this file owns `LayoutFacts` and `collect`. Add fields to `LayoutFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.

use super::ProbeCx;
use crate::seo_audit::CrawledPage;

/// See the module doc. Every field is empty or `None` when the fact was not collected.
#[derive(Debug, Clone, Default)]
pub struct LayoutFacts {
    /// Why collection failed or was skipped, when it was.
    pub error: Option<String>,
}

/// One entry per crawled page, index-aligned with `pages`. Fetches linked stylesheets, lays the page out at a desktop and a mobile viewport, runs the a11y rule engine, and records element geometry and computed-style facts.
#[allow(unused_variables)]
pub fn collect(
    cx: &ProbeCx<'_>,
    pages: &[CrawledPage],
    rendered: &[super::render::RenderFacts],
) -> Vec<LayoutFacts> {
    Default::default()
}
