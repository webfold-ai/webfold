//! One entry per crawled page, index-aligned with `pages`. Modelled Core Web Vitals computed from measured request timing, webfold's layout and webfold's script runtime.
//!
//! Contract: this file owns `VitalsFacts` and `collect`. Add fields to `VitalsFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.

use super::ProbeCx;
use crate::seo_audit::CrawledPage;

/// Modelled Core Web Vitals for one page. Every value is computed by webfold: measured request
/// timing, webfold's layout and webfold's script runtime. Nothing here comes from a browser's
/// performance timeline, so each figure is a lab model, labelled by `method`.
#[derive(Debug, Clone, Default)]
pub struct VitalsFacts {
    /// Why collection failed or was skipped, when it was.
    pub error: Option<String>,
    /// Name and version of the model that produced these figures, for example `webfold-model-v1`.
    pub method: String,
    /// Time to first byte in milliseconds. Measured for the start page; `None` where no
    /// first-byte timing exists.
    pub ttfb_ms: Option<u64>,
    /// First Contentful Paint, modelled: first byte, document transfer, then the render-blocking
    /// stylesheets and scripts.
    pub fcp_ms: Option<u64>,
    /// Largest Contentful Paint, modelled: FCP plus the fetch of the largest above-the-fold
    /// element's resource when that element is an image.
    pub lcp_ms: Option<u64>,
    /// CSS path of the LCP candidate element.
    pub lcp_element: Option<String>,
    /// `image` or `text`.
    pub lcp_kind: Option<String>,
    /// Cumulative Layout Shift, modelled from content that changes position after first layout:
    /// images, iframes and embeds without reserved space, web fonts without a swap strategy, and
    /// content scripts insert above existing content.
    pub cls: Option<f32>,
    /// What contributed to `cls`, one line each.
    pub cls_sources: Vec<String>,
    /// Interaction to Next Paint, synthetic: the slowest handler among the clicks webfold's
    /// engine dispatched.
    pub inp_ms: Option<u64>,
    /// Total Blocking Time, modelled from script execution time above 50 ms per task.
    pub tbt_ms: Option<u64>,
    /// Milliseconds spent fetching render-blocking stylesheets and scripts.
    pub render_blocking_ms: u64,
    /// Number of render-blocking resources.
    pub render_blocking_count: usize,
}

/// One entry per crawled page, index-aligned with `pages`. Modelled Core Web Vitals computed from measured request timing, webfold's layout and webfold's script runtime.
#[allow(unused_variables)]
pub fn collect(
    cx: &ProbeCx<'_>,
    pages: &[CrawledPage],
    probes: &crate::seo_rules::Probes,
) -> Vec<VitalsFacts> {
    Default::default()
}
