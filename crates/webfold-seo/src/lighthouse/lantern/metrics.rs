//! The simulated metrics: FCP, LCP, Speed Index, TTI, TBT, Max Potential FID and TTFB. Each is the
//! blend of an optimistic and a pessimistic estimate, with the coefficients Lantern uses; the
//! Speed Index coefficients scale with the RTT.

use crate::lighthouse::artifacts::{Artifacts, Completion, VisualBlock};

use super::graph::{self, Graph, Kind, LcpFacts};
use super::network_analyzer::{Analysis, Record, Resource};
use super::simulator::{simulate, Run, SimOptions};
use super::{MetricValue, Metrics, Savings, Throttling};

/// Blocking time counts only the part of a task beyond this many milliseconds.
const BLOCKING_TIME_THRESHOLD_MS: f64 = 50.0;
/// Tasks at least this long count for the last long-task end of Interactive.
const LONG_TASK_MS: f64 = 50.0;
/// Max Potential FID never reports less than this.
const MIN_MAX_POTENTIAL_FID_MS: f64 = 16.0;
/// Speed Index coefficients are defined at this RTT and scale from there.
const SPEED_INDEX_BASE_RTT_MS: f64 = 30.0;
const SPEED_INDEX_REFERENCE_RTT_MS: f64 = 150.0;

/// One simulated estimate: the blended value and the two estimates it came from.
#[derive(Debug, Clone, Copy)]
struct Est {
    timing: f64,
    opt: f64,
    pess: f64,
}

impl Est {
    fn value(&self) -> MetricValue {
        MetricValue {
            value: self.timing,
            optimistic: Some(self.opt),
            pessimistic: Some(self.pess),
            simulated: true,
        }
    }
}

/// Simulate a graph under a mask, labelling any failure with the metric it was for.
fn sim(
    metric: &str,
    opts: &SimOptions,
    graph: &Graph,
    mask: &[bool],
    records: &[Record],
) -> Result<Run, String> {
    simulate(opts, graph, mask, records).map_err(|e| format!("{metric}: {e}"))
}

fn keep<T>(result: Result<T, String>, errors: &mut Vec<String>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            errors.push(error);
            None
        }
    }
}

fn is_low_priority_image(graph: &Graph, records: &[Record], i: usize) -> bool {
    graph::record_of(records, &graph.nodes[i]).is_some_and(Record::is_low_priority_image)
}

fn fcp_estimate(
    graph: &Graph,
    records: &[Record],
    opts: &SimOptions,
    fcp_ms: f64,
) -> Result<Est, String> {
    let opt = sim(
        "First Contentful Paint",
        opts,
        graph,
        &graph::fcp_mask(graph, records, fcp_ms, true),
        records,
    )?
    .time_ms;
    let pess = sim(
        "First Contentful Paint",
        opts,
        graph,
        &graph::fcp_mask(graph, records, fcp_ms, false),
        records,
    )?
    .time_ms;
    Ok(Est {
        timing: 0.5 * opt + 0.5 * pess,
        opt,
        pess,
    })
}

fn lcp_estimate(
    graph: &Graph,
    records: &[Record],
    opts: &SimOptions,
    cutoffs: (f64, f64),
    facts: &LcpFacts,
    fcp: Est,
) -> Result<Est, String> {
    let (lcp_ms, fcp_ms) = cutoffs;
    let optimistic = graph::lcp_optimistic_mask(graph, records, lcp_ms, fcp_ms, facts)
        .map_err(|e| format!("Largest Contentful Paint: {e}"))?;
    let pessimistic = graph::lcp_pessimistic_mask(graph, records, lcp_ms, fcp_ms, facts);
    let opt = sim(
        "Largest Contentful Paint",
        opts,
        graph,
        &optimistic,
        records,
    )?
    .time_ms;
    let pess_run = sim(
        "Largest Contentful Paint",
        opts,
        graph,
        &pessimistic,
        records,
    )?;
    // The pessimistic estimate is when the last node that is not a low-priority image ends.
    let pess = pess_run
        .order
        .iter()
        .filter(|&&i| !is_low_priority_image(graph, records, i))
        .filter_map(|&i| pess_run.timings[i].map(|t| t.end))
        .fold(None, |acc: Option<f64>, end| {
            Some(acc.map_or(end, |a| a.max(end)))
        })
        .ok_or("Largest Contentful Paint: no node is left once low-priority images are removed")?;
    let timing = (0.5 * opt + 0.5 * pess).max(fcp.timing);
    Ok(Est { timing, opt, pess })
}

