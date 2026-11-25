//! The script insights: legacy JavaScript, duplicated JavaScript, third-party code and forced
//! reflows. Models: `LegacyJavaScript.js`, `DuplicatedJavaScript.js` (with `Extras/ScriptDuplication`),
//! `ThirdParties.js` and `ForcedReflow.js`.

use crate::lighthouse::artifacts::facts;
use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::common::{
    fact_gap, lantern_savings, request_index, run_insight, Category, Insight, Spec, State, Verdict,
};
use super::legacy_patterns::{detect, Detection};
use super::network::is_compressed;
use crate::lighthouse::artifacts::{NetworkRequest, ScriptArtifact};
use crate::lighthouse::audits::best_practices::common::{js_len, table};
use crate::lighthouse::{AuditCx, AuditResult};

/// Scripts shorter than this (in UTF-16 units) are not analysed for legacy code.
const LEGACY_MIN_CHARS: usize = 5000;
/// Legacy code worth reporting must save at least this many bytes.
const LEGACY_MIN_SAVINGS: u64 = 5000;

/// Compression ratio of a script's transfer against its decoded size (`estimateCompressionRatioForScript`).
/// A script with no request (inline) or no decoded size counts as uncompressed.
fn compression_ratio(requests: &[NetworkRequest], script: &ScriptArtifact) -> f64 {
    let Some(index) = request_index(requests, &script.url) else {
        return 1.0;
    };
    let request = &requests[index];
    let decoded = request.resource_size as f64;
    if decoded == 0.0 {
        return 1.0;
    }
    if request.status == 304 || request.transfer_size as f64 / decoded < 0.01 {
        // Served from the browser cache: Lighthouse's estimate for a cached script.
        return 0.33;
    }
    if is_compressed(&request.response_headers) {
        request.transfer_size as f64 / decoded
    } else {
        1.0
    }
}

/// Whether a script belongs to the page (not an extension).
fn page_script(script: &ScriptArtifact) -> bool {
    !script.url.starts_with("chrome-extension://")
}

// --- Legacy JavaScript -----------------------------------------------------------------------------

const LEGACY_JS: Spec = Spec {
    id: "legacy-javascript-insight",
    title: "Legacy JavaScript",
    description:
        "Old polyfills and transpiler helpers ship code that current browsers do not need.",
    category: Category::All,
    key: None,
};

pub(super) fn legacy_javascript_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&LEGACY_JS, cx, judge_legacy_javascript)
}

/// A script with legacy code worth reporting: its URL, its detection and its transfer estimate.
struct LegacyScript<'a> {
    script: &'a ScriptArtifact,
    detection: Detection,
    transfer: u64,
}

fn judge_legacy_javascript(cx: &AuditCx<'_>) -> Verdict {
    let requests = &cx.artifacts.network_requests;
    if let Some(v) = fact_gap(cx, &[]) {
        return v;
    }
    let mut found: Vec<LegacyScript<'_>> = Vec::new();
    for script in cx.artifacts.scripts.iter().filter(|s| page_script(s)) {
        let Some(content) = script.content.as_deref() else {
            if script.resource_size as usize >= LEGACY_MIN_CHARS {
                return Verdict::Error(format!(
                    "the source of {} was not kept",
                    if script.url.is_empty() {
                        "an inline script"
                    } else {
                        &script.url
                    }
                ));
            }
            continue;
        };
        if js_len(content) < LEGACY_MIN_CHARS {
            continue;
        }
        let detection = detect(content);
        if detection.estimated_bytes < LEGACY_MIN_SAVINGS {
            continue;
        }
        let ratio = compression_ratio(requests, script);
        let transfer = (detection.estimated_bytes as f64 * ratio + 0.5).floor() as u64;
        found.push(LegacyScript {
            script,
            detection,
            transfer,
        });
    }
    found.sort_by(|a, b| b.transfer.cmp(&a.transfer));
    let wasted: Vec<(usize, u64)> = found
        .iter()
        .filter_map(|f| request_index(requests, &f.script.url).map(|i| (i, f.transfer)))
        .collect();
    let total: u64 = found.iter().map(|f| f.transfer).sum();
    let state = if found.is_empty() {
        State::Pass
    } else {
        State::Fail
    };
    let items: Vec<Value> = found
        .iter()
        .map(|f| {
            let signals: Vec<Value> = f
                .detection
                .matches
                .iter()
                .map(|m| {
                    json!({
                        "signal": m.name,
                        "location": {
                            "type": "source-location",
                            "url": f.script.url,
                            "line": m.line,
                            "column": m.column,
                        },
                    })
                })
                .collect();
            json!({
                "url": f.script.url,
                "wastedBytes": f.transfer,
                "subItems": {"type": "subitems", "items": signals},
            })
        })
        .collect();
    Verdict::Judged(Insight {
        state,
        savings: Some(lantern_savings(cx, wasted)),
        wasted_bytes: Some(total as f64),
        numeric: None,
        details: table(
            &[
                ("url", "url", "URL"),
                ("wastedBytes", "bytes", "Wasted bytes"),
            ],
            items,
        ),
        warnings: vec![
            "Legacy code is matched against a compact table of common polyfills and helpers, not the full signature set."
                .to_string(),
        ],
        modelled: true,
    })
}

