//! Measures webfold's layout geometry against Chromium on the fixtures in
//! `tests/layout_reference/fixtures/`, using the Chromium boxes in
//! `tests/layout_reference/chromium.json` (written by `tests/layout_reference/capture_chromium.js`).
//!
//! Run:
//!   cargo run --example layout_reference                 # rich mode (what render_page uses)
//!   cargo run --example layout_reference -- --legacy     # legacy bitmap-font mode
//!   cargo run --example layout_reference -- --verbose    # also list each box off by > 0.5px
//!   cargo run --release --example layout_reference -- --time 200   # median layout time per fixture
//!
//! Gate: exits nonzero when a flex, grid or float fixture (name starts with `flex_`, `grid_` or
//! `float_`) has a box off by more than 0.5px, or a Chromium box with no webfold rect or a different
//! tag. Pass `--all` to gate every fixture.
//!
//! For every element Chromium renders (not in <head>, computed display != none), the matching
//! webfold box is looked up by DOM arena index. Each pair must also agree on tag name, or it is
//! counted as a tag mismatch and skipped. Chromium elements with no webfold rect are counted as
//! "missing". Deviation is measured on x, y, width and height, in CSS px.
//!

use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use webfold::headless::build_dom_tree;
use webfold::layout::{
    layout_page_with_geometry, layout_with, AnimationMode, ElementRect, LayoutOptions,
    NoImageSizes, RichEnv,
};
use webfold::render::FontBook;

const VIEWPORT_W: i64 = 800;
const VIEWPORT_H: i64 = 600;
const VERBOSE_THRESHOLD_PX: f64 = 0.5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Rich,
    Legacy,
}

/// One Chromium box, parsed from `chromium.json`.
struct ChromeBox {
    tag: String,
    index: usize,
    rendered: bool,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Default)]
struct Stats {
    chromium_rendered: usize,
    matched: usize,
    missing: usize,
    tag_mismatch: usize,
    /// Sum and count of absolute deviations over every (box, component) pair.
    dev_sum: f64,
    dev_n: usize,
    dev_max: f64,
    /// (element description, component, webfold value, chromium value) for the largest deviation.
    worst: Option<String>,
    details: Vec<String>,
}

fn parse_boxes(v: &Value) -> Result<Vec<ChromeBox>, Box<dyn Error>> {
    let arr = v.as_array().ok_or("fixture entry is not an array")?;
    let mut out = Vec::with_capacity(arr.len());
    for e in arr {
        out.push(ChromeBox {
            tag: e["tag"].as_str().ok_or("missing tag")?.to_string(),
            index: e["i"].as_u64().ok_or("missing i")? as usize,
            rendered: e["rendered"].as_bool().ok_or("missing rendered")?,
            x: e["x"].as_f64().ok_or("missing x")?,
            y: e["y"].as_f64().ok_or("missing y")?,
            w: e["w"].as_f64().ok_or("missing w")?,
            h: e["h"].as_f64().ok_or("missing h")?,
        });
    }
    Ok(out)
}

fn measure(
    name: &str,
    html: &str,
    chrome: &[ChromeBox],
    mode: Mode,
    env: &RichEnv<'_>,
    verbose: bool,
) -> Stats {
    let doc = build_dom_tree(html, "http://fixture.test/");
    let rects: Vec<ElementRect> = match mode {
        Mode::Rich => {
            layout_with(
                &doc,
                &LayoutOptions {
                    viewport_w: VIEWPORT_W,
                    viewport_h: VIEWPORT_H,
                    rich: Some(env),
                    extra_sheet: None,
                },
            )
            .rects
        }
        Mode::Legacy => layout_page_with_geometry(&doc, VIEWPORT_W, VIEWPORT_H).1,
    };
    let by_index: HashMap<usize, ElementRect> = rects.into_iter().map(|r| (r.el_idx, r)).collect();

    let mut st = Stats::default();
    for c in chrome.iter().filter(|c| c.rendered) {
        st.chromium_rendered += 1;
        let Some(r) = by_index.get(&c.index) else {
            st.missing += 1;
            continue;
        };
        let webfold_tag = doc
            .elements
            .get(c.index)
            .map(|el| el.tag_name.to_ascii_lowercase())
            .unwrap_or_default();
        if webfold_tag != c.tag {
            st.tag_mismatch += 1;
            continue;
        }
        st.matched += 1;
        let comps = [
            ("x", r.x as f64, c.x),
            ("y", r.y as f64, c.y),
            ("w", r.w as f64, c.w),
            ("h", r.h as f64, c.h),
        ];
        for (comp, wf, ch) in comps {
            let d = (wf - ch).abs();
            st.dev_sum += d;
            st.dev_n += 1;
            let desc = format!(
                "<{}> #{} {comp}: webfold {wf} vs chromium {ch:.3}",
                c.tag, c.index
            );
            if d > st.dev_max {
                st.dev_max = d;
                st.worst = Some(format!("{desc} (off by {d:.3}px)"));
            }
            if verbose && d > VERBOSE_THRESHOLD_PX {
                st.details
                    .push(format!("    {name}: {desc} (off by {d:.3}px)"));
            }
        }
    }
    st
}