fn last_long_task_end(graph: &Graph, run: &Run) -> f64 {
    run.order
        .iter()
        .filter(|&&i| graph.nodes[i].is_cpu())
        .filter_map(|&i| run.timings[i])
        .filter(|t| t.duration() > LONG_TASK_MS)
        .fold(0.0, |acc, t| acc.max(t.end))
}

fn tti_estimate(
    graph: &Graph,
    records: &[Record],
    opts: &SimOptions,
    full: &Run,
    lcp: Est,
) -> Result<Est, String> {
    let optimistic = graph::tti_optimistic_mask(graph, records);
    let opt_run = sim("Interactive", opts, graph, &optimistic, records)?;
    let opt = lcp.opt.max(last_long_task_end(graph, &opt_run));
    let pess = lcp.pess.max(last_long_task_end(graph, full));
    let timing = (0.45 * opt + 0.55 * pess).max(lcp.timing);
    Ok(Est { timing, opt, pess })
}

/// Blocking time of the tasks inside `[window_start, window_end]`, as Lantern's TBT utilities.
fn blocking_time(graph: &Graph, run: &Run, window_start: f64, window_end: f64) -> f64 {
    if window_end <= window_start {
        return 0.0;
    }
    run.order
        .iter()
        .filter(|&&i| graph.nodes[i].is_cpu())
        .filter_map(|&i| run.timings[i])
        .filter(|t| t.duration() >= BLOCKING_TIME_THRESHOLD_MS)
        .map(|t| {
            let clipped = t.end.min(window_end) - t.start.max(window_start);
            if t.end < window_start || t.start > window_end || clipped < BLOCKING_TIME_THRESHOLD_MS
            {
                0.0
            } else {
                clipped - BLOCKING_TIME_THRESHOLD_MS
            }
        })
        .sum()
}

fn tbt_estimate(graph: &Graph, full: &Run, fcp: Est, tti: Est) -> Est {
    let opt = blocking_time(graph, full, fcp.pess, tti.opt);
    let pess = blocking_time(graph, full, fcp.opt, tti.pess);
    Est {
        timing: 0.5 * opt + 0.5 * pess,
        opt,
        pess,
    }
}

/// The longest task that ends after the cutoff, at least 16 ms.
fn longest_task_after(graph: &Graph, run: &Run, cutoff: f64) -> f64 {
    run.order
        .iter()
        .filter(|&&i| graph.nodes[i].is_cpu())
        .filter_map(|&i| run.timings[i])
        .filter(|t| t.end > cutoff)
        .map(|t| t.duration())
        .fold(MIN_MAX_POTENTIAL_FID_MS, f64::max)
}

fn max_potential_fid_estimate(graph: &Graph, full: &Run, fcp: Est) -> Est {
    let opt = longest_task_after(graph, full, fcp.pess);
    let pess = longest_task_after(graph, full, fcp.opt);
    Est {
        timing: 0.5 * opt + 0.5 * pess,
        opt,
        pess,
    }
}

/// Speed Index from visual progress: the area above the progress curve, which starts at 0 at time
/// zero and is joined linearly between samples.
pub(crate) fn observed_speed_index(points: &[(f64, f64)]) -> Option<f64> {
    let mut samples: Vec<(f64, f64)> = points
        .iter()
        .filter(|(t, v)| t.is_finite() && v.is_finite())
        .map(|&(t, v)| (t, v.clamp(0.0, 1.0)))
        .collect();
    if samples.is_empty() {
        return None;
    }
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut previous = (0.0, 0.0);
    let mut area = 0.0;
    for (t, v) in samples {
        let width = (t - previous.0).max(0.0);
        area += width * (1.0 - (previous.1 + v) / 2.0);
        previous = (t.max(previous.0), v);
    }
    Some(area)
}

