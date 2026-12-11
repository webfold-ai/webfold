//! The load simulator: replays a graph over the connection pool, slow start and DNS, advancing
//! time to the next node completion until the graph is done.

use std::collections::BTreeMap;

use super::connection::{Dns, Pool, TCP_SEGMENT_BYTES};
use super::graph::{Graph, Kind, Node};
use super::network_analyzer::{Analysis, Level, Record};
use super::Throttling;

/// Requests in flight at once, at most.
const MAX_CONCURRENT_REQUESTS: f64 = 10.0;
/// Layout tasks run at half the CPU slowdown.
const LAYOUT_TASK_MULTIPLIER: f64 = 0.5;
/// A CPU task never takes longer than this in simulated time.
const MAX_CPU_TASK_MS: f64 = 10_000.0;
/// Loop bound: the simulation fails past this many completion steps.
const MAX_STEPS: usize = 100_000;

/// The conditions one simulation runs under.
#[derive(Debug, Clone)]
pub(super) struct SimOptions {
    pub rtt: f64,
    /// Bits per second.
    pub throughput: f64,
    pub cpu_multiplier: f64,
    pub max_concurrent: usize,
    pub additional_rtt: BTreeMap<String, f64>,
    pub server_response: BTreeMap<String, f64>,
}

impl SimOptions {
    /// The options Lantern builds for simulated throttling. Without an analysis the per-origin
    /// maps are empty, so the pool falls back to its defaults.
    pub(super) fn new(throttling: &Throttling, analysis: Option<&Analysis>) -> Self {
        let rtt = throttling.rtt_ms;
        let throughput = throttling.throughput_kbps * 1024.0;
        let bits_per_round_trip = (1000.0 / rtt) * TCP_SEGMENT_BYTES * 8.0;
        let saturating = (throughput / bits_per_round_trip).floor();
        let max_concurrent = saturating.min(MAX_CONCURRENT_REQUESTS).max(1.0) as usize;
        let (additional_rtt, server_response) = analysis
            .map(|a| (a.additional_rtt.clone(), a.server_response.clone()))
            .unwrap_or_default();
        Self {
            rtt,
            throughput,
            cpu_multiplier: throttling.cpu_slowdown_multiplier,
            max_concurrent,
            additional_rtt,
            server_response,
        }
    }
}

/// When a node ran, in simulated milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Timing {
    pub start: f64,
    pub end: f64,
}

impl Timing {
    pub(super) fn duration(&self) -> f64 {
        self.end - self.start
    }
}

/// The result of one simulation.
#[derive(Debug, Clone)]
pub(super) struct Run {
    /// When the last node finished.
    pub time_ms: f64,
    /// Per graph node index; None for nodes that did not run.
    pub timings: Vec<Option<Timing>>,
    /// The nodes that ran, by start time (ties in the order they became ready).
    pub order: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Waiting,
    Ready,
    Running,
    Done,
}

#[derive(Debug, Clone, Copy)]
struct State {
    phase: Phase,
    queued_at: f64,
    queued_once: bool,
    start: f64,
    end: f64,
    /// Time spent on the node so far.
    elapsed: f64,
    /// Time the node still needs, as last estimated.
    estimated: f64,
    /// Time the node ran past the last step it was given.
    overshoot: f64,
    bytes: f64,
}

impl State {
    fn new() -> Self {
        Self {
            phase: Phase::Waiting,
            queued_at: 0.0,
            queued_once: false,
            start: 0.0,
            end: 0.0,
            elapsed: 0.0,
            estimated: 0.0,
            overshoot: 0.0,
            bytes: 0.0,
        }
    }
}

/// Start position in the ready queue: a request is held back by its priority's penalty.
fn priority_penalty_ms(level: Level) -> f64 {
    match level {
        Level::VeryHigh => 0.0,
        Level::High => 250.0,
        Level::Medium => 500.0,
        Level::Low => 1000.0,
        Level::VeryLow => 2000.0,
    }
}

struct Sim<'a> {
    opts: &'a SimOptions,
    graph: &'a Graph,
    mask: &'a [bool],
    records: &'a [Record],
    pool: Pool,
    dns: Dns,
    states: Vec<State>,
    /// Ready nodes, sorted by start position.
    ready: Vec<usize>,
    /// Running nodes, in the order they started.
    running: Vec<usize>,
    queue_order: Vec<usize>,
    running_cpu: usize,
    running_net: usize,
}