// --- Duplicated JavaScript -------------------------------------------------------------------------

const DUPLICATED_JS: Spec = Spec {
    id: "duplicated-javascript-insight",
    title: "Duplicated JavaScript modules",
    description: "The same library code is bundled into more than one script, so the browser downloads it twice.",
    category: Category::Lcp,
    key: None,
};

/// A module that counts as duplicated only when it is at least this big (`ABSOLUTE_SIZE_THRESHOLD_BYTES`).
const DUP_MIN_BYTES: f64 = 512.0;
/// ... and at least this share of the largest copy (`RELATIVE_SIZE_THRESHOLD`).
const DUP_MIN_SHARE: f64 = 0.1;

pub(super) fn duplicated_javascript_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&DUPLICATED_JS, cx, judge_duplicated_javascript)
}

/// One copy of a module: the script that holds it and the bytes it is attributed.
#[derive(Clone)]
struct Copy {
    script_url: String,
    attributed: f64,
}

fn judge_duplicated_javascript(cx: &AuditCx<'_>) -> Verdict {
    let requests = &cx.artifacts.network_requests;
    if let Some(v) = fact_gap(cx, &[]) {
        return v;
    }
    if let Some(v) = fact_gap(cx, &[]) {
        return v;
    }
    // Groups keyed by normalised module name, in name order for a stable result.
    let mut groups: BTreeMap<String, Vec<Copy>> = BTreeMap::new();
    let mut unparsed = 0_usize;
    for script in cx.artifacts.scripts.iter().filter(|s| page_script(s)) {
        if script.content.is_none() || script.source_map_url.is_none() {
            continue;
        }
        let Some(map) = cx
            .artifacts
            .source_maps
            .iter()
            .find(|m| m.script_url == script.url)
        else {
            continue;
        };
        if !map.valid {
            unparsed += 1;
            continue;
        }
        let sources: Vec<&String> = map.sources.iter().filter(|s| !ignored_source(s)).collect();
        if sources.is_empty() {
            continue;
        }
        if map.source_sizes.is_empty() {
            // The map's mappings were not decoded (the script text was not kept whole), so the
            // bytes of each source are not known: the script is not judged.
            unparsed += 1;
            continue;
        }
        let ratio = compression_ratio(requests, script);
        for source in sources {
            let Some(size) = map
                .source_sizes
                .iter()
                .find(|(name, _)| name == source)
                .map(|(_, bytes)| *bytes as f64)
            else {
                continue;
            };
            let attributed = (size * ratio + 0.5).floor();
            groups
                .entry(normalize_source(source))
                .or_default()
                .push(Copy {
                    script_url: script.url.clone(),
                    attributed,
                });
        }
    }
    let mut duplicated: Vec<(String, Vec<Copy>, f64)> = Vec::new();
    for (name, mut copies) in groups {
        copies.sort_by(|a, b| b.attributed.total_cmp(&a.attributed));
        if copies.len() > 1 {
            let largest = copies[0].attributed;
            copies.retain(|c| largest > 0.0 && c.attributed / largest >= DUP_MIN_SHARE);
        }
        copies.retain(|c| c.attributed >= DUP_MIN_BYTES);
        if copies.len() <= 1 {
            continue;
        }
        let estimated: f64 = copies.iter().skip(1).map(|c| c.attributed).sum();
        duplicated.push((name, copies, estimated));
    }
    duplicated.sort_by(|a, b| b.2.total_cmp(&a.2));

    let mut wasted_by_request: BTreeMap<usize, f64> = BTreeMap::new();
    for (_, copies, _) in &duplicated {
        for copy in copies.iter().skip(1) {
            if let Some(index) = request_index(requests, &copy.script_url) {
                *wasted_by_request.entry(index).or_default() += copy.attributed;
            }
        }
    }
    let total: f64 = duplicated.iter().map(|(_, _, e)| *e).sum();
    let wasted: Vec<(usize, u64)> = wasted_by_request
        .iter()
        .map(|(i, bytes)| (*i, (*bytes + 0.5).floor() as u64))
        .collect();
    let items: Vec<Value> = duplicated
        .iter()
        .map(|(name, copies, estimated)| {
            let urls: Vec<Value> = copies
                .iter()
                .map(|c| json!({"url": c.script_url, "sourceTransferBytes": c.attributed}))
                .collect();
            json!({
                "source": name,
                "wastedBytes": estimated,
                "subItems": {"type": "subitems", "items": urls},
            })
        })
        .collect();
    let mut warnings = vec![
        "Per-source sizes are estimated by splitting each script's size evenly over its sources; the source map does not carry them."
            .to_string(),
    ];
    if unparsed > 0 {
        warnings.push(format!(
            "{unparsed} source map(s) did not parse and were not compared."
        ));
    }
    let state = if duplicated.is_empty() {
        State::Pass
    } else {
        State::Fail
    };
    Verdict::Judged(Insight {
        state,
        savings: Some(lantern_savings(cx, wasted)),
        wasted_bytes: Some(total),
        numeric: None,
        details: table(
            &[
                ("source", "code", "Module"),
                ("wastedBytes", "bytes", "Duplicated bytes"),
            ],
            items,
        ),
        warnings,
        modelled: true,
    })
}

