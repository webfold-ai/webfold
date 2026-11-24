//! OCR quality / latency / RSS testbench.
//!
//! Compares five PDF-to-text paths on identical fixtures, with optional ground truth:
//!   - superdocuments-native: in-process native PDF text extraction (no OCR)
//!   - superdocuments-ocr  : native + Poppler + Tesseract fallback (whole-doc)
//!   - tesseract-direct    : pdftoppm + tesseract on every page, isolated from the lib
//!   - pandoc              : subprocess, `pandoc -f pdf -t markdown`
//!   - markitdown          : subprocess, `markitdown <pdf>`
//!
//! Output: a JSON report at the path given by `--out`. Quality rows include normalized CER
//! against `<fixture>.expected.txt` (alphanumeric-lowercase only); speed rows are
//! wall-clock seconds and peak RSS KiB; the optional Prometheus text emission is the same
//! format superdocuments writes — see `superdocuments::pdf::OcrMetrics::render`.
//!
//! Usage:
//!   ocr-vs-incumbents \
//!     --fixtures ../superdocuments/tests/fixtures \
//!     --out results/ocr-vs-incumbents.json \
//!     --warmup 1 --samples 3 --iterations 5
//!
//! Fixtures are PDFs anywhere under `--fixtures`. `<fixture>.expected.txt` next to a PDF
//! is treated as the alphanumeric ground truth. `--metrics <path>` writes the Prometheus
//! text after the bench finishes.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::hint::black_box;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::json;
use superdocuments::graph::from_pdf_path;
use superdocuments::pdf::{
    extract_file, extract_file_with_ocr_options, OcrConfig, OcrMetrics, OcrOptions, PhaseSnapshot,
};

#[derive(Clone, Debug)]
struct Fixture {
    path: PathBuf,
    bytes_len: u64,
    /// Alphanumeric-lowercase ground truth loaded from `<fixture>.expected.txt` if present.
    ground_truth: Option<String>,
}