impl Sim<'_> {
    fn position(&self, i: usize) -> f64 {
        let node = &self.graph.nodes[i];
        match node.kind {
            Kind::Cpu(_) => node.start,
            Kind::Network(r) => node.start + priority_penalty_ms(self.records[r].priority),
        }
    }

    fn mark_ready(&mut self, i: usize, queued: f64) {
        let first_time = !self.states[i].queued_once;
        self.states[i].phase = Phase::Ready;
        self.states[i].queued_at = queued;
        self.states[i].queued_once = true;
        if first_time {
            self.queue_order.push(i);
        }
        let p = self.position(i);
        let at = self.ready.partition_point(|&c| self.position(c) <= p);
        self.ready.insert(at, i);
    }

    /// Whether the node takes a slot that counts against the concurrency limit.
    fn takes_slot(&self, i: usize) -> bool {
        match self.graph.nodes[i].kind {
            Kind::Cpu(_) => true,
            Kind::Network(r) => !self.records[r].connectionless(),
        }
    }

    fn mark_running(&mut self, i: usize, t: f64) {
        self.ready.retain(|&c| c != i);
        self.running.push(i);
        if self.takes_slot(i) {
            match self.graph.nodes[i].kind {
                Kind::Cpu(_) => self.running_cpu += 1,
                Kind::Network(_) => self.running_net += 1,
            }
        }
        let st = &mut self.states[i];
        st.phase = Phase::Running;
        st.start = t;
        st.elapsed = 0.0;
        st.overshoot = 0.0;
        st.bytes = 0.0;
    }

    fn mark_done(&mut self, i: usize, t: f64) {
        self.running.retain(|&c| c != i);
        if self.takes_slot(i) {
            match self.graph.nodes[i].kind {
                Kind::Cpu(_) => self.running_cpu -= 1,
                Kind::Network(_) => self.running_net -= 1,
            }
        }
        self.states[i].phase = Phase::Done;
        self.states[i].end = t;

        let graph = self.graph;
        for &d in &graph.nodes[i].dependents {
            if !self.mask[d] || self.states[d].phase != Phase::Waiting {
                continue;
            }
            let all_done = graph.nodes[d]
                .deps
                .iter()
                .all(|&x| !self.mask[x] || self.states[x].phase == Phase::Done);
            if all_done {
                self.mark_ready(d, t);
            }
        }
    }

    fn start_if_possible(&mut self, i: usize, t: f64) -> Result<(), String> {
        let graph = self.graph;
        let records = self.records;
        match graph.nodes[i].kind {
            Kind::Cpu(_) => {
                if self.running_cpu == 0 {
                    self.mark_running(i, t);
                }
            }
            Kind::Network(r) => {
                let rec = &records[r];
                if !rec.connectionless() {
                    if self.running_net >= self.opts.max_concurrent {
                        return Ok(());
                    }
                    if !self.pool.acquire(rec.id, &rec.origin)? {
                        return Ok(());
                    }
                    if self.states[i].queued_at == t {
                        let conn = self.pool.connection(rec.id)?;
                        if self.pool.conns[conn].multiplexed {
                            self.pool.conns[conn].h2_overflow = 0.0;
                        }
                    }
                }
                self.mark_running(i, t);
            }
        }
        Ok(())
    }

    /// Share the bandwidth between the network requests in flight.
    fn update_capacity(&mut self) {
        if self.running_net == 0 {
            return;
        }
        let share = self.opts.throughput / self.running_net as f64;
        for c in 0..self.pool.in_use.len() {
            if self.pool.in_use[c] {
                self.pool.conns[c].throughput = share;
            }
        }
    }

    /// Time the running node still needs; stored for the step that follows.
    fn estimate(&mut self, i: usize) -> Result<f64, String> {
        let graph = self.graph;
        let records = self.records;
        let node: &Node = &graph.nodes[i];
        let st = self.states[i];
        let estimated = match node.kind {
            Kind::Cpu(_) => {
                let multiplier = if node.did_layout {
                    self.opts.cpu_multiplier * LAYOUT_TASK_MULTIPLIER
                } else {
                    self.opts.cpu_multiplier
                };
                let total = (node.duration() * multiplier).round().min(MAX_CPU_TASK_MS);
                total - st.elapsed
            }
            Kind::Network(r) => {
                let rec = &records[r];
                let mb = rec.resource_size / 1024.0 / 1024.0;
                let time = if rec.from_cache {
                    8.0 + 20.0 * mb - st.elapsed
                } else if rec.non_network() {
                    2.0 + 10.0 * mb - st.elapsed
                } else {
                    let conn = self.pool.connection(rec.id)?;
                    let dns = self.dns.time_until_resolved(&rec.host, st.start);
                    self.pool.conns[conn]
                        .simulate_download_until(
                            rec.transfer_size - st.bytes,
                            st.elapsed,
                            f64::INFINITY,
                            dns,
                        )
                        .time_elapsed
                };
                time + st.overshoot
            }
        };
        self.states[i].estimated = estimated;
        Ok(estimated)
    }

    fn next_completion(&mut self) -> Result<f64, String> {
        let mut minimum = f64::INFINITY;
        for i in self.running.clone() {
            minimum = minimum.min(self.estimate(i)?);
        }
        Ok(minimum)
    }

    /// Advance a running node by `period`; complete it when its estimate was exactly that period.
    fn advance(&mut self, i: usize, period: f64, t: f64) -> Result<(), String> {
        let graph = self.graph;
        let records = self.records;
        let st = self.states[i];
        let finished = st.estimated == period;
        let rec = match graph.nodes[i].kind {
            Kind::Network(r) if !records[r].connectionless() => &records[r],
            _ => {
                if finished {
                    self.mark_done(i, t);
                } else {
                    self.states[i].elapsed += period;
                }
                return Ok(());
            }
        };

        let conn = self.pool.connection(rec.id)?;
        let dns = self.dns.time_until_resolved(&rec.host, st.start);
        let to_download = rec.transfer_size - st.bytes;
        let multiplexed = self.pool.conns[conn].multiplexed;
        let overflow_used = if multiplexed {
            to_download.min(self.pool.conns[conn].h2_overflow)
        } else {
            0.0
        };
        let download = self.pool.conns[conn].simulate_download_until(
            to_download,
            st.elapsed,
            period - st.overshoot,
            dns,
        );
        self.pool.conns[conn].congestion_window = download.congestion_window;
        if multiplexed {
            self.pool.conns[conn].h2_overflow = download.extra_bytes;
        }

        if finished {
            self.pool.conns[conn].warmed = true;
            self.pool.release(rec.id);
            self.mark_done(i, t);
        } else {
            let state = &mut self.states[i];
            state.elapsed += download.time_elapsed;
            state.overshoot += download.time_elapsed - period;
            state.bytes += download.bytes_downloaded + overflow_used;
        }
        Ok(())
    }
}

