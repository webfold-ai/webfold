//! The page-to-page link graph of a crawl: followed internal links between crawled pages, click
//! depth from the start page, and the internal link score.
//!
//! The rules in `crate::seo_rules::links` keep their own copy of this computation private. This
//! module repeats the same formula so the page table can show the value for every page: a
//! PageRank with damping 0.85 over followed internal links (nofollow and self-links excluded),
//! 30 iterations, dangling pages spread their rank evenly, and the best page scores 100.

use std::collections::{BTreeSet, VecDeque};

use crate::crawl_plan::{host_of, normalize, resolve};
use crate::seo_audit::SiteInputs;

const DAMPING: f64 = 0.85;
const ITERATIONS: usize = 30;

/// Adjacency between the crawled pages, by index into `SiteInputs::pages`.
pub struct Graph {
    /// Normalised URL of each page; `None` when the URL does not normalise.
    pub keys: Vec<Option<String>>,
    /// Followed internal links out of each page, deduplicated and sorted.
    pub out: Vec<Vec<usize>>,
    /// Pages that link to each page (distinct sources, self-links excluded).
    pub sources: Vec<BTreeSet<usize>>,
    /// Index of the start page among the crawled pages, when it was crawled.
    pub start: Option<usize>,
}

/// Build the graph from the crawled HTML.
pub fn build(inputs: &SiteInputs) -> Graph {
    let n = inputs.pages.len();
    let keys: Vec<Option<String>> = inputs.pages.iter().map(|p| normalize(&p.url)).collect();
    let index: std::collections::HashMap<&str, usize> = keys
        .iter()
        .enumerate()
        .filter_map(|(i, k)| k.as_deref().map(|k| (k, i)))
        .collect();
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut sources: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for (i, page) in inputs.pages.iter().enumerate() {
        let Some(own) = keys[i].as_deref() else {
            continue;
        };
        let host = host_of(&page.url);
        for attrs in super::html::tags(&page.html, "a") {
            let rel = super::html::attr(&attrs, "rel").unwrap_or("");
            if rel
                .split_ascii_whitespace()
                .any(|r| r.eq_ignore_ascii_case("nofollow"))
            {
                continue;
            }
            let Some(href) = super::html::attr(&attrs, "href") else {
                continue;
            };
            let Some(target) = resolve(&page.url, href) else {
                continue;
            };
            if host_of(&target) != host {
                continue;
            }
            let Some(&j) = normalize(&target).as_deref().and_then(|k| index.get(k)) else {
                continue;
            };
            if j == i || target.is_empty() || own.is_empty() {
                continue;
            }
            out[i].push(j);
            sources[j].insert(i);
        }
    }
    for list in &mut out {
        list.sort_unstable();
        list.dedup();
    }
    let start = inputs
        .pages
        .iter()
        .position(|p| normalize(&p.url) == normalize(&inputs.start_url));
    Graph {
        keys,
        out,
        sources,
        start,
    }
}

/// Breadth-first click depth of each page from the start page; `None` when unreachable.
pub fn click_depth(graph: &Graph) -> Vec<Option<u32>> {
    let mut depth = vec![None; graph.out.len()];
    let Some(start) = graph.start else {
        return depth;
    };
    depth[start] = Some(0);
    let mut queue = VecDeque::from([start]);
    while let Some(i) = queue.pop_front() {
        let d = depth[i].unwrap_or(0);
        for &j in &graph.out[i] {
            if depth[j].is_none() {
                depth[j] = Some(d + 1);
                queue.push_back(j);
            }
        }
    }
    depth
}

/// The internal link score of each page on a 0 to 100 scale, the best page at 100.
pub fn link_scores(graph: &Graph) -> Vec<f64> {
    let n = graph.out.len();
    if n == 0 {
        return Vec::new();
    }
    let nf = n as f64;
    let mut rank = vec![1.0 / nf; n];
    for _ in 0..ITERATIONS {
        let mut next = vec![(1.0 - DAMPING) / nf; n];
        let mut dangling = 0.0;
        for (i, targets) in graph.out.iter().enumerate() {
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
        return vec![0.0; n];
    }
    rank.iter().map(|r| r / best * 100.0).collect()
}