/// Speed Index from the simulated layout tasks, weighted by log duration. Without layout tasks it
/// is the FCP, as in Lantern.
fn layout_speed_index(graph: &Graph, run: &Run, fcp_ms: f64) -> f64 {
    let mut weighted = 0.0;
    let mut total_weight = 0.0;
    for &i in &run.order {
        let node = &graph.nodes[i];
        if !node.is_cpu() || !node.did_layout {
            continue;
        }
        let Some(timing) = run.timings[i] else {
            continue;
        };
        let weight = timing.duration().log2().max(0.0);
        weighted += weight * timing.end.max(fcp_ms);
        total_weight += weight;
    }
    if total_weight == 0.0 {
        fcp_ms
    } else {
        weighted / total_weight
    }
}

/// The visual progress on the simulated clock: a block paints at the simulated end of the request
/// it waits for, a text block at the simulated first paint, and a block with no request at the
/// simulated end of the document. Each entry is (time, share of the above-the-fold area).
fn simulated_progress(
    blocks: &[VisualBlock],
    first_paint: f64,
    request_ends: &[f64],
) -> Vec<(f64, f64)> {
    let total: f64 = blocks.iter().map(|b| b.area).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let doc_end = request_ends.first().copied().unwrap_or(first_paint);
    let mut times: Vec<(f64, f64)> = blocks
        .iter()
        .map(|b| {
            let at = match b.completion {
                Completion::FirstPaint => first_paint,
                Completion::Request(i) => request_ends.get(i).copied().unwrap_or(doc_end),
                Completion::DocumentEnd => doc_end,
            };
            (at, b.area)
        })
        .collect();
    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut cum = 0.0;
    for (at, area) in times {
        cum += area;
        let share = (cum / total).min(1.0);
        match out.last_mut() {
            Some(last) if last.0 == at => last.1 = share,
            _ => out.push((at, share)),
        }
    }
    if let Some(last) = out.last_mut() {
        last.1 = 1.0;
    }
    out
}

fn speed_index_estimate(
    graph: &Graph,
    full: &Run,
    fcp: Est,
    progress: &[(f64, f64)],
    rtt: f64,
) -> Est {
    let observed = observed_speed_index(progress).unwrap_or(fcp.pess);
    let layout = layout_speed_index(graph, full, fcp.pess);
    let multiplier = ((rtt - SPEED_INDEX_BASE_RTT_MS)
        / (SPEED_INDEX_REFERENCE_RTT_MS - SPEED_INDEX_BASE_RTT_MS))
        .max(0.0);
    let optimistic_coefficient = 0.5 + (1.4 - 0.5) * multiplier;
    let pessimistic_coefficient = 0.5 + (0.4 - 0.5) * multiplier;
    Est {
        timing: (optimistic_coefficient * observed + pessimistic_coefficient * layout)
            .max(fcp.timing),
        opt: observed,
        pess: layout,
    }
}

/// Simulated TTFB: two round trips, one more for TCP and one more for TLS, plus the origin's
/// server response time. A measured TTFB, when there is one, is a floor.
fn time_to_first_byte(
    artifacts: &Artifacts,
    records: &[Record],
    analysis: Option<&Analysis>,
    rtt: f64,
) -> Option<MetricValue> {
    let main = records.iter().enumerate().rev().find(|(_, r)| {
        r.resource == Resource::Document
            && !r.failed
            && graph::same_url(&r.url, &artifacts.url.main_document_url)
    })?;
    let rec = main.1;
    let server = analysis?.server_response.get(&rec.origin)?;
    let mut round_trips = 2.0;
    if !rec.http3() {
        round_trips += 1.0;
    }
    if rec.tls() {
        round_trips += 1.0;
    }
    let estimate = rtt * round_trips + server;
    let value = artifacts
        .observed
        .ttfb_ms
        .map_or(estimate, |observed| observed.max(estimate));
    Some(MetricValue {
        value,
        optimistic: None,
        pessimistic: None,
        simulated: true,
    })
}

fn request_ends(count: usize, graph: &Graph, run: &Run) -> Vec<f64> {
    let mut out = vec![f64::NAN; count];
    for &i in &run.order {
        if let (Kind::Network(r), Some(timing)) = (graph.nodes[i].kind, run.timings[i]) {
            if let Some(slot) = out.get_mut(r) {
                *slot = timing.end;
            }
        }
    }
    out
}

