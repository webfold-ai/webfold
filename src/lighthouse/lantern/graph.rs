//! The page dependency graph, built from webfold's requests and main-thread tasks as Lantern's
//! `PageDependencyGraph` builds it from a trace, and the masks the metrics simulate over it.
//!
//! Nodes live in one arena. A metric's graph is a boolean mask over the arena: the source's
//! `cloneWithRelationships` keeps the nodes a predicate selects plus everything they depend on,
//! and a mask over the full graph expresses exactly that.

use std::collections::{BTreeMap, BTreeSet};

use crate::lighthouse::artifacts::MainThreadTask;

use super::network_analyzer::{Level, Record, Resource};

/// Main-thread tasks shorter than this are not modelled.
const MIN_CPU_TASK_MS: f64 = 10.0;
/// A task may start this long before the request it is attributed to ended.
const URL_LINK_SLACK_MS: f64 = -100.0;
/// Longest task the Interactive metric treats as not critical, in milliseconds.
pub(super) const CRITICAL_CPU_TASK_MS: f64 = 20.0;

/// What a graph node stands for: a request (by record index) or a main-thread task (by task
/// index).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Network(usize),
    Cpu(usize),
}

#[derive(Debug, Clone)]
pub(super) struct Node {
    pub kind: Kind,
    /// Simulated times are not known here; these are the observed page times, in milliseconds.
    pub start: f64,
    pub end: f64,
    /// Nodes this one waits for.
    pub deps: Vec<usize>,
    /// Nodes that wait for this one.
    pub dependents: Vec<usize>,
    pub main_document: bool,
    /// The task did layout work (its group is style and layout, or it forced a reflow).
    pub did_layout: bool,
    /// The task group (CPU nodes only).
    pub group: &'static str,
    /// The script or document the task is attributed to (CPU nodes only).
    pub url: Option<String>,
}

impl Node {
    fn network(record: usize, rec: &Record) -> Self {
        Self {
            kind: Kind::Network(record),
            start: rec.start,
            end: rec.end,
            deps: Vec::new(),
            dependents: Vec::new(),
            main_document: false,
            did_layout: false,
            group: "",
            url: None,
        }
    }

    fn cpu(task: usize, source: &MainThreadTask) -> Self {
        Self {
            kind: Kind::Cpu(task),
            start: source.start_ms,
            end: source.start_ms + source.duration_ms,
            deps: Vec::new(),
            dependents: Vec::new(),
            main_document: false,
            did_layout: source.group == "styleLayout" || source.forced_reflow,
            group: source.group,
            url: source.url.clone(),
        }
    }

    pub(super) fn duration(&self) -> f64 {
        self.end - self.start
    }

    pub(super) fn is_cpu(&self) -> bool {
        matches!(self.kind, Kind::Cpu(_))
    }
}

#[derive(Debug, Clone)]
pub(super) struct Graph {
    pub nodes: Vec<Node>,
    pub root: usize,
    /// Node index of each record, when the record is in the graph.
    pub network_node: Vec<Option<usize>>,
}

/// Which network requests count as render blocking when a first-paint graph is cut at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Treat {
    /// Blocking priority and not evaluated by a script (the optimistic FCP).
    OptimisticFcp,
    /// Blocking priority (the pessimistic FCP).
    PessimisticFcp,
    /// Every request (the pessimistic LCP).
    AnyNetwork,
    /// Every request except low-priority images (the LCP fallback).
    NotLowPriorityImage,
}

/// The largest-contentful-paint facts the LCP graphs need.
#[derive(Debug, Clone, Default)]
pub(super) struct LcpFacts {
    /// `image` or `text`.
    pub kind: String,
    /// The request that drew the element, when it was an image.
    pub request: Option<usize>,
}

