//! Stylesheet checks from the layout probe: CSS rules that match no element on the page. The
//! figure is webfold's own estimate from its selector matching, a lower bound when the match
//! budget ran out.

use super::*;

/// Unused CSS below this many bytes is not reported.
const UNUSED_MIN_BYTES: usize = 20 * KB;

pub(super) fn checks(
    inputs: &SiteInputs,
    page: &CrawledPage,
    url: Option<&str>,
    out: &mut Vec<Finding>,
) {
    let Some(l) = inputs
        .probes
        .layout
        .get(page_index(inputs, page).unwrap_or(usize::MAX))
    else {
        return;
    };
    if l.error.is_some() {
        return;
    }
    let css = &l.css;
    if css.unused_rule_bytes < UNUSED_MIN_BYTES {
        return;
    }
    let bound = if css.unused_check_truncated {
        ", a lower bound because the match budget ran out"
    } else {
        ""
    };
    warn(
        out,
        "PERF_UNUSED_CSS",
        url,
        false,
        format!(
            "webfold's modelled estimate: about {} KB of {} KB CSS rules match no element on the page{bound}",
            css.unused_rule_bytes / KB,
            css.total_rule_bytes / KB
        ),
    );
}