/// Sources the model leaves out: webpack's bootstrap and build-in helpers, and externals.
fn ignored_source(source: &str) -> bool {
    source.contains("webpack/bootstrap")
        || source.contains("(webpack)/buildin")
        || source.contains("external ")
}

/// The module's path from its last `node_modules` segment, without a trailing `?` (`normalizeSource`).
fn normalize_source(source: &str) -> String {
    let trimmed = source.strip_suffix('?').unwrap_or(source);
    match trimmed.rfind("node_modules") {
        Some(i) => trimmed[i..].to_string(),
        None => trimmed.to_string(),
    }
}

// --- Forced reflow ---------------------------------------------------------------------------------

const FORCED_REFLOW: Spec = Spec {
    id: "forced-reflow-insight",
    title: "Forced layout recalculations",
    description: "Scripts that read layout right after they change styles force the browser to recalculate layout early.",
    category: Category::All,
    key: None,
};

pub(super) fn forced_reflow_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&FORCED_REFLOW, cx, judge_forced_reflow)
}

/// A task's forced layouts count once they add up to this much (trace engine `WarningsHandler.js`,
/// `FORCED_REFLOW_THRESHOLD`: 30 ms of style and layout work forced inside one task).
const FORCED_REFLOW_THRESHOLD_MS: f64 = 30.0;