/// Build the graph from webfold's facts. Records that are data URLs, video or removed by a
/// what-if are left out; the rest become network nodes, tasks of at least 10 ms become CPU nodes.
pub(super) fn build(
    records: &[Record],
    tasks: &[MainThreadTask],
    requested_url: &str,
    main_document_url: &str,
) -> Result<Graph, String> {
    let mut nodes: Vec<Node> = Vec::new();
    let mut network_node: Vec<Option<usize>> = vec![None; records.len()];
    for (id, rec) in records.iter().enumerate() {
        if !rec.in_graph() {
            continue;
        }
        network_node[id] = Some(nodes.len());
        nodes.push(Node::network(id, rec));
    }

    let mut cpu_order: Vec<usize> = (0..tasks.len())
        .filter(|&j| tasks[j].duration_ms >= MIN_CPU_TASK_MS)
        .collect();
    cpu_order.sort_by(|&a, &b| tasks[a].start_ms.total_cmp(&tasks[b].start_ms));
    for j in cpu_order {
        nodes.push(Node::cpu(j, &tasks[j]));
    }

    let root_record = records
        .iter()
        .position(|r| same_url(&r.url, requested_url))
        .ok_or("the requested URL has no network request")?;
    let root = network_node
        .get(root_record)
        .copied()
        .flatten()
        .ok_or("the root request is not in the graph")?;

    let main_record = records
        .iter()
        .enumerate()
        .rev()
        .find(|(_, r)| {
            r.resource == Resource::Document && !r.failed && same_url(&r.url, main_document_url)
        })
        .map(|(i, _)| i)
        .ok_or("the main document request was not found")?;
    let main_node = network_node
        .get(main_record)
        .copied()
        .flatten()
        .ok_or("the main document request is not in the graph")?;
    nodes[main_node].main_document = true;

    let mut g = Graph {
        nodes,
        root,
        network_node,
    };
    link_network_nodes(&mut g, records);
    link_cpu_nodes(&mut g, records);
    Ok(g)
}

/// Initiator edges, then the root fallback, then redirect edges, as the source orders them.
fn link_network_nodes(g: &mut Graph, records: &[Record]) {
    let n = g.nodes.len();
    let root = g.root;
    for i in 0..n {
        let Kind::Network(r) = g.nodes[i].kind else {
            continue;
        };
        if i == root {
            continue;
        }
        let direct = records[r]
            .initiator
            .and_then(|init| g.network_node.get(init).copied().flatten())
            .unwrap_or(root);
        if g.nodes[direct].start <= g.nodes[i].start {
            g.add_dep(i, direct);
        }
        if g.nodes[i].deps.is_empty() && g.nodes[root].start <= g.nodes[i].start {
            g.add_dep(i, root);
        }
    }

    let mut redirect_source: Vec<Option<usize>> = vec![None; records.len()];
    for rec in records {
        if let Some(slot) = rec
            .redirect_to
            .and_then(|dest| redirect_source.get_mut(dest))
        {
            *slot = Some(rec.id);
        }
    }
    for (id, source) in redirect_source.iter().enumerate() {
        let (Some(from), Some(to)) = (
            *source,
            g.network_node.get(id).copied().flatten(),
        ) else {
            continue;
        };
        if let Some(from_node) = g.network_node.get(from).copied().flatten() {
            g.add_dep(to, from_node);
        }
    }
}

/// URL attribution, the request-start rule, and the root fallback for each CPU node.
///
/// Webfold has no per-event trace data. A task is attributed to the request whose URL it names,
/// the nearest finished request before its end wins (Lantern's rule). The source's
/// `ResourceSendRequest` link is approximated by the task that is running when a request with no
/// known initiator starts; the source only links XHR, fetch and script requests, and so does this.
/// Timers, frames and stack traces are not in webfold's facts and are not linked.
fn link_cpu_nodes(g: &mut Graph, records: &[Record]) {
    let n = g.nodes.len();
    let root = g.root;
    let mut url_nodes: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for i in 0..n {
        if let Kind::Network(r) = g.nodes[i].kind {
            url_nodes.entry(records[r].url.clone()).or_default().push(i);
        }
    }
    let unlinked_requests: Vec<usize> = (0..n)
        .filter(|&i| {
            let Kind::Network(r) = g.nodes[i].kind else {
                return false;
            };
            i != root
                && records[r].initiator.is_none()
                && matches!(
                    records[r].resource,
                    Resource::Xhr | Resource::Fetch | Resource::Script
                )
        })
        .collect();
    let cpu_nodes: Vec<usize> = (0..n).filter(|&i| g.nodes[i].is_cpu()).collect();

    for &c in &cpu_nodes {
        if let Some(url) = g.nodes[c].url.clone() {
            if let Some(candidates) = url_nodes.get(&url) {
                let c_start = g.nodes[c].start;
                let mut best: Option<(usize, f64)> = None;
                for &cand in candidates {
                    if c_start <= g.nodes[cand].start {
                        continue;
                    }
                    let distance = c_start - g.nodes[cand].end;
                    if distance < URL_LINK_SLACK_MS {
                        continue;
                    }
                    best = match best {
                        Some((_, d)) if d <= distance => best,
                        _ => Some((cand, distance)),
                    };
                }
                if let Some((cand, _)) = best {
                    g.add_dep(c, cand);
                }
            }
        }

        let (c_start, c_end) = (g.nodes[c].start, g.nodes[c].end);
        for &u in &unlinked_requests {
            let s = g.nodes[u].start;
            if c_start < s && s <= c_end {
                g.add_dep(u, c);
            }
        }

        if g.nodes[c].deps.is_empty() && g.nodes[root].start <= g.nodes[c].start {
            g.add_dep(c, root);
        }
    }
}