/// The simulated tasks in run order: each one's source task index, start and duration.
fn simulated_tasks(graph: &Graph, run: &Run) -> Vec<(usize, f64, f64)> {
    run.order
        .iter()
        .filter(|&&i| graph.nodes[i].is_cpu())
        .filter_map(|&i| {
            let source = match graph.nodes[i].kind {
                Kind::Cpu(task) => task,
                _ => return None,
            };
            run.timings[i].map(|t| (source, t.start, t.duration()))
        })
        .collect()
}

/// Compute every simulated metric for one page. Facts that a metric needs and that webfold did not
/// observe leave that metric as `None`, with the reason in `Metrics::error`.
pub(super) fn compute(
    artifacts: &Artifacts,
    records: &[Record],
    throttling: Throttling,
    analysis: Option<&Analysis>,
) -> Metrics {
    let mut metrics = Metrics::default();
    // Lighthouse's fallback when the analysis fails for lack of transfer data: throughput 0 and an
    // infinite RTT, with no per-origin estimates.
    if analysis.is_none() && !records.is_empty() {
        metrics.rtt_ms = Some(f64::INFINITY);
        metrics.throughput_kbps = Some(0.0);
    }
    if let Some(a) = analysis {
        metrics.rtt_ms = a.rtt_ms;
        metrics.throughput_kbps = Some(a.throughput_bps / 1024.0);
        metrics.additional_rtt_by_origin = a
            .additional_rtt
            .iter()
            .map(|(origin, value)| (origin.clone(), *value))
            .collect();
        metrics.server_response_time_by_origin = a
            .server_response
            .iter()
            .map(|(origin, value)| (origin.clone(), *value))
            .collect();
    }

    let graph = match graph::build(
        records,
        &artifacts.main_thread_tasks,
        &artifacts.url.requested_url,
        &artifacts.url.main_document_url,
    ) {
        Ok(graph) => graph,
        Err(error) => {
            metrics.error = Some(format!("the page graph could not be built: {error}"));
            return metrics;
        }
    };
    let opts = SimOptions::new(&throttling, analysis);
    let all = vec![true; graph.nodes.len()];
    let full = match simulate(&opts, &graph, &all, records) {
        Ok(run) => run,
        Err(error) => {
            metrics.error = Some(format!("the simulation failed: {error}"));
            return metrics;
        }
    };
    metrics.request_end_ms = request_ends(records.len(), &graph, &full);
    let simulated = simulated_tasks(&graph, &full);
    metrics.simulated_task_source = simulated.iter().map(|s| s.0).collect();
    metrics.simulated_tasks = simulated.iter().map(|s| (s.1, s.2)).collect();

    let obs = &artifacts.observed;
    let lcp_facts = LcpFacts {
        kind: artifacts
            .trace_elements
            .lcp
            .as_ref()
            .map(|lcp| lcp.kind.clone())
            .unwrap_or_default(),
        request: artifacts
            .trace_elements
            .lcp
            .as_ref()
            .and_then(|lcp| lcp.request),
    };
    let mut errors = Vec::new();

    let fcp = obs
        .fcp_ms
        .ok_or_else(|| {
            "First Contentful Paint: no FCP time was observed, so the simulation has no cutoff"
                .to_string()
        })
        .and_then(|fcp_ms| fcp_estimate(&graph, records, &opts, fcp_ms));
    let fcp = keep(fcp, &mut errors);
    metrics.first_contentful_paint = fcp.map(|e| e.value());

    let lcp = match (obs.lcp_ms, fcp) {
        (Some(lcp_ms), Some(fcp)) => {
            let fcp_ms = obs.fcp_ms.unwrap_or(0.0);
            keep(
                lcp_estimate(&graph, records, &opts, (lcp_ms, fcp_ms), &lcp_facts, fcp),
                &mut errors,
            )
        }
        // No LCP observation is a partial result, not a simulation failure: FCP, Speed Index and the
        // network metrics above stand on their own, and only LCP (and TTI, which is timed from it)
        // are absent. Missing FCP is different - without it the simulation has no cutoff at all -
        // and that one still reports an error.
        (None, _) => None,
        (Some(_), None) => None,
    };
    metrics.largest_contentful_paint = lcp.map(|e| e.value());

    // The progress curve is timed on the simulated clock, so Speed Index does not move with the
    // host's wall-clock timings.
    let speed_index = fcp.map(|fcp| {
        let progress = simulated_progress(&obs.visual_blocks, fcp.timing, &metrics.request_end_ms);
        speed_index_estimate(&graph, &full, fcp, &progress, opts.rtt)
    });
    metrics.speed_index = speed_index.map(|e| e.value());

    let tti = match (lcp, fcp) {
        (Some(lcp), Some(_)) => keep(
            tti_estimate(&graph, records, &opts, &full, lcp),
            &mut errors,
        ),
        _ => None,
    };
    metrics.interactive = tti.map(|e| e.value());

    let tbt = match (fcp, tti) {
        (Some(fcp), Some(tti)) => Some(tbt_estimate(&graph, &full, fcp, tti)),
        _ => None,
    };
    metrics.total_blocking_time = tbt.map(|e| e.value());

    let max_fid = fcp.map(|fcp| max_potential_fid_estimate(&graph, &full, fcp));
    metrics.max_potential_fid = max_fid.map(|e| e.value());

    metrics.time_to_first_byte = time_to_first_byte(artifacts, records, analysis, opts.rtt);

    metrics.cumulative_layout_shift = obs.cls.map(|value| MetricValue {
        value,
        optimistic: None,
        pessimistic: None,
        simulated: false,
    });
    metrics.interaction_to_next_paint = obs.inp_ms.map(|value| MetricValue {
        value,
        optimistic: None,
        pessimistic: None,
        simulated: false,
    });

    if !errors.is_empty() {
        metrics.error = Some(errors.join("; "));
    }
    metrics
}

