//! Crawled pages that were redirected while the crawl fetched them. A redirect loop or a redirect
//! into an error is not repeated here: a loop on a link is `LINK_REDIRECT_CHAIN` (links), and a
//! page that ends in an error is `PAGE_HTTP_ERROR`.

use crate::crawl_plan::normalize;
use crate::seo::SignalSeverity;
use crate::seo_audit::{Finding, SiteInputs};

use super::push;

pub(super) fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    for page in &inputs.pages {
        let Some(final_url) = page.final_url.as_deref() else {
            continue;
        };
        if normalize(final_url) == normalize(&page.url) {
            continue;
        }
        push(
            &mut out,
            "CRAWL_PAGE_REDIRECTED",
            SignalSeverity::Warn,
            false,
            Some(&page.url),
            format!(
                "{} redirects to {final_url}; link to the final address",
                page.url
            ),
        );
    }
    out
}