pub(super) fn same_url(a: &str, b: &str) -> bool {
    strip_fragment(a) == strip_fragment(b)
}

fn strip_fragment(url: &str) -> &str {
    url.split_once('#').map_or(url, |(before, _)| before)
}

pub(super) fn record_of<'a>(records: &'a [Record], node: &Node) -> Option<&'a Record> {
    match node.kind {
        Kind::Network(r) => records.get(r),
        Kind::Cpu(_) => None,
    }
}

fn render_blocking_priority(rec: &Record) -> bool {
    if rec.deferred {
        return false;
    }
    rec.render_blocking
        || rec.priority == Level::VeryHigh
        || (rec.priority == Level::High
            && matches!(rec.resource, Resource::Script | Resource::Document))
}

fn treats(treat: Treat, rec: &Record) -> bool {
    match treat {
        Treat::OptimisticFcp => render_blocking_priority(rec) && !rec.from_script,
        Treat::PessimisticFcp => render_blocking_priority(rec),
        Treat::AnyNetwork => true,
        Treat::NotLowPriorityImage => !rec.is_low_priority_image(),
    }
}

impl Graph {
    /// True when `from` depends on `target`, directly or through other nodes.
    pub(super) fn depends_on(&self, from: usize, target: usize) -> bool {
        let mut seen = vec![false; self.nodes.len()];
        let mut stack = vec![from];
        while let Some(v) = stack.pop() {
            if v == target {
                return true;
            }
            if std::mem::replace(&mut seen[v], true) {
                continue;
            }
            stack.extend(self.nodes[v].deps.iter().copied());
        }
        false
    }

    /// Make `node` wait for `dep`. Skipped when it is already so, or when it would close a cycle.
    fn add_dep(&mut self, node: usize, dep: usize) {
        if node == dep || self.nodes[node].deps.contains(&dep) {
            return;
        }
        if self.depends_on(dep, node) {
            return;
        }
        self.nodes[node].deps.push(dep);
        self.nodes[dep].dependents.push(node);
    }

    /// The nodes a traversal from the root reaches through dependents, inside `mask`, in
    /// breadth-first order.
    pub(super) fn traversal(&self, mask: &[bool]) -> Vec<usize> {
        let n = self.nodes.len();
        let mut order = Vec::new();
        if !mask.get(self.root).copied().unwrap_or(false) {
            return order;
        }
        let mut visited = vec![false; n];
        visited[self.root] = true;
        order.push(self.root);
        let mut head = 0;
        while head < order.len() {
            let v = order[head];
            head += 1;
            for &d in &self.nodes[v].dependents {
                if mask.get(d).copied().unwrap_or(false) && !visited[d] {
                    visited[d] = true;
                    order.push(d);
                }
            }
        }
        order
    }

    pub(super) fn mask_of(&self, indices: &[usize]) -> Vec<bool> {
        let mut mask = vec![false; self.nodes.len()];
        for &i in indices {
            mask[i] = true;
        }
        mask
    }

    pub(super) fn reachable(&self) -> Vec<bool> {
        let all = vec![true; self.nodes.len()];
        self.mask_of(&self.traversal(&all))
    }

    /// The nodes `start` depends on, transitively, including `start`.
    pub(super) fn dependency_closure(&self, start: usize) -> Vec<usize> {
        let mut seen = vec![false; self.nodes.len()];
        let mut out = Vec::new();
        let mut stack = vec![start];
        while let Some(v) = stack.pop() {
            if std::mem::replace(&mut seen[v], true) {
                continue;
            }
            out.push(v);
            stack.extend(self.nodes[v].deps.iter().copied());
        }
        out
    }

