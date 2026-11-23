//! Internal link strength. `LINK_LOW_INTERNAL_COUNT` reads one page's outgoing links. The
//! `LINK_EQUITY_LOW` score is a PageRank over the followed internal links between crawled pages,
//! scaled so the best page scores 100. It judges only pages with two or more followed inbound links:
//! fewer is already reported by the orphan and weak-inbound rules.

use std::collections::BTreeSet;

use super::facts;
use super::{flag, internal_edges, noindex, Parsed, Site};
use crate::seo_audit::Finding;

/// Pages scoring under this on the 1-100 scale have weak internal link equity.
const EQUITY_PASS: f64 = 40.0;
const DAMPING: f64 = 0.85;
const ITERATIONS: usize = 30;

/// A page with one to four distinct internal targets. A page with none is the dead-end rule's.
pub(super) fn page_checks(p: &Parsed, out: &mut Vec<Finding>) {
    let url = p.page.url.as_str();
    if url.contains('?') || url.contains('#') {
        return;
    }
    let own = p.key();
    let targets: BTreeSet<String> = internal_edges(p)
        .into_iter()
        .filter(|e| Some(&e.to) != own.as_ref())
        .map(|e| e.to)
        .collect();
    let count = targets.len();
    if (1..5).contains(&count) {
        let message = format!("Page has {count} distinct internal link target(s) (fewer than 5)");
        out.push(flag(
            "links",
            "LINK_LOW_INTERNAL_COUNT",
            message,
            Some(url),
            false,
        ));
    }
}

pub(super) fn site_checks(site: &Site, out: &mut Vec<Finding>) {
    if facts::crawl_capped(site.inputs) || site.pages.len() < 3 {
        return;
    }
    let n = site.pages.len();
    let keys: Vec<Option<String>> = site.pages.iter().map(|p| p.key()).collect();
    // Followed links between crawled pages, as adjacency lists of page indexes.
    let mut out_links: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_sources: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for (i, p) in site.pages.iter().enumerate() {
        let Some(own) = keys[i].as_ref() else {
            continue;
        };
        for e in internal_edges(p) {
            if e.nofollow || &e.to == own {
                continue;
            }
            let Some(&j) = site.index.get(&e.to) else {
                continue;
            };
            out_links[i].push(j);
            in_sources[j].insert(i);
        }
    }
    for list in &mut out_links {
        list.sort_unstable();
        list.dedup();
    }

    let nf = n as f64;
    let mut rank = vec![1.0 / nf; n];
    for _ in 0..ITERATIONS {
        let mut next = vec![(1.0 - DAMPING) / nf; n];
        let mut dangling = 0.0;
        for (i, targets) in out_links.iter().enumerate() {
            if targets.is_empty() {
                dangling += rank[i];
            } else {
                let share = DAMPING * rank[i] / targets.len() as f64;
                for &j in targets {
                    next[j] += share;
                }
            }
        }
        let spread = DAMPING * dangling / nf;
        for value in &mut next {
            *value += spread;
        }
        rank = next;
    }
    let best = rank.iter().copied().fold(0.0_f64, f64::max);
    if best <= 0.0 {
        return;
    }
    let start = site.start_key();
    for (i, p) in site.pages.iter().enumerate() {
        if start.as_deref() == keys[i].as_deref() || noindex(p.page) {
            continue;
        }
        if in_sources[i].len() < 2 {
            continue;
        }
        let score = rank[i] / best * 100.0;
        if score < EQUITY_PASS {
            let message = format!(
                "Internal link score {score:.0} of 100 (modelled from followed links in this crawl; passes at {EQUITY_PASS:.0})"
            );
            out.push(flag(
                "links",
                "LINK_EQUITY_LOW",
                message,
                Some(p.page.url.as_str()),
                false,
            ));
        }
    }
}
