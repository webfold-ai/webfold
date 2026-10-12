// Baseline: pii-svc-style flat hashed bit-array resonance (2^28 bits, FibHash).
// Implementation copied verbatim from /home/ctown/projects/pii-svc/crates/pii-core/src/resonance.rs
// so the only thing that differs from the apeiron test is the carrier.
use std::io::Write;
use std::time::Instant;

const KGRAM: usize = 8;
const SEEN_BITS: u32 = 28;

#[inline]
fn slot(window: u64) -> usize {
    (window.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - SEEN_BITS)) as usize
}

pub struct BitArrayModel {
    seen: Box<[u64]>,
}

impl BitArrayModel {
    pub fn build(bytes: &[u8]) -> Self {
        let mut seen = vec![0u64; (1usize << SEEN_BITS) / 64].into_boxed_slice();
        let mut window: u64 = 0;
        for (i, &byte) in bytes.iter().enumerate() {
            window = (window << 8) | u64::from(byte);
            if i + 1 >= KGRAM {
                let s = slot(window);
                seen[s >> 6] |= 1u64 << (s & 63);
            }
        }
        Self { seen }
    }
    #[inline]
    pub fn is_unseen(&self, window: u64) -> bool {
        let s = slot(window);
        (self.seen[s >> 6] >> (s & 63)) & 1 == 0
    }
}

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
fn measure_baseline_bitarray() {
    log("");
    log("=== Baseline: pii-svc-style flat hashed bit-array (KGRAM=8, 2^28 bits = 32 MB) ===");
    let path = std::path::Path::new("/home/ctown/projects/pii-svc/benchmarks/corpus/corpus.jsonl");
    let text = std::fs::read_to_string(path).expect("read corpus");
    let bytes = text.as_bytes();
    let rss0 = rss_kb();
    let t0 = Instant::now();
    let m = BitArrayModel::build(bytes);
    let build_us = t0.elapsed().as_micros();
    let rss1 = rss_kb();
    log(&format!(
        "  corpus_bytes    {}\n  build_us        {}\n  rss_before_kb   {}\n  rss_after_kb    {}\n  rss_delta_kb    {} (carrier constant 32 MB)",
        bytes.len(), build_us, rss0, rss1, rss1.saturating_sub(rss0)
    ));
    let n_corpus_windows = if bytes.len() >= 8 { bytes.len() - 7 } else { 0 };
    let t1 = Instant::now();
    let mut unseen = 0usize;
    let mut seen = 0usize;
    let mut false_negatives = 0usize; // corpus window that is_unseen says it's unseen (unexpected: prose is corpus)
    for i in 0..n_corpus_windows {
        let mut window: u64 = 0;
        for &b in &bytes[i..i+8] { window = (window << 8) | u64::from(b); }
        if m.is_unseen(window) { unseen += 1; false_negatives += 1; } else { seen += 1; }
    }
    let query_us = t1.elapsed().as_micros();
    log(&format!(
        "  query_us       {} ({} ns/query avg)\n  queries        {}\n  seen           {} (prose windows found in set)\n  unseen         {} (Bloom false negatives at this corpus)",
        query_us, if n_corpus_windows>0 { query_us * 1000 / n_corpus_windows as u128 } else { 0 },
        n_corpus_windows, seen, unseen
    ));
}