    /// The seeds, every node they depend on, and the root: the source's clone with relationships.
    pub(super) fn closure_with_root(&self, seeds: &[bool]) -> Vec<bool> {
        let mut stack: Vec<usize> = seeds
            .iter()
            .enumerate()
            .filter(|(_, &keep)| keep)
            .map(|(i, _)| i)
            .collect();
        stack.push(self.root);
        let mut mask = vec![false; self.nodes.len()];
        while let Some(v) = stack.pop() {
            if std::mem::replace(&mut mask[v], true) {
                continue;
            }
            stack.extend(self.nodes[v].deps.iter().copied());
        }
        mask
    }
}

/// The FCP graph: render-blocking requests and tasks up to the cutoff, with the requests that
/// ended after it removed except the main document.
pub(super) fn first_paint_mask(
    g: &Graph,
    records: &[Record],
    cutoff: f64,
    treat: Treat,
    layout_cpu_extra: bool,
) -> Vec<bool> {
    let n = g.nodes.len();
    let reach = g.reachable();

    let mut cpu_before: Vec<usize> = (0..n)
        .filter(|&i| reach[i] && g.nodes[i].is_cpu() && g.nodes[i].start <= cutoff)
        .collect();
    cpu_before.sort_by(|&a, &b| g.nodes[a].start.total_cmp(&g.nodes[b].start));

    let mut script_cpu: BTreeMap<String, usize> = BTreeMap::new();
    for i in 0..n {
        if !reach[i] || g.nodes[i].group != "scriptEvaluation" {
            continue;
        }
        let Some(url) = g.nodes[i].url.clone() else {
            continue;
        };
        let keep_previous = script_cpu
            .get(&url)
            .is_some_and(|&prev| g.nodes[prev].start <= g.nodes[i].start);
        if !keep_previous {
            script_cpu.insert(url, i);
        }
    }

    let mut possibly_blocking: BTreeSet<String> = BTreeSet::new();
    for i in 0..n {
        if !reach[i] {
            continue;
        }
        let node = &g.nodes[i];
        let Some(rec) = record_of(records, node) else {
            continue;
        };
        if rec.resource == Resource::Script && node.end <= cutoff && treats(treat, rec) {
            possibly_blocking.insert(rec.url.clone());
        }
    }

    let mut definitely_not: BTreeSet<String> = BTreeSet::new();
    let mut blocking_cpu: BTreeSet<usize> = BTreeSet::new();
    for url in &possibly_blocking {
        match script_cpu.get(url) {
            None => {}
            Some(&cpu) if cpu_before.contains(&cpu) => {
                blocking_cpu.insert(cpu);
            }
            Some(_) => {
                definitely_not.insert(url.clone());
            }
        }
    }

    // Webfold has no Layout, Paint or ParseHTML events, so the first task of each kind is found by
    // its group: styleLayout (or a forced reflow), paintCompositeRender and parseHTML.
    let first_of = |pred: &dyn Fn(&Node) -> bool| cpu_before.iter().copied().find(|&i| pred(&g.nodes[i]));
    for found in [
        first_of(&|node| node.did_layout),
        first_of(&|node| node.group == "paintCompositeRender"),
        first_of(&|node| node.group == "parseHTML"),
    ]
    .into_iter()
    .flatten()
    {
        blocking_cpu.insert(found);
    }
    if layout_cpu_extra {
        for &i in &cpu_before {
            if g.nodes[i].did_layout {
                blocking_cpu.insert(i);
            }
        }
    }

    let mut seeds = vec![false; n];
    for i in 0..n {
        if !reach[i] {
            continue;
        }
        let node = &g.nodes[i];
        match record_of(records, node) {
            Some(rec) => {
                let ended_after = node.end > cutoff || node.start > cutoff;
                if (ended_after && !node.main_document) || definitely_not.contains(&rec.url) {
                    continue;
                }
                seeds[i] = treats(treat, rec);
            }
            None => seeds[i] = blocking_cpu.contains(&i),
        }
    }
    g.closure_with_root(&seeds)
}

