//! Gates on the collected facts this family reads. Each helper returns `None` when the fact was
//! not collected for the page (a missing entry, an `error`, or a viewport that was not laid out),
//! so a rule emits nothing rather than a false finding.

use std::collections::HashSet;

use crate::crawl_plan::normalize;
use crate::seo_audit::{CrawledPage, SiteInputs};
use crate::seo_probe::layoutfacts::LayoutFacts;
use crate::seo_probe::render::RenderFacts;
use crate::seo_rules::page_index;

/// Layout facts of a page, when the layout ran and the mobile viewport was laid out.
pub(super) fn layout<'a>(inputs: &'a SiteInputs, page: &CrawledPage) -> Option<&'a LayoutFacts> {
    let i = page_index(inputs, page)?;
    let facts = inputs.probes.layout.get(i)?;
    (facts.error.is_none() && facts.mobile.width > 0).then_some(facts)
}

/// Render facts of a page, when webfold's engine ran its scripts for it.
pub(super) fn rendered<'a>(inputs: &'a SiteInputs, page: &CrawledPage) -> Option<&'a RenderFacts> {
    let i = page_index(inputs, page)?;
    let facts = inputs.probes.render.get(i)?;
    (facts.error.is_none() && facts.ran).then_some(facts)
}

/// Whether the audit's crawl stopped before every internal link target was fetched. Rules that judge a
/// page's isolation (orphan, weak or nofollow-only inbound links) must not run then.
///
/// The link scan's own flag counts any internal target that was not fetched, and `/index.html` is
/// never fetched when the start page is `/`: it is the same document. So the flag is trusted only
/// when a link points at a page the crawl did not reach under any alias.
pub(crate) fn crawl_capped(inputs: &SiteInputs) -> bool {
    inputs.probes.linkscan.crawl_capped && has_unreached_target(inputs)
}

fn has_unreached_target(inputs: &SiteInputs) -> bool {
    let crawled: HashSet<String> = inputs
        .pages
        .iter()
        .filter_map(|p| normalize(&p.url))
        .collect();
    inputs
        .probes
        .linkscan
        .anchors
        .iter()
        .filter(|a| a.is_internal)
        .filter_map(|a| a.target.as_deref().and_then(normalize))
        .any(|key| !aliases(&key).iter().any(|k| crawled.contains(k)))
}

/// The keys that name the same document as `key`: `/dir/index.html` is `/dir/` and `/dir`.
fn aliases(key: &str) -> Vec<String> {
    let mut out = vec![key.to_string()];
    for index in ["index.html", "index.htm"] {
        if let Some(dir) = key.strip_suffix(index) {
            out.push(dir.to_string());
            out.push(dir.trim_end_matches('/').to_string());
        }
    }
    out
}
