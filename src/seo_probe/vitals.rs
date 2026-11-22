//! One entry per crawled page, index-aligned with `pages`. Modelled Core Web Vitals computed from measured request timing, webfold's layout and webfold's script runtime.
//!
//! Contract: this file owns `VitalsFacts` and `collect`. Add fields to `VitalsFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.

use super::ProbeCx;
use crate::seo_audit::CrawledPage;

/// See the module doc. Every field is empty or `None` when the fact was not collected.
#[derive(Debug, Clone, Default)]
pub struct VitalsFacts {
    /// Why collection failed or was skipped, when it was.
    pub error: Option<String>,
}

/// One entry per crawled page, index-aligned with `pages`. Modelled Core Web Vitals computed from measured request timing, webfold's layout and webfold's script runtime.
#[allow(unused_variables)]
pub fn collect(
    cx: &ProbeCx<'_>,
    pages: &[CrawledPage],
    rendered: &[super::render::RenderFacts],
    layouts: &[super::layoutfacts::LayoutFacts],
) -> Vec<VitalsFacts> {
    Default::default()
}