pub(super) fn fcp_mask(g: &Graph, records: &[Record], fcp_ms: f64, optimistic: bool) -> Vec<bool> {
    let treat = if optimistic {
        Treat::OptimisticFcp
    } else {
        Treat::PessimisticFcp
    };
    first_paint_mask(g, records, fcp_ms, treat, false)
}

fn is_same_frame_text(lcp: &LcpFacts, lcp_ms: f64, fcp_ms: f64) -> bool {
    // Lantern compares the two timestamps to 10 microseconds.
    lcp.kind == "text" && (lcp_ms - fcp_ms).abs() <= 0.01
}

fn find_lcp_node(
    g: &Graph,
    records: &[Record],
    reach: &[bool],
    lcp_ms: f64,
    lcp: &LcpFacts,
) -> Option<usize> {
    if lcp.kind != "image" {
        return None;
    }
    let request = lcp.request?;
    let mut best: Option<usize> = None;
    for i in 0..g.nodes.len() {
        if !reach[i] {
            continue;
        }
        let node = &g.nodes[i];
        let Some(rec) = record_of(records, node) else {
            continue;
        };
        if rec.id != request || rec.redirect_to.is_some() || rec.failed {
            continue;
        }
        if node.start > lcp_ms || node.end < 0.0 {
            continue;
        }
        best = match best {
            Some(b) if g.nodes[b].end <= node.end => best,
            _ => Some(i),
        };
    }
    best
}

pub(super) fn lcp_optimistic_mask(
    g: &Graph,
    records: &[Record],
    lcp_ms: f64,
    fcp_ms: f64,
    lcp: &LcpFacts,
) -> Result<Vec<bool>, String> {
    if is_same_frame_text(lcp, lcp_ms, fcp_ms) {
        return Ok(fcp_mask(g, records, fcp_ms, true));
    }
    let reach = g.reachable();
    let Some(lcp_node) = find_lcp_node(g, records, &reach, lcp_ms, lcp) else {
        return Ok(first_paint_mask(
            g,
            records,
            lcp_ms,
            Treat::NotLowPriorityImage,
            false,
        ));
    };
    let n = g.nodes.len();
    let fcp = fcp_mask(g, records, fcp_ms, true);
    let mut seeds = g.mask_of(&g.traversal(&fcp));
    seeds[lcp_node] = true;

    // The scripts the LCP element's request depends on: the tasks that ran them are critical too.
    let mut scripts: BTreeSet<String> = BTreeSet::new();
    for i in g.dependency_closure(lcp_node) {
        if let Some(rec) = record_of(records, &g.nodes[i]) {
            if rec.resource == Resource::Script {
                scripts.insert(rec.url.clone());
            }
        }
    }
    let lcp_start = g.nodes[lcp_node].start;
    for i in 0..n {
        if !reach[i] || g.nodes[i].group != "scriptEvaluation" || g.nodes[i].start > lcp_start {
            continue;
        }
        if g.nodes[i].url.as_ref().is_some_and(|u| scripts.contains(u)) {
            seeds[i] = true;
        }
    }
    Ok(g.closure_with_root(&seeds))
}

pub(super) fn lcp_pessimistic_mask(
    g: &Graph,
    records: &[Record],
    lcp_ms: f64,
    fcp_ms: f64,
    lcp: &LcpFacts,
) -> Vec<bool> {
    if is_same_frame_text(lcp, lcp_ms, fcp_ms) {
        return fcp_mask(g, records, fcp_ms, false);
    }
    first_paint_mask(g, records, lcp_ms, Treat::AnyNetwork, true)
}

/// The Interactive graph: long tasks and the high-priority, non-image requests, with their
/// dependencies.
pub(super) fn tti_optimistic_mask(g: &Graph, records: &[Record]) -> Vec<bool> {
    let n = g.nodes.len();
    let reach = g.reachable();
    let mut seeds = vec![false; n];
    for i in 0..n {
        if !reach[i] {
            continue;
        }
        let node = &g.nodes[i];
        seeds[i] = match record_of(records, node) {
            None => node.duration() > CRITICAL_CPU_TASK_MS,
            Some(rec) => {
                rec.resource != Resource::Image
                    && (rec.resource == Resource::Script
                        || matches!(rec.priority, Level::High | Level::VeryHigh))
            }
        };
    }
    g.closure_with_root(&seeds)
}