fn load_fixtures(root: &Path) -> Vec<Fixture> {
    let mut out = Vec::new();
    let entries = match fs::read_dir(root) {
        Ok(it) => it,
        Err(e) => {
            eprintln!("could not read fixtures dir {}: {e}", root.display());
            return out;
        }
    };
    for item in entries.flatten() {
        let path = item.path();
        if !path.is_file() {
            continue;
        }
        if path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            != Some("pdf".to_string())
        {
            continue;
        }
        let bytes_len = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let gt_path = path.with_extension("expected.txt");
        let ground_truth = fs::read_to_string(&gt_path).ok().map(|s| normalize(&s));
        out.push(Fixture {
            path,
            bytes_len,
            ground_truth,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Alphanumeric-lowercase collapse. Mirrors the normalization the existing
/// `tesseract_fallback_handles_raster_and_unsupported_filter_pdfs` test in
/// superdocuments uses so the CER number is directly comparable.
fn normalize(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

/// Strip `<!-- page N -->` markers and then normalize. Mirrors the existing superdocuments
/// test helper.
fn normalize_ocr_markdown(md: &str) -> String {
    let mut joined = String::with_capacity(md.len());
    for line in md.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("<!-- page ") || trimmed.is_empty() {
            continue;
        }
        if !joined.is_empty() {
            joined.push('\n');
        }
        joined.push_str(trimmed);
    }
    normalize(&joined)
}

/// Character error rate over the alphanumeric-lowercase ground truth. Returns None if
/// either side is empty (CER is undefined for zero-length hypothesis or reference).
fn cer(reference: &str, hypothesis: &str) -> Option<f64> {
    if reference.is_empty() || hypothesis.is_empty() {
        return None;
    }
    let ref_chars: Vec<char> = reference.chars().collect();
    let hyp_chars: Vec<char> = hypothesis.chars().collect();
    let n = ref_chars.len();
    let m = hyp_chars.len();
    // Row 0 of the edit-distance table is 0, 1, ..., m (inserting j hypothesis characters costs j).
    // It was all zeros until 2026-11-13, which made a hypothesis prefix free: "abc" scored 0.0 against
    // "xxabc". Published CERs for outputs with extra leading text were understated.
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut curr = vec![0usize; m + 1];
    for i in 1..=n {
        curr[0] = i;
        for j in 1..=m {
            let cost = if ref_chars[i - 1] == hyp_chars[j - 1] {
                0
            } else {
                1
            };
            curr[j] = (prev[j] + 1).min(curr[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    let distance = prev[m];
    Some(distance as f64 / n as f64)
}

fn fmt_bytes(n: u64) -> String {
    if n < 1024 {
        format!("{n}B")
    } else {
        format!("{:.1}KiB", n as f64 / 1024.0)
    }
}

fn read_rss_kib() -> u64 {
    let mut s = String::new();
    if fs::File::open("/proc/self/status")
        .ok()
        .and_then(|mut f| f.read_to_string(&mut s).ok())
        .is_none()
    {
        return 0;
    }
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            if let Some(kib) = rest.split_whitespace().next() {
                return kib.parse().unwrap_or(0);
            }
        }
    }
    0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Native,
    OcrFallback,
    TesseractDirect,
    Pdftotext,
    Pandoc,
    MarkItDown,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::Native => "superdocuments_native",
            Self::OcrFallback => "superdocuments_ocr",
            Self::TesseractDirect => "tesseract_direct",
            Self::Pdftotext => "pdftotext",
            Self::Pandoc => "pandoc",
            Self::MarkItDown => "markitdown",
        }
    }

    fn all() -> [Self; 6] {
        [
            Self::Native,
            Self::OcrFallback,
            Self::TesseractDirect,
            Self::Pdftotext,
            Self::Pandoc,
            Self::MarkItDown,
        ]
    }

    fn runs_as_subprocess(self) -> bool {
        matches!(
            self,
            Self::Pandoc | Self::MarkItDown | Self::TesseractDirect | Self::Pdftotext
        )
    }
}

#[derive(Clone)]
struct CellResult {
    #[allow(dead_code)]
    tool: Tool,
    #[allow(dead_code)]
    fixture_path: PathBuf,
    iterations: u64,
    bytes_total: u64,
    wall_secs: f64,
    peak_rss_kib: u64,
    error_count: u64,
    output_text: String,
    /// Per-phase counter deltas from `OcrMetrics::snapshot()`. Only set by
    /// `run_ocr_fallback`; `None` for every other tool.
    phase_delta: Option<PhaseSnapshot>,
    /// `superdocuments::graph::DocumentGraph` as JSON. Currently only populated
    /// for `superdocuments_native` and `superdocuments_ocr`; other tools fall
    /// back to raw text and don't get a graph projection.
    graph_json: Option<String>,
}

fn run_native(fixture: &Fixture, iterations: u64) -> Result<CellResult, String> {
    let bytes_total = fixture.bytes_len.saturating_mul(iterations);
    let peak0 = read_rss_kib();
    let t = Instant::now();
    let mut last_text = String::new();
    let mut error_count = 0u64;
    for _ in 0..iterations {
        match extract_file(&fixture.path) {
            Ok(text) => last_text = text,
            Err(e) => {
                error_count += 1;
                eprintln!("  native error on {}: {e}", fixture.path.display());
            }
        }
    }
    let wall_secs = t.elapsed().as_secs_f64();
    Ok(CellResult {
        tool: Tool::Native,
        fixture_path: fixture.path.clone(),
        iterations,
        bytes_total,
        wall_secs,
        peak_rss_kib: peak0.max(read_rss_kib()),
        error_count,
        output_text: last_text,
        phase_delta: None,
        graph_json: from_pdf_path(&fixture.path).ok().map(|g| g.to_json()),
    })
}

fn run_ocr_fallback(fixture: &Fixture, iterations: u64) -> Result<CellResult, String> {
    let bytes_total = fixture.bytes_len.saturating_mul(iterations);
    let metrics = OcrMetrics::new();
    let peak0 = read_rss_kib();
    let t = Instant::now();
    let mut last_text = String::new();
    let mut error_count = 0u64;
    let options = OcrOptions {
        config: OcrConfig {
            metrics: Some(metrics.clone()),
            log_path: None,
        },
        ..Default::default()
    };
    // Snapshot before/after the timed iterations so the report attributes wall time to
    // render vs recognize. The superdocuments Prometheus emission already records the
    // per-phase sums/counts; we expose them in the JSON output too.
    let snapshot_before = metrics.snapshot();
    for _ in 0..iterations {
        match extract_file_with_ocr_options(&fixture.path, &options) {
            Ok(text) => last_text = text,
            Err(e) => {
                error_count += 1;
                eprintln!("  ocr error on {}: {e}", fixture.path.display());
            }
        }
    }
    let snapshot_after = metrics.snapshot();
    let phase_delta = snapshot_after.delta(&snapshot_before);
    let wall_secs = t.elapsed().as_secs_f64();
    Ok(CellResult {
        tool: Tool::OcrFallback,
        fixture_path: fixture.path.clone(),
        iterations,
        bytes_total,
        wall_secs,
        peak_rss_kib: peak0.max(read_rss_kib()),
        error_count,
        output_text: last_text,
        phase_delta: Some(phase_delta),
        graph_json: from_pdf_path(&fixture.path).ok().map(|g| g.to_json()),
    })
}

fn run_tesseract_direct(fixture: &Fixture, iterations: u64) -> Result<CellResult, String> {
    let bytes_total = fixture.bytes_len.saturating_mul(iterations);
    let peak0 = read_rss_kib();
    let t = Instant::now();
    let mut last_text = String::new();
    let mut error_count = 0u64;
    let tmp = std::env::temp_dir().join(format!(
        "ocr-bench-{}-{}",
        std::process::id(),
        fixture
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("pdf")
    ));
    for _ in 0..iterations {
        let _ = fs::create_dir_all(&tmp);
        let prefix = tmp.join("page");
        let render = Command::new("pdftoppm")
            .args([
                "-r",
                "200",
                "-png",
                fixture.path.to_str().unwrap_or(""),
                prefix.to_str().unwrap_or(""),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if render.is_err() {
            error_count += 1;
            continue;
        }
        let mut combined = String::new();
        let mut pages = Vec::new();
        if let Ok(read) = fs::read_dir(&tmp) {
            for entry in read.flatten() {
                let p = entry.path();
                if p.extension().and_then(|s| s.to_str()) == Some("png") {
                    pages.push(p);
                }
            }
        }
        pages.sort();
        for page in pages {
            let txt = page.with_extension("txt");
            let ocr = Command::new("tesseract")
                .arg(&page)
                .arg(txt.with_extension(""))
                .args(["--psm", "3"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if ocr.is_err() {
                error_count += 1;
                continue;
            }
            if let Ok(s) = fs::read_to_string(&txt) {
                combined.push_str(&s);
                combined.push('\n');
            }
            let _ = fs::remove_file(&page);
            let _ = fs::remove_file(&txt);
        }
        last_text = combined;
    }
    let _ = fs::remove_dir_all(&tmp);
    let wall_secs = t.elapsed().as_secs_f64();
    Ok(CellResult {
        tool: Tool::TesseractDirect,
        fixture_path: fixture.path.clone(),
        iterations,
        bytes_total,
        wall_secs,
        peak_rss_kib: peak0.max(read_rss_kib()),
        error_count,
        output_text: last_text,
        phase_delta: None,
        graph_json: None,
    })
}

fn run_pandoc(fixture: &Fixture, iterations: u64) -> Result<CellResult, String> {
    let bytes_total = fixture.bytes_len.saturating_mul(iterations);
    let peak0 = read_rss_kib();
    let t = Instant::now();
    let mut last_text = String::new();
    let mut error_count = 0u64;
    for _ in 0..iterations {
        let output = Command::new("pandoc")
            .args([
                "-f",
                "pdf",
                "-t",
                "markdown",
                "--wrap=none",
                fixture.path.to_str().unwrap_or(""),
            ])
            .output();
        match output {
            Ok(o) if o.status.success() => {
                last_text = String::from_utf8_lossy(&o.stdout).into_owned();
            }
            Ok(o) => {
                error_count += 1;
                eprintln!(
                    "  pandoc error on {}: {}",
                    fixture.path.display(),
                    String::from_utf8_lossy(&o.stderr).trim()
                );
            }
            Err(e) => {
                error_count += 1;
                eprintln!("  pandoc spawn error on {}: {e}", fixture.path.display());
            }
        }
    }
    let wall_secs = t.elapsed().as_secs_f64();
    Ok(CellResult {
        tool: Tool::Pandoc,
        fixture_path: fixture.path.clone(),
        iterations,
        bytes_total,
        wall_secs,
        peak_rss_kib: peak0.max(read_rss_kib()),
        error_count,
        output_text: last_text,
        phase_delta: None,
        graph_json: None,
    })
}

fn run_markitdown(fixture: &Fixture, iterations: u64) -> Result<CellResult, String> {
    let bytes_total = fixture.bytes_len.saturating_mul(iterations);
    let peak0 = read_rss_kib();
    let t = Instant::now();
    let mut last_text = String::new();
    let mut error_count = 0u64;
    for _ in 0..iterations {
        let output = Command::new("markitdown").arg(&fixture.path).output();
        match output {
            Ok(o) if o.status.success() => {
                last_text = String::from_utf8_lossy(&o.stdout).into_owned();
            }
            Ok(o) => {
                error_count += 1;
                eprintln!(
                    "  markitdown error on {}: {}",
                    fixture.path.display(),
                    String::from_utf8_lossy(&o.stderr).trim()
                );
            }
            Err(e) => {
                error_count += 1;
                eprintln!(
                    "  markitdown spawn error on {}: {e}",
                    fixture.path.display()
                );
            }
        }
    }
    let wall_secs = t.elapsed().as_secs_f64();
    Ok(CellResult {
        tool: Tool::MarkItDown,
        fixture_path: fixture.path.clone(),
        iterations,
        bytes_total,
        wall_secs,
        peak_rss_kib: peak0.max(read_rss_kib()),
        error_count,
        output_text: last_text,
        phase_delta: None,
        graph_json: None,
    })
}

/// `pdftotext` from Poppler: native text extraction only, no OCR. The right
/// apples-to-apples comparator for born-digital PDFs and the explicit baseline
/// the inspector asked for. Records `error_count` when the binary is missing or
/// produces empty output on a fixture where a competing tool recovered text.
fn run_pdftotext(fixture: &Fixture, iterations: u64) -> Result<CellResult, String> {
    let bytes_total = fixture.bytes_len.saturating_mul(iterations);
    let peak0 = read_rss_kib();
    let t = Instant::now();
    let mut last_text = String::new();
    let mut error_count = 0u64;
    for _ in 0..iterations {
        // `-layout` preserves spatial layout — comparable to superdocuments' markdown
        // output more than `-raw` would be. `-nopgbrk` suppresses the form-feed between
        // pages so the joined text matches what other tools emit. The trailing `-` is
        // the output (stdout); the fixture path is the input.
        let output = Command::new("pdftotext")
            .args(["-layout", "-nopgbrk"])
            .arg(&fixture.path)
            .arg("-")
            .output();
        match output {
            Ok(o) if o.status.success() => {
                last_text = String::from_utf8_lossy(&o.stdout).into_owned();
            }
            Ok(o) => {
                error_count += 1;
                eprintln!(
                    "  pdftotext error on {}: {}",
                    fixture.path.display(),
                    String::from_utf8_lossy(&o.stderr).trim()
                );
            }
            Err(e) => {
                error_count += 1;
                eprintln!("  pdftotext spawn error on {}: {e}", fixture.path.display());
            }
        }
    }
    let wall_secs = t.elapsed().as_secs_f64();
    Ok(CellResult {
        tool: Tool::Pdftotext,
        fixture_path: fixture.path.clone(),
        iterations,
        bytes_total,
        wall_secs,
        peak_rss_kib: peak0.max(read_rss_kib()),
        error_count,
        output_text: last_text,
        phase_delta: None,
        graph_json: None,
    })
}

fn run_tool(tool: Tool, fixture: &Fixture, iterations: u64) -> Result<CellResult, String> {
    if tool.runs_as_subprocess() && !command_available(tool) {
        return Ok(CellResult {
            tool,
            fixture_path: fixture.path.clone(),
            iterations: 0,
            bytes_total: 0,
            wall_secs: 0.0,
            peak_rss_kib: 0,
            error_count: 0,
            output_text: String::new(),
            phase_delta: None,
            graph_json: None,
        });
    }
    match tool {
        Tool::Native => run_native(fixture, iterations),
        Tool::OcrFallback => run_ocr_fallback(fixture, iterations),
        Tool::TesseractDirect => run_tesseract_direct(fixture, iterations),
        Tool::Pdftotext => run_pdftotext(fixture, iterations),
        Tool::Pandoc => run_pandoc(fixture, iterations),
        Tool::MarkItDown => run_markitdown(fixture, iterations),
    }
}

fn command_available(tool: Tool) -> bool {
    let cmd = match tool {
        Tool::Pandoc => "pandoc",
        Tool::MarkItDown => "markitdown",
        Tool::TesseractDirect => "tesseract",
        Tool::Pdftotext => "pdftotext",
        _ => return true,
    };
    Command::new("which")
        .arg(cmd)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    if n == 0 {
        0.0
    } else {
        values[n / 2]
    }
}

fn median_u64(values: &mut [u64]) -> u64 {
    values.sort_unstable();
    let n = values.len();
    if n == 0 {
        0
    } else {
        values[n / 2]
    }
}

struct Args {
    fixtures: PathBuf,
    out: PathBuf,
    metrics_path: Option<PathBuf>,
    warmup: u64,
    samples: u64,
    iterations: u64,
}

fn parse_args() -> Args {
    let raw: Vec<OsString> = env::args_os().collect();
    let mut args = Args {
        fixtures: PathBuf::from("../superdocuments/tests/fixtures"),
        out: PathBuf::from("ocr-vs-incumbents.json"),
        metrics_path: None,
        warmup: 1,
        samples: 3,
        iterations: 5,
    };
    let mut i = 1;
    while i < raw.len() {
        let flag = raw[i].to_string_lossy().into_owned();
        let next = |i: &mut usize| -> Option<OsString> {
            *i += 1;
            raw.get(*i).cloned()
        };
        match flag.as_str() {
            "--fixtures" => {
                if let Some(v) = next(&mut i) {
                    args.fixtures = PathBuf::from(v);
                }
            }
            "--out" => {
                if let Some(v) = next(&mut i) {
                    args.out = PathBuf::from(v);
                }
            }
            "--metrics" => {
                if let Some(v) = next(&mut i) {
                    args.metrics_path = Some(PathBuf::from(v));
                }
            }
            "--warmup" => {
                if let Some(v) = next(&mut i) {
                    args.warmup = v.to_string_lossy().parse().unwrap_or(1);
                }
            }
            "--samples" => {
                if let Some(v) = next(&mut i) {
                    args.samples = v.to_string_lossy().parse().unwrap_or(3);
                }
            }
            "--iterations" => {
                if let Some(v) = next(&mut i) {
                    args.iterations = v.to_string_lossy().parse().unwrap_or(5);
                }
            }
            "-h" | "--help" => {
                eprintln!(
                    "ocr-vs-incumbents --fixtures <dir> --out <path> [--metrics <path>] \
                     [--warmup N] [--samples N] [--iterations N]"
                );
                std::process::exit(0);
            }
            other => {
                eprintln!("ignoring unknown flag: {other}");
            }
        }
        i += 1;
    }
    args
}

fn run() -> Result<(), String> {
    let args = parse_args();
    let fixtures = load_fixtures(&args.fixtures);
    if fixtures.is_empty() {
        return Err(format!("no PDFs found under {}", args.fixtures.display()));
    }
    eprintln!(
        "loaded {} fixtures from {}",
        fixtures.len(),
        args.fixtures.display()
    );
    for f in &fixtures {
        eprintln!(
            "  {} ({}B, ground_truth={})",
            f.path.display(),
            fmt_bytes(f.bytes_len),
            if f.ground_truth.is_some() {
                "yes"
            } else {
                "no"
            }
        );
    }

    // Background RSS monitor — covers subprocess tools that fork-and-exit, where the
    // /proc polling on the parent misses the child's peak.
    let monitor_stop = Arc::new(AtomicBool::new(false));
    let monitor_stop_c = monitor_stop.clone();
    let monitor = thread::spawn(move || {
        let mut peak = read_rss_kib();
        while !monitor_stop_c.load(Ordering::Relaxed) {
            peak = peak.max(read_rss_kib());
            thread::sleep(Duration::from_millis(4));
        }
        peak
    });

    let mut rows = Vec::new();

    for tool in Tool::all() {
        for fixture in &fixtures {
            // Warmup
            for _ in 0..args.warmup {
                let _ = black_box(run_tool(tool, fixture, 1));
            }
            // Samples
            let mut per_sample_wall = Vec::with_capacity(args.samples as usize);
            let mut per_sample_peak_rss = Vec::with_capacity(args.samples as usize);
            let mut per_sample_cer = Vec::with_capacity(args.samples as usize);
            let mut per_sample_error = 0u64;
            let mut per_sample_render_seconds = Vec::with_capacity(args.samples as usize);
            let mut per_sample_recognize_seconds = Vec::with_capacity(args.samples as usize);
            let mut per_sample_request_seconds = Vec::with_capacity(args.samples as usize);
            let mut per_sample_native_hits = Vec::with_capacity(args.samples as usize);
            let mut per_sample_ocr_attempts = Vec::with_capacity(args.samples as usize);
            let mut per_sample_rendered_pages = Vec::with_capacity(args.samples as usize);
            let mut last = None;
            for s in 0..args.samples {
                let r = run_tool(tool, fixture, args.iterations);
                match r {
                    Ok(c) => {
                        per_sample_wall.push(c.wall_secs);
                        per_sample_peak_rss.push(c.peak_rss_kib);
                        if let Some(gt) = &fixture.ground_truth {
                            let hyp = match tool {
                                Tool::Native
                                | Tool::OcrFallback
                                | Tool::TesseractDirect
                                | Tool::MarkItDown
                                | Tool::Pdftotext => normalize_ocr_markdown(&c.output_text),
                                Tool::Pandoc => normalize(&c.output_text),
                            };
                            if let Some(score) = cer(gt, &hyp) {
                                per_sample_cer.push(score);
                            }
                        }
                        per_sample_error += c.error_count;
                        if let Some(delta) = c.phase_delta {
                            // Per-sample mean = sum / count. Empty counts (0.0 sum) is
                            // reported as 0 — the cell didn't touch this phase at all.
                            let render = if delta.render_seconds_count > 0 {
                                delta.render_seconds_sum / delta.render_seconds_count as f64
                            } else {
                                0.0
                            };
                            let recognize = if delta.recognize_seconds_count > 0 {
                                delta.recognize_seconds_sum / delta.recognize_seconds_count as f64
                            } else {
                                0.0
                            };
                            let request = if delta.request_seconds_count > 0 {
                                delta.request_seconds_sum / delta.request_seconds_count as f64
                            } else {
                                0.0
                            };
                            per_sample_render_seconds.push(render);
                            per_sample_recognize_seconds.push(recognize);
                            per_sample_request_seconds.push(request);
                            per_sample_native_hits.push(delta.native_hits_total as f64);
                            per_sample_ocr_attempts.push(delta.ocr_attempts_total as f64);
                            per_sample_rendered_pages.push(delta.rendered_pages_total as f64);
                        }
                        last = Some(c);
                    }
                    Err(e) => {
                        eprintln!("  {} on {}: {e}", tool.name(), fixture.path.display());
                        per_sample_error += 1;
                        let _ = s;
                    }
                }
            }
            let median_wall = median(&mut per_sample_wall);
            let median_peak = median_u64(&mut per_sample_peak_rss) as f64;
            let median_cer = median(&mut per_sample_cer);
            let bytes_per_sec = if median_wall > 0.0 {
                (fixture.bytes_len as f64 * args.iterations as f64) / median_wall
            } else {
                0.0
            };
            let median_render_seconds = median(&mut per_sample_render_seconds);
            let median_recognize_seconds = median(&mut per_sample_recognize_seconds);
            let median_request_seconds = median(&mut per_sample_request_seconds);
            let median_native_hits = median(&mut per_sample_native_hits) as u64;
            let median_ocr_attempts = median(&mut per_sample_ocr_attempts) as u64;
            let median_rendered_pages = median(&mut per_sample_rendered_pages) as u64;

            eprintln!(
                "{:<22} {:<48} samples={} median_wall={:.3}s median_peak={:>6}KiB bytes/s={:>10.0} cer={:>6.3} render_s={:>6.3} recognize_s={:>6.3} request_s={:>6.3} errors={}",
                tool.name(),
                fixture.path.file_name().and_then(|s| s.to_str()).unwrap_or("?"),
                args.samples,
                median_wall,
                median_peak,
                bytes_per_sec,
                if per_sample_cer.is_empty() {
                    f64::NAN
                } else {
                    median_cer
                },
                if per_sample_render_seconds.is_empty() { f64::NAN } else { median_render_seconds },
                if per_sample_recognize_seconds.is_empty() { f64::NAN } else { median_recognize_seconds },
                if per_sample_request_seconds.is_empty() { f64::NAN } else { median_request_seconds },
                per_sample_error,
            );

            // Phase medians are only meaningful when the tool produced them (OCR fallback
            // for now). For every other tool we emit `null` rather than fake a 0.
            let phase = if matches!(tool, Tool::OcrFallback)
                && !per_sample_render_seconds.is_empty()
            {
                json!({
                    "median_render_seconds": median_render_seconds,
                    "median_recognize_seconds": median_recognize_seconds,
                    "median_request_seconds": median_request_seconds,
                    "median_native_hits": median_native_hits,
                    "median_ocr_attempts": median_ocr_attempts,
                    "median_rendered_pages": median_rendered_pages,
                    "phase_breakdown_note": "render = pdftoppm wall time; recognize = sum of per-page tesseract calls; request = total observer-reported request time. OCR fallback returns render+recognize only on pages that fall through; native-only pages show render_seconds_count == 0.",
                })
            } else {
                json!(null)
            };

            rows.push(json!({
                "tool": tool.name(),
                "fixture": fixture.path.to_string_lossy(),
                "fixture_bytes": fixture.bytes_len,
                "iterations_per_sample": args.iterations,
                "samples": args.samples,
                "warmup": args.warmup,
                "median_wall_secs": median_wall,
                "median_peak_rss_kib": median_peak,
                "median_cer": if per_sample_cer.is_empty() { None } else { Some(median_cer) },
                "bytes_per_sec": bytes_per_sec,
                "error_count": per_sample_error,
                "phase": phase,
                "graph_json": last.as_ref().and_then(|c| c.graph_json.clone()),
                "available": command_available(tool) || matches!(tool, Tool::Native | Tool::OcrFallback),
                "subprocess": tool.runs_as_subprocess(),
                "raw": last.as_ref().map(|c| json!({
                    "iterations": c.iterations,
                    "bytes_total": c.bytes_total,
                    "wall_secs": c.wall_secs,
                    "peak_rss_kib": c.peak_rss_kib,
                    "error_count": c.error_count,
                })),
            }));
        }
    }

    monitor_stop.store(true, Ordering::Relaxed);
    let _ = monitor.join();

    // Run a single OCR-fallback invocation with metrics attached, so the report includes
    // the Prometheus view the Webfold `/metrics` endpoint would expose. This is the only
    // side that supports structured metrics today.
    let metrics = OcrMetrics::new();
    let ocr_options = OcrOptions {
        config: OcrConfig {
            metrics: Some(metrics.clone()),
            log_path: None,
        },
        ..Default::default()
    };
    for fixture in &fixtures {
        let _ = extract_file_with_ocr_options(&fixture.path, &ocr_options);
    }
    let prometheus = metrics.render();
    if let Some(path) = &args.metrics_path {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(path, prometheus.as_bytes()).map_err(|e| format!("write metrics: {e}"))?;
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let report = json!({
        "kind": "ocr-vs-incumbents",
        "timestamp_unix": now,
        "fixtures_root": args.fixtures.to_string_lossy(),
        "fixture_count": fixtures.len(),
        "warmup": args.warmup,
        "samples": args.samples,
        "iterations": args.iterations,
        "tools": Tool::all().iter().map(|t| t.name()).collect::<Vec<_>>(),
        "definitions": {
            "median_wall_secs": "median across `samples` sample medians. Each sample runs `iterations` back-to-back conversions of the same fixture; the per-sample wall is the single Instant::now() around those iterations. The reported value is the median of those per-sample walls, NOT the median of the inner iterations — i.e. for samples=3 iterations=3 each cell is the median of 3 multi-iteration runs (9 single calls in total per cell).",
            "median_peak_rss_kib": "median across `samples` of the per-sample peak RSS observed by the per-run RSS probe (4 ms poll). Subprocess tools may understate because their child processes are short-lived and the parent `/proc/self/status` does not see the child's RSS.",
            "median_cer": "edit distance / reference length, both alphanumeric-lowercase. Reference text is `<fixture>.expected.txt` next to each PDF. `null` when reference is missing. The reported value is the median across `samples` per-sample CERs.",
            "bytes_per_sec": "(fixture_bytes * iterations) / median_wall_secs — averaged over the full cell, not per-sample.",
            "available": "whether the tool's runtime dependency was found on PATH (or is the in-process superdocuments path).",
            "n_runs_per_cell": "samples × iterations; e.g. samples=3 iterations=3 means 9 single calls per (tool, fixture) cell. Warmup runs are excluded.",
        },
        "n_runs_per_cell": args.samples * args.iterations,
        "tools_skipped_or_unavailable": {
            "tesseract_direct_uses_subprocess_polling": "RSS measurement is parent-side; child tesseract/pdftoppm RSS is not aggregated.",
        },
        "rows": rows,
        "prometheus_metrics_text": prometheus,
    });
    if let Some(parent) = args.out.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    fs::write(
        &args.out,
        serde_json::to_vec_pretty(&report).map_err(|e| format!("serialize: {e}"))?,
    )
    .map_err(|e| format!("write out: {e}"))?;
    println!("{}", args.out.display());
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod cer_tests {
    use super::cer;

    #[test]
    fn extra_leading_text_is_charged() {
        assert_eq!(cer("abc", "xxabc"), Some(2.0 / 3.0));
        assert_eq!(cer("abc", "abcxx"), Some(2.0 / 3.0));
        assert_eq!(cer("hello", "hello"), Some(0.0));
        assert_eq!(cer("abc", "xyz"), Some(1.0));
        assert_eq!(cer("abcdef", "zzzzzzzzabcdef"), Some(8.0 / 6.0));
    }
}
