//! The main-thread audits: `bootup-time`, `mainthread-work-breakdown`, `long-tasks` and
//! `main-thread-tasks`. Their input is `Artifacts::main_thread_tasks`, which is at host speed, so
//! the run's CPU slowdown (`lantern::throttling_for`) multiplies each duration. Only `long-tasks`
//! takes the simulated durations in `Metrics::simulated_tasks`, as Lighthouse does.

use serde_json::{json, Map, Value};

use crate::lighthouse::artifacts::MainThreadTask;
use crate::lighthouse::audits::best_practices::common::{
    base, error, not_applicable, scored, table,
};
use crate::lighthouse::scoring::{log_normal_score, quantize_metric_savings};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

use super::shared::{curve, finish_savings, opportunity};
use crate::lighthouse::artifacts::facts;
use crate::lighthouse::audits::best_practices::common::fact_gap;

/// Tasks shorter than this do not count as long, and bootup-time drops URLs below it.
const LONG_TASK_MS: f64 = 50.0;
const BOOTUP_THRESHOLD_MS: f64 = 50.0;
/// Top-level tasks at most this long are left out of the main-thread task list.
const MAIN_THREAD_TASK_MIN_MS: f64 = 5.0;
const LONG_TASKS_SHOWN: usize = 20;
const EXTENSION_NOTE: &str = "A browser extension ran a lot of script on this page. Test the page \
in a profile without extensions to see the page's own cost.";
const TBT_NOTE: &str = "The blocking time of script tasks needs the trace engine's blocking-time \
utilities, which webfold does not have, so the metric savings are empty.";

/// A main-thread task with its duration in ms, after any slowdown.
struct Timed {
    /// The script or document the work is attributed to.
    url: String,
    group: &'static str,
    start_ms: f64,
    duration_ms: f64,
}

/// The script or document a task is attributed to.
fn attribution(task: &MainThreadTask) -> String {
    task.url
        .clone()
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "Unattributable".to_string())
}

fn timed(task: &MainThreadTask, duration_ms: f64) -> Timed {
    Timed {
        url: attribution(task),
        group: task.group,
        start_ms: task.start_ms,
        duration_ms,
    }
}

/// The main-thread tasks with their simulated durations (the simulator applies the CPU slowdown).
/// Pass/fail and savings read only these: the observed durations are the host's wall clock, which
/// varies from run to run, so they never decide an audit.
fn long_task_timings(cx: &AuditCx<'_>) -> Result<Vec<Timed>, String> {
    let simulated = &cx.metrics.simulated_tasks;
    let sources = &cx.metrics.simulated_task_source;
    let tasks = &cx.artifacts.main_thread_tasks;
    if simulated.is_empty() {
        // The simulator models only tasks of 10 ms or more. When every task is shorter, the empty
        // list is the result; otherwise the simulation did not run and nothing can be decided.
        if tasks.iter().all(|t| t.duration_ms < 10.0) {
            return Ok(Vec::new());
        }
        return Err("the simulated task durations were not computed".to_string());
    }
    // The simulator drops tasks under 10 ms, so the lists differ in length by design. Each
    // simulated task names its source task, and that index is what pairs them.
    if sources.len() != simulated.len() || sources.iter().any(|&s| s >= tasks.len()) {
        return Err(
            "the simulated tasks have no valid source index in the main-thread tasks".to_string(),
        );
    }
    Ok(sources
        .iter()
        .zip(simulated)
        .map(|(&source, &(_, duration))| timed(&tasks[source], duration))
        .collect())
}

/// Our label for a task group. The group ids are Lighthouse's task groups.
fn group_label(group: &str) -> &'static str {
    match group {
        "parseHTML" => "Parsing HTML and CSS",
        "styleLayout" => "Style and layout",
        "paintCompositeRender" => "Painting and compositing",
        "scriptParseCompile" => "Script parsing and compilation",
        "scriptEvaluation" => "Script evaluation",
        "garbageCollection" => "Garbage collection",
        _ => "Other",
    }
}

