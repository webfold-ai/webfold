//! How the crawled pages are reached, from the link scan: pages that have links pointing at them
//! but no followed path from the start page, paginated pages linked only with nofollow or only
//! from navigation, rel=next/prev targets the page does not link, and internal link targets that
//! robots.txt disallows.
//!
//! A page with no inbound link at all is an orphan and belongs to the links family
//! (`LINK_ORPHAN_PAGE`), so nothing here fires for it. No reachability check runs when the link
//! scan was cut short or the crawl was capped, because a missing path could then be missing data.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::crawl_plan::{normalize, resolve};
use crate::seo::{attr_in, SignalSeverity};
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_probe::linkscan::{InboundFact, LinkScanFacts};
use crate::seo_rules::is_ok;

use super::graph::pagination;
use super::{is_html, push, sample, tags, Index};

pub(super) fn site_checks(inputs: &SiteInputs, index: &Index) -> Vec<Finding> {
    let mut out = Vec::new();
    let facts = &inputs.probes.linkscan;
    let scanned = facts.error.is_none() && !facts.budget_exhausted;
    if scanned && !facts.inbound.is_empty() {
        inbound_checks(inputs, facts, &mut out);
    }
    if scanned && !facts.anchors.is_empty() {
        not_linked_pagination(inputs, facts, &mut out);
    }
    robots_blocked_links(inputs, index, &mut out);
    out
}

/// Isolated pages and paginated pages with weak inbound links. At most one of the three
/// paginated codes fires for a page: nofollow-only wins over nav-only.
fn inbound_checks(inputs: &SiteInputs, facts: &LinkScanFacts, out: &mut Vec<Finding>) {
    let inbound: HashMap<String, &InboundFact> = facts
        .inbound
        .iter()
        .filter_map(|f| normalize(&f.url).map(|k| (k, f)))
        .collect();
    let reached: HashSet<String> = facts.click_depth.iter().map(|(u, _)| u.clone()).collect();
    for page in inputs
        .pages
        .iter()
        .skip(1)
        .filter(|p| is_ok(p) && is_html(p))
    {
        let Some(key) = normalize(&page.url) else {
            continue;
        };
        let Some(fact) = inbound.get(&key).filter(|f| f.total > 0) else {
            continue;
        };
        if pagination(&page.url).is_some() {
            if fact.followed == 0 {
                push_pagination(
                    out,
                    "CRAWL_PAGINATION_ISOLATED",
                    page,
                    "is linked only with nofollow links, so no crawler follows a path to it",
                );
            } else if fact.from_nav_only {
                push_pagination(
                    out,
                    "CRAWL_PAGINATION_ORPHANED",
                    page,
                    "is linked only from navigation and header links, not from the content",
                );
            }
        } else if !crate::seo_rules::links::facts::crawl_capped(inputs)
            && !facts.click_depth.is_empty()
            && !reached.contains(&key)
        {
            push(
                out,
                "CRAWL_ISOLATED_URL",
                SignalSeverity::Warn,
                false,
                Some(&page.url),
                format!(
                    "{} has links pointing at it, but no followed path from the start page reaches it",
                    page.url
                ),
            );
        }
    }
}

fn push_pagination(out: &mut Vec<Finding>, code: &'static str, page: &CrawledPage, what: &str) {
    push(
        out,
        code,
        SignalSeverity::Warn,
        false,
        Some(&page.url),
        format!("Paginated page {what}"),
    );
}

/// rel=next and rel=prev targets that no anchor on the page links to.
fn not_linked_pagination(inputs: &SiteInputs, facts: &LinkScanFacts, out: &mut Vec<Finding>) {
    let mut linked: HashMap<String, HashSet<String>> = HashMap::new();
    for a in &facts.anchors {
        if let (Some(page), Some(target)) = (normalize(&a.page), a.target.as_deref()) {
            if let Some(target) = normalize(target) {
                linked.entry(page).or_default().insert(target);
            }
        }
    }
    for page in inputs.pages.iter().filter(|p| is_ok(p) && is_html(p)) {
        let Some(key) = normalize(&page.url) else {
            continue;
        };
        let empty = HashSet::new();
        let own = linked.get(&key).unwrap_or(&empty);
        let mut missing = Vec::new();
        for tag in tags(&page.html, "link") {
            let is_step = attr_in(tag, "rel").is_some_and(|r| {
                r.split_whitespace()
                    .any(|t| t.eq_ignore_ascii_case("next") || t.eq_ignore_ascii_case("prev"))
            });
            if !is_step {
                continue;
            }
            let Some(target) = attr_in(tag, "href").and_then(|h| resolve(&page.url, &h)) else {
                continue;
            };
            if let Some(target) = normalize(&target) {
                if !own.contains(&target) {
                    missing.push(target);
                }
            }
        }
        if !missing.is_empty() {
            push(
                out,
                "CRAWL_PAGINATION_NOT_LINKED",
                SignalSeverity::Warn,
                false,
                Some(&page.url),
                format!(
                    "rel=next/prev points at {} but no link on this page goes there",
                    sample(&missing)
                ),
            );
        }
    }
}

/// Internal link targets that robots.txt disallows for Googlebot, so no crawler would fetch them.
fn robots_blocked_links(inputs: &SiteInputs, index: &Index, out: &mut Vec<Finding>) {
    let blocked: BTreeSet<String> = inputs
        .link_targets
        .iter()
        .filter(|t| index.blocked(&t.url))
        .map(|t| t.url.clone())
        .collect();
    if blocked.is_empty() {
        return;
    }
    let list: Vec<String> = blocked.into_iter().collect();
    push(
        out,
        "CRAWL_ROBOTS_BLOCKED_LINK",
        SignalSeverity::Warn,
        false,
        None,
        format!(
            "{} internal link target(s) are disallowed by robots.txt: {}",
            list.len(),
            sample(&list)
        ),
    );
}