fn judge_forced_reflow(cx: &AuditCx<'_>) -> Verdict {
    let tasks = &cx.artifacts.main_thread_tasks;
    if let Some(v) = fact_gap(cx, &[facts::MAIN_THREAD, facts::FORCED_REFLOW]) {
        return v;
    }
    // Attributed by script URL: webfold keeps no call-stack frames to name the function.
    let mut by_url: BTreeMap<String, f64> = BTreeMap::new();
    let mut forced_any = false;
    for task in tasks.iter().filter(|t| t.forced_reflow) {
        forced_any = true;
        if task.forced_layout_ms < FORCED_REFLOW_THRESHOLD_MS {
            continue;
        }
        let url = task.url.clone().unwrap_or_default();
        *by_url.entry(url).or_default() += task.forced_layout_ms;
    }
    let mut rows: Vec<(String, f64)> = by_url.into_iter().collect();
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    let items: Vec<Value> = rows
        .iter()
        .map(|(url, ms)| {
            json!({
                "source": {
                    "type": "source-location",
                    "url": if url.is_empty() { "UNATTRIBUTED" } else { url.as_str() },
                    "urlProvided": !url.is_empty(),
                },
                "reflowTime": ms,
            })
        })
        .collect();
    let warnings = if forced_any {
        vec![
            "Forced layouts are counted by webfold's runtime and timed on webfold's layout engine, which lays the \
             whole document out again each time; a browser's incremental layout can be faster, so a task near the \
             30 ms line may be judged differently."
                .to_string(),
        ]
    } else {
        Vec::new()
    };
    Verdict::Judged(Insight {
        state: if rows.is_empty() {
            State::Pass
        } else {
            State::Fail
        },
        savings: None,
        wasted_bytes: None,
        numeric: None,
        details: table(
            &[
                ("source", "source-location", "Source"),
                ("reflowTime", "ms", "Reflow time"),
            ],
            items,
        ),
        warnings,
        modelled: forced_any,
    })
}

// --- Third-party code ------------------------------------------------------------------------------

const THIRD_PARTIES: Spec = Spec {
    id: "third-parties-insight",
    title: "Third-party code",
    description: "Code from other companies loads with the page and competes for the same network and processor time.",
    category: Category::All,
    key: None,
};

pub(super) fn third_parties_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&THIRD_PARTIES, cx, judge_third_parties)
}

/// Transfer size and main-thread time of one third-party entity.
#[derive(Default)]
struct EntityTotals {
    transfer: u64,
    main_thread_ms: f64,
}

fn judge_third_parties(cx: &AuditCx<'_>) -> Verdict {
    let requests = &cx.artifacts.network_requests;
    if let Some(v) = fact_gap(cx, &[facts::SUBRESOURCE_TIMING]) {
        return v;
    }
    let mut entities: BTreeMap<String, EntityTotals> = BTreeMap::new();
    let mut owner: BTreeMap<&str, String> = BTreeMap::new();
    for request in requests.iter().filter(|r| !r.first_party) {
        let name = request
            .entity
            .clone()
            .unwrap_or_else(|| host_of(&request.url));
        entities.entry(name.clone()).or_default().transfer += request.transfer_size;
        owner.entry(request.url.as_str()).or_insert(name);
    }
    for task in &cx.artifacts.main_thread_tasks {
        let Some(url) = task.url.as_deref() else {
            continue;
        };
        if let Some(name) = owner.get(url) {
            if let Some(totals) = entities.get_mut(name) {
                totals.main_thread_ms += task.duration_ms;
            }
        }
    }
    let state = if entities.is_empty() {
        State::Pass
    } else {
        State::Informative
    };
    let mut rows: Vec<(String, EntityTotals)> = entities.into_iter().collect();
    rows.sort_by(|a, b| b.1.transfer.cmp(&a.1.transfer));
    let items: Vec<Value> = rows
        .iter()
        .map(|(name, totals)| {
            json!({
                "entity": name,
                "transferSize": totals.transfer,
                "mainThreadTime": totals.main_thread_ms,
            })
        })
        .collect();
    Verdict::Judged(Insight {
        state,
        savings: None,
        wasted_bytes: None,
        numeric: None,
        details: table(
            &[
                ("entity", "text", "Third party"),
                ("transferSize", "bytes", "Transfer size"),
                ("mainThreadTime", "ms", "Main-thread time"),
            ],
            items,
        ),
        warnings: Vec::new(),
        modelled: false,
    })
}

/// The host of a URL, used as the name of an entity webfold does not recognise.
fn host_of(url: &str) -> String {
    let after_scheme = url.split("://").nth(1).unwrap_or(url);
    after_scheme
        .split('/')
        .next()
        .unwrap_or(after_scheme)
        .to_string()
}
