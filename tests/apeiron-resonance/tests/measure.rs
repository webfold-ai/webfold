use apeiron_resonance_seam::ApeironResonance;
use std::io::Write;
use std::time::Instant;

fn log(line: &str) {
    let mut f = std::fs::OpenOptions::new()
        .create(true).append(true).open("/home/ctown/projects/worktrees/webfold-scanner/apeiron-measure.log")
        .unwrap();
    writeln!(f, "{}", line).unwrap();
    println!("{}", line);
}

fn rss_kb() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            return rest.trim().split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0);
        }
    }
    0
}

#[test]
fn measure_corpus_build() {
    log("=== Apeiron resonance measurement (KGRAM=8) ===");
    let path = std::path::Path::new("/home/ctown/projects/pii-svc/benchmarks/corpus/corpus.jsonl");
    let text = std::fs::read_to_string(path).expect("read corpus");
    let bytes = text.as_bytes();
    let rss0 = rss_kb();
    let t0 = Instant::now();
    let ar = ApeironResonance::build(bytes);
    let build_us = t0.elapsed().as_micros();
    let rss1 = rss_kb();
    let windows = ar.len();
    log(&format!(
        "  corpus_bytes    {}\n  build_us        {}\n  distinct_windows {}\n  rss_before_kb   {}\n  rss_after_kb    {}\n  bytes_per_window {}", bytes.len(), build_us, windows, rss0, rss1,
        if windows > 0 { bytes.len() as f64 / windows as f64 } else { 0.0 }));
    // Query all corpus windows back into the set.
    let t1 = Instant::now();
    let mut hits = 0usize;
    let mut misses = 0usize;
    let mut q = 0usize;
    let n_corpus_windows = if bytes.len() >= 8 { bytes.len() - 7 } else { 0 };
    for i in 0..n_corpus_windows {
        let mut window: u64 = 0;
        for &b in &bytes[i..i+8] { window = (window << 8) | u64::from(b); }
        if ar.contains_window(window) { hits += 1; } else { misses += 1; }
        q += 1;
    }
    let query_us = t1.elapsed().as_micros();
    log(&format!(
        "  query_us       {}\n  corpus_window_q {}\n  hits            {}\n  misses          {}\n  hit_rate        {:.4}",
        query_us, q, hits, misses,
        if q > 0 { hits as f64 / q as f64 } else { 0.0 }));
}
