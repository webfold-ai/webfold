//! `bench/footprint_compare.rs` — cold-start + RSS footprint comparison.
//!
//! Drives a head-to-head footprint run between `webfold-view`'s M0
//! footprint binary and a Chromium-class browser binary, then emits a
//! JSON report. `PLAN.md` M3.3's gate command:
//!
//!   cargo run --release --bin footprint_compare -- --baseline chromium
//!
//! `webfold-view` side: spawns the `m0_footprint` binary in a child
//! process and reads `/usr/bin/time -v`'s stderr for `Maximum resident
//! set size`. Cold-start latency comes from the binary's own wall-clock
//! report.
//!
//! `chromium` side: looks for `chromium`, `chromium-browser`, or
//! `google-chrome` on `PATH`. If none is installed, the report records
//! `chromium_available: false` and skips the comparison rather than
//! fabricating a number.
//!
//! Self-comparison guard: if the resolved baseline path equals the
//! resolved self path, the gate exits RED. The negative mutation
//! control
//! `tools/webfold-view/mutants/footprint_compare_self_baseline.sh`
//! forces the baseline to `m0_footprint` and expects this guard to
//! fire.

#![allow(clippy::needless_raw_string_hashes)]

use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

/// The list of binaries to probe on `PATH` for the Chromium baseline.
/// Resolved in order; the first match wins.
const BASELINE_BINARY: &str = "chromium";

const BASELINE_BINARY_FALLBACKS: &[&str] = &["chromium-browser", "google-chrome"];

/// The webfold-view side. `cargo run --bin m0_footprint` would also
/// work; the resolved path keeps the spawn deterministic.
const SELF_BINARY: &str = "m0_footprint";

#[derive(Debug)]
struct SideReport {
    binary: String,
    available: bool,
    cold_start_ms: Option<u64>,
    rss_peak_kb: Option<u64>,
    wall_ms: u64,
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for entry in std::env::split_paths(&path_var) {
        let candidate = entry.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn resolve_baseline() -> Option<PathBuf> {
    if let Some(p) = find_on_path(BASELINE_BINARY) {
        return Some(p);
    }
    for fb in BASELINE_BINARY_FALLBACKS {
        if let Some(p) = find_on_path(fb) {
            return Some(p);
        }
    }
    None
}

fn measure(binary: &str) -> SideReport {
    let path = match find_on_path(binary) {
        Some(p) => p,
        None => {
            return SideReport {
                binary: binary.to_string(),
                available: false,
                cold_start_ms: None,
                rss_peak_kb: None,
                wall_ms: 0,
            };
        }
    };

    let started = Instant::now();
    let output = match Command::new("/usr/bin/time")
        .arg("-v")
        .arg(&path)
        .arg("--report")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            eprintln!("WARN: spawn of {} failed: {e}", path.display());
            return SideReport {
                binary: path.display().to_string(),
                available: false,
                cold_start_ms: None,
                rss_peak_kb: None,
                wall_ms: started.elapsed().as_millis() as u64,
            };
        }
    };
    let wall = started.elapsed().as_millis() as u64;

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let rss_peak_kb = parse_rss_peak_kb(&stderr);
    // m0_footprint prints cold_start_us=NNNNN to stdout (microseconds);
    // other tools may emit cold_start_ms= directly. Probe both, preferring
    // the ms form.
    let cold_start_ms =
        parse_cold_start_ms(&stderr).or_else(|| parse_cold_start_us(&stdout).map(|us| us / 1000));

    SideReport {
        binary: path.display().to_string(),
        available: output.status.success() || rss_peak_kb.is_some(),
        cold_start_ms,
        rss_peak_kb,
        wall_ms: wall,
    }
}

fn parse_rss_peak_kb(stderr: &str) -> Option<u64> {
    for line in stderr.lines() {
        // `/usr/bin/time -v` indents its output with a leading TAB.
        // Trim before matching so the prefix strips cleanly.
        let trimmed = line.trim_start();
        // `Maximum resident set size (kbytes): 12345`
        if let Some(rest) = trimmed.strip_prefix("Maximum resident set size (kbytes): ") {
            return rest.trim().parse().ok();
        }
    }
    None
}

fn parse_cold_start_ms(stderr: &str) -> Option<u64> {
    for line in stderr.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("cold_start_ms: ") {
            return rest.trim().parse().ok();
        }
    }
    None
}

fn parse_cold_start_us(stdout: &str) -> Option<u64> {
    for line in stdout.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("cold_start_us=") {
            return rest.trim().parse().ok();
        }
    }
    None
}