/// Simulate the nodes of `graph` selected by `mask` (the root must be selected). Only nodes
/// reachable from the root through selected dependents run.
pub(super) fn simulate(
    opts: &SimOptions,
    graph: &Graph,
    mask: &[bool],
    records: &[Record],
) -> Result<Run, String> {
    let n = graph.nodes.len();
    let order = graph.traversal(mask);
    if order.is_empty() {
        return Err("the graph has no root to start from".to_string());
    }
    let network: Vec<&Record> = order
        .iter()
        .filter_map(|&i| match graph.nodes[i].kind {
            Kind::Network(r) => records.get(r),
            Kind::Cpu(_) => None,
        })
        .collect();
    let pool = Pool::new(
        &network,
        &opts.additional_rtt,
        &opts.server_response,
        opts.rtt,
        opts.throughput,
    )?;

    let mut sim = Sim {
        opts,
        graph,
        mask,
        records,
        pool,
        dns: Dns::new(opts.rtt),
        states: vec![State::new(); n],
        ready: Vec::new(),
        running: Vec::new(),
        queue_order: Vec::new(),
        running_cpu: 0,
        running_net: 0,
    };

    let mut t = 0.0;
    sim.mark_ready(graph.root, t);
    let mut steps = 0usize;
    while !sim.ready.is_empty() || !sim.running.is_empty() {
        for i in sim.ready.clone() {
            sim.start_if_possible(i, t)?;
        }
        if sim.running.is_empty() {
            return Err("the simulation could not start any node".to_string());
        }
        sim.update_capacity();
        let period = sim.next_completion()?;
        t += period;
        if !period.is_finite() || steps > MAX_STEPS {
            return Err("the simulation exceeded its step limit".to_string());
        }
        steps += 1;
        for i in sim.running.clone() {
            sim.advance(i, period, t)?;
        }
    }

    let mut timings: Vec<Option<Timing>> = vec![None; n];
    let mut done: Vec<usize> = sim
        .queue_order
        .iter()
        .copied()
        .filter(|&i| sim.states[i].phase == Phase::Done)
        .collect();
    done.sort_by(|&a, &b| sim.states[a].start.total_cmp(&sim.states[b].start));
    for &i in &done {
        let st = sim.states[i];
        timings[i] = Some(Timing {
            start: st.start,
            end: st.end,
        });
    }
    Ok(Run {
        time_ms: t,
        timings,
        order: done,
    })
}