/// Adds `ms` to a group's total, keeping the groups in first-seen order.
fn add_to_group(totals: &mut Vec<(&'static str, f64)>, group: &'static str, ms: f64) {
    match totals.iter_mut().find(|(g, _)| *g == group) {
        Some(entry) => entry.1 += ms,
        None => totals.push((group, ms)),
    }
}

/// Each URL's time per task group, in first-seen order.
fn by_url(tasks: &[Timed]) -> Vec<(String, Vec<(&'static str, f64)>)> {
    let mut rows: Vec<(String, Vec<(&'static str, f64)>)> = Vec::new();
    for task in tasks {
        let index = match rows.iter().position(|(url, _)| *url == task.url) {
            Some(index) => index,
            None => {
                rows.push((task.url.clone(), Vec::new()));
                rows.len() - 1
            }
        };
        add_to_group(&mut rows[index].1, task.group, task.duration_ms);
    }
    rows
}

fn group_time(groups: &[(&'static str, f64)], group: &str) -> f64 {
    groups
        .iter()
        .find(|(g, _)| *g == group)
        .map_or(0.0, |(_, ms)| *ms)
}

/// One URL of the bootup-time table.
struct UrlRow {
    url: String,
    total: f64,
    scripting: f64,
    parse: f64,
}

/// `bootup-time`: JavaScript time per URL, the scripting and parse-compile share of the URLs at
/// least 50 ms long, scored on its curve.
pub(super) fn bootup_time(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "bootup-time",
        ScoreDisplayMode::MetricSavings,
        "JavaScript execution time",
        "Time spent parsing, compiling and running JavaScript, by script.",
    );
    out.modelled = cx.artifacts.script_calibration.is_some();
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::MAIN_THREAD]) {
        return error(out, reason);
    }
    let (p10, median) = match curve(cx, "bootup-time") {
        Ok(curve) => curve,
        Err(reason) => return error(out, reason),
    };
    let mut rows: Vec<UrlRow> = Vec::new();
    let mut bootup_total = 0.0;
    let mut extension_heavy = false;
    let simulated = match long_task_timings(cx) {
        Ok(timings) => timings,
        Err(reason) => return error(out, reason),
    };
    for (url, groups) in by_url(&simulated) {
        // Lighthouse leaves out its own evaluation helper.
        if url == "_lighthouse-eval.js" {
            continue;
        }
        let total: f64 = groups.iter().map(|&(_, ms)| ms).sum();
        let scripting = group_time(&groups, "scriptEvaluation");
        let parse = group_time(&groups, "scriptParseCompile");
        if total >= BOOTUP_THRESHOLD_MS {
            bootup_total += scripting + parse;
        }
        extension_heavy |= url.starts_with("chrome-extension:") && scripting > 100.0;
        rows.push(UrlRow {
            url,
            total,
            scripting,
            parse,
        });
    }
    rows.retain(|r| r.total >= BOOTUP_THRESHOLD_MS);
    rows.sort_by(|a, b| b.total.total_cmp(&a.total));
    if rows.is_empty() {
        return not_applicable(out);
    }
    let score = log_normal_score(p10, median, bootup_total);
    out.numeric_value = Some(bootup_total);
    out.numeric_unit = Some("millisecond");
    out.display_value = (bootup_total > 0.0).then(|| format!("{:.1} s", bootup_total / 1000.0));
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "url": r.url,
                "total": r.total,
                "scripting": r.scripting,
                "scriptParseCompile": r.parse,
            })
        })
        .collect();
    out.details = Some(opportunity(
        &[
            ("url", "url", "URL"),
            ("total", "ms", "Total CPU time"),
            ("scripting", "ms", "Script evaluation"),
            ("scriptParseCompile", "ms", "Script parsing"),
        ],
        items,
        bootup_total,
        None,
        "total",
    ));
    out.warnings.push(TBT_NOTE.to_string());
    if extension_heavy {
        out.warnings.push(EXTENSION_NOTE.to_string());
    }
    finish_savings(out, score >= 0.9, &[])
}

/// `mainthread-work-breakdown`: main-thread time per task group, scored on its curve, with the
/// blocking time as the saving.
pub(super) fn mainthread_work_breakdown(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "mainthread-work-breakdown",
        ScoreDisplayMode::MetricSavings,
        "Main-thread work by category",
        "Time the main thread spent on each kind of work during the page load.",
    );
    out.modelled = cx.artifacts.script_calibration.is_some();
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::MAIN_THREAD]) {
        return error(out, reason);
    }
    let (p10, median) = match curve(cx, "mainthread-work-breakdown") {
        Ok(curve) => curve,
        Err(reason) => return error(out, reason),
    };
    let mut totals: Vec<(&'static str, f64)> = Vec::new();
    let simulated = match long_task_timings(cx) {
        Ok(timings) => timings,
        Err(reason) => return error(out, reason),
    };
    for task in simulated {
        add_to_group(&mut totals, task.group, task.duration_ms);
    }
    let total: f64 = totals.iter().map(|&(_, ms)| ms).sum();
    totals.sort_by(|a, b| b.1.total_cmp(&a.1));
    // Lighthouse's saving here is the blocking time. Without the metric it is 0, as the source
    // takes it when its own blocking-time step fails.
    let tbt = match cx.metrics.total_blocking_time.as_ref() {
        Some(metric) => metric.value,
        None => {
            out.warnings.push(
                "The blocking time was not simulated, so its saving is taken as 0.".to_string(),
            );
            0.0
        }
    };
    let score = log_normal_score(p10, median, total);
    out.numeric_value = Some(total);
    out.numeric_unit = Some("millisecond");
    out.display_value = Some(format!("{:.1} s", total / 1000.0));
    let items: Vec<Value> = totals
        .iter()
        .map(|&(group, ms)| {
            json!({
                "groupLabel": group_label(group),
                "group": group,
                "duration": ms,
            })
        })
        .collect();
    let mut details = table(
        &[
            ("groupLabel", "text", "Category"),
            ("duration", "ms", "Time spent"),
        ],
        items,
    );
    details["sortedBy"] = json!(["duration"]);
    out.details = Some(details);
    finish_savings(out, score >= 0.9, &[("TBT", tbt)])
}

