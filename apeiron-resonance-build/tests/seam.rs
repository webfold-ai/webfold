use apeiron_resonance_seam::ApeironResonance;

#[test]
fn smoke_build_and_query() {
    let reference = b"the quick brown fox jumps over the lazy dog";
    let ar = ApeironResonance::build(reference);
    assert!(!ar.is_empty());
    // window covering first 8 bytes: "the qui" = t h e ' ' q u i c
    // 0x74 0x68 0x65 0x20 0x71 0x75 0x69 0x63
    let w: u64 = 0x7468_6520_7175_6963;
    assert!(ar.contains_window(w), "window must be present");
    // absent window
    let absent: u64 = 0x0000_0000_0000_0000;
    assert!(!ar.contains_window(absent), "absent window must be false");
}

#[test]
fn kgram_threshold_respected() {
    let short = b"abc";
    let ar = ApeironResonance::build(short);
    assert!(ar.is_empty(), "fewer than KGRAM bytes must produce empty set");
}

#[test]
fn corpus_round_trip() {
    // pii-svc corpus exists at /home/ctown/projects/pii-svc/benchmarks/corpus/corpus.jsonl
    // Skip the corpus check if it's missing — the smoke test still proves the seam works.
    let path = std::path::Path::new("/home/ctown/projects/pii-svc/benchmarks/corpus/corpus.jsonl");
    if !path.exists() {
        eprintln!("corpus missing, skipping (seam smoke test passed above)");
        return;
    }
    let text = std::fs::read_to_string(path).expect("read corpus");
    let bytes = text.as_bytes();
    let ar = ApeironResonance::build(bytes);
    let n = ar.len();
    assert!(n > 0, "corpus produced empty set");
    eprintln!("Apeiron resonance: corpus bytes={}, distinct windows={}", bytes.len(), n);
}
