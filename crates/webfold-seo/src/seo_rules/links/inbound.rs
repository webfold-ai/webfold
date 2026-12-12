//! Internal link strength. `LINK_LOW_INTERNAL_COUNT` reads one page's outgoing links. The
//! `LINK_EQUITY_LOW` score is RustySEO's Link Score: a PageRank over the links between crawled pages
//! on a logarithmic 1-100 scale (see `link_scores`). It judges only pages with two or more followed
//! inbound links: fewer is already reported by the orphan and weak-inbound rules.

use std::collections::BTreeSet;

use super::facts;
use super::{flag, internal_edges, noindex, Parsed, Site};
use crate::seo_audit::Finding;

/// Pages scoring under this on the 1-100 scale have weak internal link equity.
const EQUITY_PASS: u32 = 40;
const DAMPING: f64 = 0.85;
const ITERATIONS: usize = 10;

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
    // Unique links between crawled pages, self-links left out: (source, target, nofollow).
    let mut edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut followed: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (i, p) in site.pages.iter().enumerate() {
        let Some(own) = keys[i].as_ref() else {
            continue;
        };
        for e in internal_edges(p) {
            if &e.to == own {
                continue;
            }
            let Some(&j) = site.index.get(&e.to) else {
                continue;
            };
            edges.insert((i, j));
            if !e.nofollow {
                followed.insert((i, j));
            }
        }
    }
    let Some(scores) = link_scores(n, &edges, &followed) else {
        return;
    };
    let mut followed_in = vec![0usize; n];
    for &(_, j) in &followed {
        followed_in[j] += 1;
    }
    let start = site.start_key();
    for (i, p) in site.pages.iter().enumerate() {
        if start.as_deref() == keys[i].as_deref() || noindex(p.page) {
            continue;
        }
        if followed_in[i] < 2 {
            continue;
        }
        let Some(score) = scores[i] else {
            continue;
        };
        if score < EQUITY_PASS {
            let message = format!(
                "Internal link score {score} of 100 (modelled from the links between the pages of this crawl, on a logarithmic scale from the weakest page at 1 to the strongest at 100; passes at {EQUITY_PASS})"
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

/// The 1-100 link score of each page, as RustySEO computes it (`link_score.rs`): a page is scored when some page
/// links to it; score flows along unique links between scored pages for ten rounds with damping 0.85; a nofollow
/// link counts among its source's outlinks and passes nothing on; and the raw scores are put on a logarithmic scale
/// where the lowest is 1 and the highest is 100. `None` for a page nothing links to, and for the whole site when no
/// page is scored. Redirects and canonical targets are not folded into their targets here: the crawl's pages are
/// the final documents.
pub(crate) fn link_scores(
    n: usize,
    edges: &BTreeSet<(usize, usize)>,
    followed: &BTreeSet<(usize, usize)>,
) -> Option<Vec<Option<u32>>> {
    let mut eligible = vec![false; n];
    for &(_, j) in edges {
        eligible[j] = true;
    }
    let count = eligible.iter().filter(|e| **e).count();
    if count == 0 {
        return None;
    }
    let mut outlinks = vec![0usize; n];
    let mut inbound: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(i, j) in edges {
        if !eligible[i] || !eligible[j] {
            continue;
        }
        outlinks[i] += 1;
        if followed.contains(&(i, j)) {
            inbound[j].push(i);
        }
    }
    let nf = count as f64;
    let mut scores = vec![1.0 / nf; n];
    for _ in 0..ITERATIONS {
        let mut next = vec![0.0; n];
        for j in (0..n).filter(|j| eligible[*j]) {
            let total: f64 = inbound[j]
                .iter()
                .map(|&i| scores[i] / outlinks[i].max(1) as f64)
                .sum();
            next[j] = (1.0 - DAMPING) / nf + DAMPING * total;
        }
        scores = next;
    }
    let logs: Vec<Option<f64>> = (0..n)
        .map(|i| eligible[i].then(|| scores[i].max(f64::MIN_POSITIVE).ln()))
        .collect();
    let min = logs.iter().flatten().copied().fold(f64::MAX, f64::min);
    let max = logs.iter().flatten().copied().fold(f64::MIN, f64::max);
    let range = max - min;
    Some(
        logs.into_iter()
            .map(|l| {
                l.map(|l| {
                    let normalised = if range > 0.0 { (l - min) / range } else { 1.0 };
                    (1 + (normalised * 99.0).round() as u32).min(100)
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(pairs: &[(usize, usize)]) -> BTreeSet<(usize, usize)> {
        pairs.iter().copied().collect()
    }

    #[test]
    fn the_scale_is_logarithmic_from_one_to_one_hundred() {
        // 0 is the hub: it links to 1, 2 and 3, and all three link back. 1 and 2 also link to 3.
        let edges = set(&[
            (0, 1),
            (0, 2),
            (0, 3),
            (1, 0),
            (2, 0),
            (3, 0),
            (1, 3),
            (2, 3),
        ]);
        let scores = link_scores(4, &edges, &edges).expect("scored");
        assert_eq!(scores[0], Some(100));
        // 1 and 2 are the weakest and sit at the bottom of the scale; 3 is between them and the hub.
        assert_eq!(scores[1], Some(1));
        assert_eq!(scores[2], Some(1));
        let three = scores[3].expect("scored");
        assert!(three > 1 && three < 100, "{three}");
    }

    #[test]
    fn a_page_nothing_links_to_has_no_score_and_a_nofollow_link_passes_nothing() {
        // 0 -> 1 (followed), 0 -> 2 (nofollow), 1 -> 0, 2 -> 0. Page 3 is linked by nobody.
        let edges = set(&[(0, 1), (0, 2), (1, 0), (2, 0), (3, 0)]);
        let followed = set(&[(0, 1), (1, 0), (2, 0), (3, 0)]);
        let scores = link_scores(4, &edges, &followed).expect("scored");
        assert_eq!(scores[3], None);
        // The nofollow link still counts among page 0's outlinks, so page 1 gets half of its score, and page 2,
        // which receives nothing, is the weakest.
        assert_eq!(scores[2], Some(1));
        assert!(scores[1].expect("scored") > 1);
    }

    #[test]
    fn no_links_means_no_scores() {
        assert!(link_scores(3, &BTreeSet::new(), &BTreeSet::new()).is_none());
    }
}