/// Rounds to a tenth of a millisecond, as the long-tasks debug data does.
fn tenths(ms: f64) -> f64 {
    (ms * 10.0).round() / 10.0
}

/// The debug data of long-tasks: each long task's URL index, times, and its own time per group.
fn long_task_debug(long: &[&Timed]) -> Value {
    let mut urls: Vec<String> = Vec::new();
    let mut tasks: Vec<Value> = Vec::new();
    for task in long {
        let url_index = match urls.iter().position(|u| *u == task.url) {
            Some(index) => index,
            None => {
                urls.push(task.url.clone());
                urls.len() - 1
            }
        };
        let mut entry = Map::new();
        entry.insert("urlIndex".to_string(), json!(url_index));
        entry.insert("startTime".to_string(), json!(tenths(task.start_ms)));
        entry.insert("duration".to_string(), json!(tenths(task.duration_ms)));
        // Webfold records each task's own time, not nested children, so the group holds the task.
        entry.insert(task.group.to_string(), json!(tenths(task.duration_ms)));
        tasks.push(Value::Object(entry));
    }
    json!({"type": "debugdata", "urls": urls, "tasks": tasks})
}

/// `long-tasks`: tasks of 50 ms or more, longest first. Not applicable when there are none.
pub(super) fn long_tasks(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "long-tasks",
        ScoreDisplayMode::Informative,
        "Long main-thread tasks",
        "Tasks of 50 ms or more block input and delay the next frame.",
    );
    out.modelled = cx.artifacts.script_calibration.is_some();
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::MAIN_THREAD]) {
        return error(out, reason);
    }
    let timings = match long_task_timings(cx) {
        Ok(timings) => timings,
        Err(reason) => return error(out, reason),
    };
    let mut long: Vec<&Timed> = timings
        .iter()
        .filter(|t| t.duration_ms >= LONG_TASK_MS)
        .collect();
    long.sort_by(|a, b| b.duration_ms.total_cmp(&a.duration_ms));
    if long.is_empty() {
        return not_applicable(out);
    }
    let shown: Vec<Value> = long
        .iter()
        .take(LONG_TASKS_SHOWN)
        .map(|t| {
            json!({
                "url": t.url,
                "startTime": tenths(t.start_ms),
                "duration": tenths(t.duration_ms),
            })
        })
        .collect();
    let mut details = table(
        &[
            ("url", "url", "URL"),
            ("startTime", "ms", "Start time"),
            ("duration", "ms", "Duration"),
        ],
        shown,
    );
    details["sortedBy"] = json!(["duration"]);
    details["skipSumming"] = json!(["startTime"]);
    details["debugData"] = long_task_debug(&long);
    out.details = Some(details);
    out.display_value = Some(if long.len() == 1 {
        "1 long task found".to_string()
    } else {
        format!("{} long tasks found", long.len())
    });
    match cx.metrics.total_blocking_time.as_ref() {
        Some(metric) => {
            out.metric_savings = quantize_metric_savings(&[("TBT", metric.value)]);
        }
        None => out
            .warnings
            .push("The blocking time was not simulated, so its metric is empty.".to_string()),
    }
    // Informative: the score is always 1, and the long tasks are what the audit reports.
    scored(out, 0.0)
}

/// `main-thread-tasks`: the top-level tasks longer than 5 ms, as observed.
pub(super) fn main_thread_tasks(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "main-thread-tasks",
        ScoreDisplayMode::Informative,
        "Main-thread tasks",
        "Top-level main-thread tasks that ran during the page load.",
    );
    out.modelled = cx.artifacts.script_calibration.is_some();
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::MAIN_THREAD]) {
        return error(out, reason);
    }
    let rows: Vec<Value> = cx
        .artifacts
        .main_thread_tasks
        .iter()
        .filter(|t| t.duration_ms > MAIN_THREAD_TASK_MIN_MS)
        .map(|t| json!({"startTime": t.start_ms, "duration": t.duration_ms}))
        .collect();
    out.details = Some(table(
        &[
            ("startTime", "ms", "Start time"),
            ("duration", "ms", "Duration"),
        ],
        rows,
    ));
    scored(out, 1.0)
}
