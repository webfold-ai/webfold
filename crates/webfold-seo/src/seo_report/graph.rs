//! The page-to-page link graph of a crawl: followed internal links between crawled pages, click
//! depth from the start page, and the internal link score.
//!
//! The link score is the one the `LINK_EQUITY_LOW` rule judges (`crate::seo_rules::links::inbound`,
//! RustySEO's Link Score): the page table shows it for every page some crawled page links to.

use std::collections::{BTreeSet, VecDeque};

use crate::crawl_plan::{host_of, normalize, resolve};
use crate::seo_audit::SiteInputs;

/// Adjacency between the crawled pages, by index into `SiteInputs::pages`.
pub struct Graph {
    /// Normalised URL of each page; `None` when the URL does not normalise.
    pub keys: Vec<Option<String>>,
    /// Followed internal links out of each page, deduplicated and sorted.
    pub out: Vec<Vec<usize>>,
    /// Pages that link to each page (distinct sources, self-links excluded).
    pub sources: Vec<BTreeSet<usize>>,
    /// Every internal link between two crawled pages, nofollow ones included, as (source, target).
    pub links: BTreeSet<(usize, usize)>,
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
    let mut links: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (i, page) in inputs.pages.iter().enumerate() {
        let Some(own) = keys[i].as_deref() else {
            continue;
        };
        let host = host_of(&page.url);
        for attrs in super::html::tags(&page.html, "a") {
            let rel = super::html::attr(&attrs, "rel").unwrap_or("");
            let nofollow = rel
                .split_ascii_whitespace()
                .any(|r| r.eq_ignore_ascii_case("nofollow"));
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
            links.insert((i, j));
            if nofollow {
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
        links,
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

/// The internal link score of each page on the rule's 1 to 100 scale. `None` for a page no crawled page links to.
pub fn link_scores(graph: &Graph) -> Vec<Option<f64>> {
    let n = graph.out.len();
    let followed: BTreeSet<(usize, usize)> = graph
        .out
        .iter()
        .enumerate()
        .flat_map(|(i, targets)| targets.iter().map(move |&j| (i, j)))
        .collect();
    match crate::seo_rules::links::inbound::link_scores(n, &graph.links, &followed) {
        Some(scores) => scores.into_iter().map(|s| s.map(f64::from)).collect(),
        None => vec![None; n],
    }
}