fn render_json(c: &SideReport, s: &SideReport) -> String {
    let rss_ratio = match (c.rss_peak_kb, s.rss_peak_kb) {
        (Some(cr), Some(sr)) if sr > 0 => Some(cr as f64 / sr as f64),
        _ => None,
    };
    let cs_ratio = match (c.cold_start_ms, s.cold_start_ms) {
        (Some(cr), Some(sr)) if sr > 0 => Some(cr as f64 / sr as f64),
        _ => None,
    };
    let rss_delta = match (c.rss_peak_kb, s.rss_peak_kb) {
        (Some(cr), Some(sr)) => Some(cr as i64 - sr as i64),
        _ => None,
    };
    let cs_delta = match (c.cold_start_ms, s.cold_start_ms) {
        (Some(cr), Some(sr)) => Some(cr as i64 - sr as i64),
        _ => None,
    };
    let note = if !c.available {
        "Chromium baseline not available on this host; webfold-view measurements only."
    } else {
        "Chromium baseline available; ratio reported as baseline / webfold-view."
    };
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"schema_version\": \"1.0.0\",\n");
    out.push_str("  \"tool\": \"bench/footprint_compare.rs\",\n");
    out.push_str("  \"baseline_label\": \"chromium\",\n");
    out.push_str("  \"self_label\": \"webfold-view\",\n");
    push_side(&mut out, "chromium", c, 2);
    push_side(&mut out, "webfold_view", s, 2);
    out.push_str("  \"summary\": {\n");
    push_opt(
        &mut out,
        "    \"rss_ratio\"",
        &rss_ratio.map(format_f64),
        ",\n",
    );
    push_opt(
        &mut out,
        "    \"cold_start_ratio\"",
        &cs_ratio.map(format_f64),
        ",\n",
    );
    push_opt(
        &mut out,
        "    \"rss_delta_kb\"",
        &rss_delta.map(|v| v.to_string()),
        ",\n",
    );
    push_opt(
        &mut out,
        "    \"cold_start_delta_ms\"",
        &cs_delta.map(|v| v.to_string()),
        ",\n",
    );
    out.push_str(&format!("    \"note\": \"{}\"\n", note));
    out.push_str("  }\n");
    out.push_str("}\n");
    out
}

fn push_side(out: &mut String, key: &str, s: &SideReport, indent: usize) {
    let pad = " ".repeat(indent);
    out.push_str(&format!("  \"{key}\": {{\n"));
    out.push_str(&format!(
        "{pad}    \"binary\": \"{}\",\n",
        json_escape(&s.binary)
    ));
    out.push_str(&format!("{pad}    \"available\": {},\n", s.available));
    push_opt(
        out,
        &format!("{pad}    \"cold_start_ms\""),
        &s.cold_start_ms.map(|v| v.to_string()),
        ",\n",
    );
    push_opt(
        out,
        &format!("{pad}    \"rss_peak_kb\""),
        &s.rss_peak_kb.map(|v| v.to_string()),
        ",\n",
    );
    out.push_str(&format!("{pad}    \"wall_ms\": {}\n", s.wall_ms));
    out.push_str("  },\n");
}

fn push_opt(out: &mut String, key: &str, v: &Option<String>, suffix: &str) {
    match v {
        Some(s) => out.push_str(&format!("{key}: {s}{suffix}")),
        None => out.push_str(&format!("{key}: null{suffix}")),
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn format_f64(v: f64) -> String {
    if v.is_finite() {
        format!("{:.4}", v)
    } else {
        "null".to_string()
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut baseline_label = "chromium".to_string();
    while let Some(a) = args.next() {
        if a == "--baseline" {
            if let Some(v) = args.next() {
                baseline_label = v;
            }
        }
    }

    let baseline_path = if baseline_label == "chromium" {
        resolve_baseline()
    } else {
        find_on_path(&baseline_label)
    };
    let baseline_for_report = baseline_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| baseline_label.clone());
    let self_path = find_on_path(SELF_BINARY);

    // Self-comparison guard.
    if let (Some(b), Some(s)) = (baseline_path.as_ref(), self_path.as_ref()) {
        if b == s {
            eprintln!(
                "FAIL: baseline binary resolves to the same path as the self binary ({}) \
                 — the comparison would always be a self-comparison.",
                b.display()
            );
            return ExitCode::from(1);
        }
    }

    let c_side = match baseline_path.as_ref() {
        Some(p) => measure(&p.display().to_string()),
        None => SideReport {
            binary: baseline_for_report.clone(),
            available: false,
            cold_start_ms: None,
            rss_peak_kb: None,
            wall_ms: 0,
        },
    };
    let s_side = measure(SELF_BINARY);

    let json = render_json(&c_side, &s_side);
    println!("{json}");
    if !c_side.available && !s_side.available {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}