/// Median wall-clock time of `reps` runs of `layout_with`, in microseconds.
fn time_layout(html: &str, env: &RichEnv<'_>, reps: usize) -> f64 {
    let doc = build_dom_tree(html, "http://fixture.test/");
    let opts = LayoutOptions {
        viewport_w: VIEWPORT_W,
        viewport_h: VIEWPORT_H,
        rich: Some(env),
        extra_sheet: None,
    };
    let mut samples: Vec<f64> = (0..reps.max(1))
        .map(|_| {
            let t = std::time::Instant::now();
            std::hint::black_box(layout_with(&doc, &opts));
            t.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    samples.sort_by(|a, b| a.total_cmp(b));
    samples[samples.len() / 2]
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let legacy = args.iter().any(|a| a == "--legacy");
    let verbose = args.iter().any(|a| a == "--verbose");
    let gate_all = args.iter().any(|a| a == "--all");
    let time_reps: Option<usize> = args
        .iter()
        .position(|a| a == "--time")
        .map(|i| args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(100));
    let mode = if legacy { Mode::Legacy } else { Mode::Rich };

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/layout_reference");
    let json: Value = serde_json::from_str(&fs::read_to_string(root.join("chromium.json"))?)?;
    let fixtures = json["fixtures"]
        .as_object()
        .ok_or("chromium.json has no fixtures object")?;
    let sorted: BTreeMap<&String, &Value> = fixtures.iter().collect();

    let book = FontBook::bundled()
        .ok_or("bundled fonts unavailable; build with the default `bundled-fonts` feature")?;
    let env = RichEnv {
        text: book,
        images: &NoImageSizes,
        animation: AnimationMode::default(),
        scrollbar_w: 0,
        caret: false,
    };

    let mode_name = if legacy { "legacy" } else { "rich" };
    println!(
        "webfold layout vs Chromium {} ({mode_name} mode, viewport {VIEWPORT_W}x{VIEWPORT_H})",
        json["chromium"].as_str().unwrap_or("unknown")
    );
    if time_reps.is_some() {
        println!("{:<34} {:>12}", "fixture", "layout us");
    } else {
        println!(
            "{:<28} {:>8} {:>8} {:>8} {:>7} {:>9} {:>9}",
            "fixture", "rendered", "matched", "missing", "tagmis", "max px", "mean px"
        );
    }

    let mut total = Stats::default();
    let mut total_fixtures = 0usize;
    let mut clean_fixtures = 0usize;
    let mut worst_overall: Option<(String, f64, String)> = None;
    let mut gate_failures: Vec<String> = Vec::new();
    let mut timing_total = 0.0f64;
    for (name, boxes_val) in sorted {
        let html = fs::read_to_string(root.join("fixtures").join(format!("{name}.html")))?;
        let chrome = parse_boxes(boxes_val)?;
        if let Some(reps) = time_reps {
            let us = time_layout(&html, &env, reps);
            timing_total += us;
            println!("{:<34} {:>12.1}", name, us);
            continue;
        }
        let st = measure(name, &html, &chrome, mode, &env, verbose);
        let gated = gate_all
            || name.starts_with("flex_")
            || name.starts_with("grid_")
            || name.starts_with("float_");
        if gated && (st.dev_max > VERBOSE_THRESHOLD_PX || st.missing > 0 || st.tag_mismatch > 0) {
            gate_failures.push(name.clone());
        }

        let mean = if st.dev_n == 0 {
            0.0
        } else {
            st.dev_sum / st.dev_n as f64
        };
        println!(
            "{:<28} {:>8} {:>8} {:>8} {:>7} {:>9.2} {:>9.2}",
            name, st.chromium_rendered, st.matched, st.missing, st.tag_mismatch, st.dev_max, mean
        );
        total_fixtures += 1;
        if st.dev_max <= VERBOSE_THRESHOLD_PX && st.missing == 0 && st.tag_mismatch == 0 {
            clean_fixtures += 1;
        }
        if let Some(w) = &st.worst {
            if worst_overall
                .as_ref()
                .is_none_or(|(_, m, _)| st.dev_max > *m)
            {
                worst_overall = Some((name.clone(), st.dev_max, w.clone()));
            }
        }
        for line in &st.details {
            println!("{line}");
        }
        total.chromium_rendered += st.chromium_rendered;
        total.matched += st.matched;
        total.missing += st.missing;
        total.tag_mismatch += st.tag_mismatch;
        total.dev_sum += st.dev_sum;
        total.dev_n += st.dev_n;
        total.dev_max = total.dev_max.max(st.dev_max);
    }

    if time_reps.is_some() {
        println!("TOTAL layout time (sum of per-fixture medians): {timing_total:.1} us");
        return Ok(());
    }
    let overall_mean = if total.dev_n == 0 {
        0.0
    } else {
        total.dev_sum / total.dev_n as f64
    };
    println!();
    println!(
        "TOTAL: {total_fixtures} fixtures, {} rendered Chromium boxes, {} matched, {} missing, {} tag mismatches",
        total.chromium_rendered, total.matched, total.missing, total.tag_mismatch
    );
    println!(
        "overall: max {:.2}px, mean {:.2}px over {} (box, component) pairs",
        total.dev_max, overall_mean, total.dev_n
    );
    println!(
        "fixtures with max <= {VERBOSE_THRESHOLD_PX}px and no missing or mismatched boxes: {clean_fixtures}/{total_fixtures}"
    );
    if let Some((name, _, w)) = worst_overall {
        println!("largest single deviation: [{name}] {w}");
    }
    if !gate_failures.is_empty() {
        eprintln!(
            "GATE FAILED: {} fixture(s) off by more than {VERBOSE_THRESHOLD_PX}px or with missing/mismatched boxes: {}",
            gate_failures.len(),
            gate_failures.join(", ")
        );
        std::process::exit(1);
    }
    println!("GATE PASSED: every gated fixture is within {VERBOSE_THRESHOLD_PX}px");
    Ok(())
}
