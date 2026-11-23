//! Gates on the collected facts this family reads. Each helper returns `None` when the fact was
//! not collected for the page (a missing entry, an `error`, or a viewport that was not laid out),
//! so a rule emits nothing rather than a false finding.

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

/// Whether the audit's crawl stopped before every internal target was fetched. Rules that judge a
/// page's isolation (orphan, weak or nofollow-only inbound links) must not run then.
pub(super) fn crawl_capped(inputs: &SiteInputs) -> bool {
    inputs.probes.linkscan.crawl_capped
}