/// Time the optimistic FCP and LCP graphs take before and after a what-if, rounded to 10 ms as
/// Lighthouse rounds byte-efficiency savings.
pub(super) fn savings(
    artifacts: &Artifacts,
    before: &[Record],
    after: &[Record],
    opts: &SimOptions,
) -> Savings {
    let build = |records: &[Record]| {
        graph::build(
            records,
            &artifacts.main_thread_tasks,
            &artifacts.url.requested_url,
            &artifacts.url.main_document_url,
        )
    };
    let (Ok(before_graph), Ok(after_graph)) = (build(before), build(after)) else {
        return Savings::default();
    };
    let round = |ms: f64| (ms.max(0.0) / 10.0).round() * 10.0;
    let obs = &artifacts.observed;

    let mut result = Savings::default();
    if let Some(fcp_ms) = obs.fcp_ms {
        let mask_before = graph::fcp_mask(&before_graph, before, fcp_ms, true);
        let mask_after = graph::fcp_mask(&after_graph, after, fcp_ms, true);
        if let (Ok(b), Ok(a)) = (
            simulate(opts, &before_graph, &mask_before, before),
            simulate(opts, &after_graph, &mask_after, after),
        ) {
            result.fcp_ms = round(b.time_ms - a.time_ms);
        }
    }
    if let (Some(lcp_ms), Some(fcp_ms)) = (obs.lcp_ms, obs.fcp_ms) {
        let facts = LcpFacts {
            kind: artifacts
                .trace_elements
                .lcp
                .as_ref()
                .map(|lcp| lcp.kind.clone())
                .unwrap_or_default(),
            request: artifacts
                .trace_elements
                .lcp
                .as_ref()
                .and_then(|lcp| lcp.request),
        };
        let mask_before = graph::lcp_optimistic_mask(&before_graph, before, lcp_ms, fcp_ms, &facts);
        let mask_after = graph::lcp_optimistic_mask(&after_graph, after, lcp_ms, fcp_ms, &facts);
        if let (Ok(mb), Ok(ma)) = (mask_before, mask_after) {
            if let (Ok(b), Ok(a)) = (
                simulate(opts, &before_graph, &mb, before),
                simulate(opts, &after_graph, &ma, after),
            ) {
                result.lcp_ms = round(b.time_ms - a.time_ms);
            }
        }
    }
    result
}
