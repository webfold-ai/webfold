//! One entry per crawled page, index-aligned with `pages`. Modelled Core Web Vitals computed from measured request timing, webfold's layout and webfold's script runtime.
//!
//! Contract: this file owns `VitalsFacts` and `collect`. Add fields to `VitalsFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.
//!
//! # The model (`method` = `webfold-model-v1`)
//!
//! Every figure is a lab model computed by webfold. No browser, no PageSpeed API, no performance timeline.
//! Every formula below is what the code does; a figure that depends on a missing input is `None` or is
//! estimated, and the page's `notes` say which.
//!
//! Constants (all in ms unless stated):
//! - Viewport: 390 x 844 CSS px (`layoutfacts::MOBILE_VIEWPORT`). Mobile is the model's viewport.
//! - `LONG_TASK_MS` = 50. `CONNECTION_OVERHEAD_MS` = 50 per origin other than the page's own.
//! - `THROUGHPUT_BYTES_PER_MS` = 200, that is 1.6 Mbit/s ("slow 4G") for the estimates below.
//! - `TTFB_FALLBACK_MS` = 600, used for estimates when the start page's first byte was not measured.
//! - `FONT_SHIFT_CLS` = 0.01 per web-font family without a swap strategy.
//! - Timing budget: at most 12 timed requests per page and 150 per run, 15 s timeout each. Each timed
//!   request is sent with `cache_disabled` so the duration is the network's, not a cache's. A URL is timed
//!   once per run and shared by every page that names it. A failed or unbudgeted request is estimated.
//!
//! Estimate: `modelled_ms(ttfb, bytes) = ttfb + bytes / 200`, where `ttfb` is the measured start-page TTFB
//! or 600, and `bytes` comes from the linkscan asset or image facts, the layout stylesheet bytes, or the
//! engine's script bytes. When there is no byte count either, the duration is absent.
//!
//! 1. `ttfb_ms`: the measured `probes.net.ttfb_ms`, on the start page only (the page whose URL equals the
//!    start URL, ignoring a trailing slash). `None` on every other page.
//! 2. Render-blocking set (`blocking.rs`), read from the page HTML: `<link rel="stylesheet">` in `<head>`
//!    whose `media` matches, and `<script src>` in `<head>` with no `async`, no `defer`, and a type that is
//!    `module` or not a script type (non-blocking or not executed). A `media` query matches when its type is
//!    not `print` or `speech`, its `min-width`/`max-width` features hold at 390 px, and its `orientation` is
//!    `portrait` when given. Other features are treated as matching, so such a resource counts as blocking.
//!    `render_blocking_count` = the size of this set.
//! 3. `render_blocking_ms` = `max(d_i) + 50 * (distinct origins of the set, other than the page origin)`,
//!    where `d_i` is the measured or modelled duration of resource i. Resources are fetched in parallel in a
//!    browser, so the maximum is used, not the sum. Zero when the set is empty.
//! 4. `fcp_ms`: on the start page, `ttfb + max(0, fetch_ms - ttfb) + render_blocking_ms`, which equals
//!    `max(fetch_ms, ttfb) + render_blocking_ms`. On other pages, `fetch_ms + render_blocking_ms`, because
//!    the crawl's `fetch_ms` already contains the first byte. `fetch_ms` is the crawl's request time and
//!    may reuse a connection.
//! 5. LCP candidate: `largest_above_fold_mobile` from the layout facts (the desktop candidate is used with a
//!    note when there is no mobile one). `lcp_element` is its selector.
//!    - Text candidate: `lcp_kind` = `text`, `lcp_ms` = `fcp_ms`.
//!    - Image candidate: `lcp_kind` = `image`, `lcp_ms` = `fcp_ms + d_img + P`, where `d_img` is the image's
//!      duration and `P` = `ttfb_est` when the image has `loading="lazy"` (one extra request round trip
//!      before its request starts), else 0. `fetchpriority="high"` and a `<link rel="preload">` for the
//!      image are recorded in `notes` and not subtracted.
//! 6. `cls` (`cls.rs`), at the mobile viewport. Sum over these contributors:
//!    - An `<img>` whose mobile box top `y` is inside the first viewport (`y < 844`), with no
//!      `width` and `height` attributes, and whose laid-out mobile height is 0. The layout runs without decoded
//!      image sizes, so a height above 0 can only come from CSS `height` or `aspect-ratio`; that counts as
//!      reserved space. Its shift is `natural_h * w / natural_w` pixels, where `w` is the mobile box width
//!      (390 px, the mobile viewport width, when that box is 0 px wide; the layout facts carry no container
//!      width, so this is noted), and the natural size is from the linkscan image facts. The score is
//!      `impact * distance`, with `impact = (844 - max(y, 0)) / 844` (content below the image moves) and
//!      `distance = min(shift / 844, 1)`. An image with no natural size adds a note and no score.
//!    - Each distinct web-font family (a `@font-face` with a `src`) whose `font-display` is not `swap`,
//!      `optional` or `fallback` adds 0.01.
//!    - Script-inserted nodes (`rendered_node_count - static_node_count`) add no score; their heights
//!      are not modelled, so they are noted. Without engine facts this is noted too.
//!    - `cls_sources` has one line per contributor. `cls` is `None` when there are no layout facts.
//!    - Iframes, videos and embeds are not in the layout facts, so they are not counted and this is noted.
//! 7. `inp_ms`: the largest `handler_ms` of the engine's interactions that ran without error. `None` when
//!    there were none, or when there were no engine facts.
//! 8. `tbt_ms` = `max(0, script_ms - 50)`, one long task. It is a lower bound, because webfold times all of a
//!    page's scripts as one task. `None` when the engine did not run the page.
//!
//! Pages whose status is not 2xx are not modelled: `error` says so and every figure stays `None` or empty.

mod blocking;
mod cls;
mod page;
#[cfg(test)]
mod tests;
mod timing;

use super::ProbeCx;
use crate::seo_audit::CrawledPage;
use crate::seo_rules::Probes;

/// The model name written into every entry's `method`.
pub const METHOD: &str = "webfold-model-v1";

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
    /// Every input that was estimated or missing, one line each, so no figure rests on an
    /// unstated gap. Empty when every figure came from measured inputs.
    pub notes: Vec<String>,
}

/// One entry per crawled page, index-aligned with `pages`. Modelled Core Web Vitals computed from measured request timing, webfold's layout and webfold's script runtime.
pub fn collect(cx: &ProbeCx<'_>, pages: &[CrawledPage], probes: &Probes) -> Vec<VitalsFacts> {
    let start_index = pages.iter().position(|p| same_url(&p.url, cx.start));
    let measured_ttfb = probes.net.ttfb_ms;
    let ttfb_est = measured_ttfb.unwrap_or(timing::TTFB_FALLBACK_MS);
    let mut timer = timing::Timer::new(cx);
    pages
        .iter()
        .enumerate()
        .map(|(index, page)| {
            let is_start = start_index == Some(index);
            let inp = page::Inputs {
                page,
                probes,
                index,
                ttfb: if is_start { measured_ttfb } else { None },
                ttfb_est,
            };
            page::model(&inp, &mut timer)
        })
        .collect()
}

/// URL equality that ignores a trailing slash, so `https://x.test` and `https://x.test/` match.
fn same_url(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}
