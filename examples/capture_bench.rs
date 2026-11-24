//! `capture_bench` — the capture lane: how much a captured page costs to store, write,
//! read, and get back.
//!
//! Four encodings of the SAME captures are measured against each other, so the
//! choice is a number rather than a preference:
//!
//! | lane | what it is | why it is here |
//! |---|---|---|
//! | `raw` | the response bodies, uncompressed | the floor |
//! | `gzip` | the same bytes through one gzip member | the usual alternative to storing HTML |
//! | `warc-plain` | webfold's `WarcWriter` (WARC/1.1), uncompressed | the interoperable format, uncompressed |
//! | `warc-gz` | webfold's `WarcWriter`, gzip | the interoperable format, compressed — and what Common Crawl ships |
//!
//! Plus two access patterns the product actually uses:
//!
//! * **sequential read** — `warc::read_all_path`, the whole file back;
//! * **random read** — `warc::random::read_record_at(path, offset, length)`, the seek
//!   a citation does. The sidecar index carries the offsets, so this is O(1).
//!
//! And the **roundtrip**: write a capture, read it back, and compare the body bytes.
//! The claim is byte equality, and the measurement is how long it takes.
//!
//! # What this does NOT measure
//!
//! The document-level roundtrip — capture → extracted document → re-derive a
//! different representation from it — is the roadmap's P1/P3 (the document/version
//! model and the derived-state engine). This bench measures the byte-level roundtrip,
//! which is the part that exists today.
//!
//! # Usage
//!
//! ```text
//! cargo run --release --example capture_bench -- [--pages 200] [--page-kb 40]
//! ```

use std::io::Write;
use std::time::Instant;
use webfold::fetch::FetchResponse;
use webfold::warc::{self, WarcMeta, WarcOptions, WarcRecord, WarcWriter};

/// A deterministic 64-bit splitmix64 stream, so a corpus is reproducible.
fn splitmix(mut s: u64) -> impl FnMut() -> u64 {
    move || {
        s = s.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
}

/// A synthetic but realistic HTML page: a head, a navigation, some paragraphs and a
/// table, with the text drawn from a small vocabulary so the compression ratio is
/// the ratio a real page would give rather than a toy one.
fn page(i: u64, kb: usize, rng: &mut impl FnMut() -> u64) -> String {
    let words = [
        "australian",
        "public",
        "data",
        "dataset",
        "agency",
        "department",
        "annual",
        "report",
        "statistics",
        "quarter",
        "revision",
        "download",
        "csv",
        "summary",
        "council",
        "regional",
        "policy",
        "framework",
        "consultation",
        "response",
    ];
    let mut s = String::with_capacity(kb * 1024);
    s.push_str("<!doctype html><html><head><title>");
    s.push_str(&format!("Page {i} — Australian public data listing"));
    s.push_str("</title></head><body><nav><ul>");
    for w in words.iter().take(6) {
        s.push_str(&format!("<li><a href=\"/{w}\">{w}</a></li>"));
    }
    s.push_str("</ul></nav><main>");
    while s.len() < kb * 1024 {
        let r = rng();
        s.push_str("<p>");
        for k in 0..40 {
            let w = words[((r >> (k % 30)) as usize) % words.len()];
            s.push_str(w);
            s.push(' ');
        }
        s.push_str("</p>");
    }
    s.push_str("</main></body></html>");
    s
}

#[allow(dead_code)] // a bench helper kept for the lane scripts; no caller in the example
fn dir_bytes(dir: &std::path::Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if let Ok(m) = e.metadata() {
                total += m.len();
            }
        }
    }
    total
}

fn main() {
    let mut pages: usize = 200;
    let mut page_kb: usize = 40;
    let mut iter = std::env::args().skip(1);
    while let Some(a) = iter.next() {
        match a.as_str() {
            "--pages" => pages = iter.next().unwrap().parse().unwrap(),
            "--page-kb" => page_kb = iter.next().unwrap().parse().unwrap(),
            other => panic!("unknown arg: {}", other),
        }
    }

    let out_dir = std::env::temp_dir().join(format!("capture-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out_dir);
    std::fs::create_dir_all(&out_dir).expect("create the output dir");

    // ---- the corpus -------------------------------------------------------
    let mut rng = splitmix(0xC0FFEE01);
    let bodies: Vec<Vec<u8>> = (0..pages as u64)
        .map(|i| page(i, page_kb, &mut rng).into_bytes())
        .collect();
    let payload_bytes: u64 = bodies.iter().map(|b| b.len() as u64).sum();
    let html_bytes = payload_bytes as f64;

    // ---- lane: raw --------------------------------------------------------
    let raw_path = out_dir.join("raw.bin");
    let t = Instant::now();
    {
        let mut f = std::fs::File::create(&raw_path).expect("create raw");
        for b in &bodies {
            f.write_all(b).expect("write raw");
        }
        f.flush().expect("flush raw");
    }
    let raw_write_s = t.elapsed().as_secs_f64();
    let raw_bytes = std::fs::metadata(&raw_path).expect("stat raw").len();
    let t = Instant::now();
    let raw_read = std::fs::read(&raw_path).expect("read raw");
    let raw_read_s = t.elapsed().as_secs_f64();
    assert_eq!(raw_read.len() as u64, raw_bytes);

    // ---- lane: gzip (one member over the whole corpus) --------------------
    let gzip_path = out_dir.join("corpus.gz");
    let t = Instant::now();
    {
        let file = std::fs::File::create(&gzip_path).expect("create gzip");
        let mut enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        for b in &bodies {
            enc.write_all(b).expect("gzip write");
        }
        enc.finish().expect("gzip finish");
    }
    let gzip_write_s = t.elapsed().as_secs_f64();
    let gzip_bytes = std::fs::metadata(&gzip_path).expect("stat gzip").len();
    let t = Instant::now();
    let gzipped = std::fs::File::open(&gzip_path).expect("open gzip");
    let mut dec = flate2::read::MultiGzDecoder::new(gzipped);
    let mut plain = Vec::new();
    std::io::Read::read_to_end(&mut dec, &mut plain).expect("gzip decode");
    let gzip_read_s = t.elapsed().as_secs_f64();
    assert_eq!(
        plain.len() as u64,
        payload_bytes,
        "gzip must round-trip the corpus"
    );

    // ---- lanes: WARC (plain and gzip) ------------------------------------
    let mut warc_results: Vec<(String, u64, f64, f64, f64, u64)> = Vec::new();
    for gzip in [false, true] {
        let label = if gzip { "warc-gz" } else { "warc-plain" };
        let warc_path = out_dir.join(format!("{label}.warc"));
        let t = Instant::now();
        let mut placements: Vec<(u64, u64)> = Vec::new();
        {
            let mut w = WarcWriter::with_options(&warc_path, gzip, WarcOptions::default())
                .expect("open the WARC writer");
            for (i, b) in bodies.iter().enumerate() {
                let url = format!("https://example.au/page/{i}");
                let response = FetchResponse {
                    status: 200,
                    headers: vec![
                        (
                            "Content-Type".to_string(),
                            "text/html; charset=utf-8".to_string(),
                        ),
                        ("Content-Length".to_string(), b.len().to_string()),
                    ],
                    body: b.clone(),
                };
                let meta = WarcMeta::new();
                let rec = WarcRecord {
                    response: &response,
                    target_uri: &url,
                    meta: &meta,
                };
                let p = w.write_response(&rec).expect("write the capture");
                placements.push((p.offset, p.length));
            }
            w.finish().expect("finish the WARC");
        }
        let write_s = t.elapsed().as_secs_f64();
        // The WARC file plus its two sidecars.
        let mut total_bytes = 0u64;
        for name in [
            warc_path.file_name().unwrap().to_str().unwrap().to_string(),
            format!("{}.cdx", warc_path.file_name().unwrap().to_str().unwrap()),
            format!("{}.idx", warc_path.file_name().unwrap().to_str().unwrap()),
        ] {
            if let Ok(m) = std::fs::metadata(out_dir.join(name)) {
                total_bytes += m.len();
            }
        }

        // Sequential read: the whole file back.
        let t = Instant::now();
        let records = warc::read_all_path(&warc_path).expect("read the WARC back");
        let read_s = t.elapsed().as_secs_f64();

        // The roundtrip: every response record's body must come back byte-identical.
        let mut bodies_seen = 0usize;
        for rec in records.iter().filter(|r| r.warc_type == "response") {
            assert_eq!(
                &rec.body, &bodies[bodies_seen],
                "the {label} round-trip changed a body"
            );
            bodies_seen += 1;
        }
        assert_eq!(bodies_seen, bodies.len(), "every response must come back");
        let t = Instant::now();
        let mut random_latencies: Vec<f64> = Vec::new();
        for (offset, length) in placements.iter().take(200) {
            let t = Instant::now();
            let rec =
                warc::random::read_record_at(&warc_path, *offset, *length).expect("random read");
            std::hint::black_box(rec.warc_type.len());
            random_latencies.push(t.elapsed().as_secs_f64() * 1e6);
        }
        let _ = t;
        random_latencies.sort_by(|a, b| a.total_cmp(b));

        warc_results.push((
            label.to_string(),
            total_bytes,
            write_s,
            read_s,
            random_latencies
                .get(random_latencies.len() / 2)
                .copied()
                .unwrap_or(0.0),
            bodies_seen as u64,
        ));
    }

    // ---- the report -------------------------------------------------------
    println!(
        "{{\"corpus\":\"capture_bench_v1\",\"pages\":{},\"page_kb\":{},\"html_bytes\":{},",
        pages, page_kb, payload_bytes
    );
    println!("\"lanes\":[");
    println!(
        "{{\"lane\":\"raw\",\"bytes\":{},\"ratio_vs_html\":{:.4},\"write_s\":{:.4},\"write_mb_s\":{:.2},\
         \"read_s\":{:.4},\"read_mb_s\":{:.2}}},",
        raw_bytes,
        raw_bytes as f64 / html_bytes,
        raw_write_s,
        html_bytes / raw_write_s / 1e6,
        raw_read_s,
        html_bytes / raw_read_s / 1e6,
    );
    println!(
        "{{\"lane\":\"gzip\",\"bytes\":{},\"ratio_vs_html\":{:.4},\"write_s\":{:.4},\"write_mb_s\":{:.2},\
         \"read_s\":{:.4},\"read_mb_s\":{:.2}}},",
        gzip_bytes,
        gzip_bytes as f64 / html_bytes,
        gzip_write_s,
        html_bytes / gzip_write_s / 1e6,
        gzip_read_s,
        html_bytes / gzip_read_s / 1e6,
    );
    for (label, bytes, write_s, read_s, random_us, bodies) in &warc_results {
        println!(
            "{{\"lane\":\"{}\",\"bytes\":{},\"ratio_vs_html\":{:.4},\"write_s\":{:.4},\
             \"write_mb_s\":{:.2},\"read_s\":{:.4},\"read_mb_s\":{:.2},\"random_read_p50_us\":{:.1},\
             \"response_records_read_back\":{}}},",
            label,
            bytes,
            *bytes as f64 / html_bytes,
            write_s,
            html_bytes / write_s / 1e6,
            read_s,
            html_bytes / read_s / 1e6,
            random_us,
            bodies,
        );
    }
    println!(
        "],\"roundtrip\":{{\"note\":\"the WARC write -> read -> byte-compare is the \
         byte-level roundtrip; the document-level roundtrip (capture -> extracted document -> \
         re-derive) is the roadmap's P1/P3 and does not exist yet\"}},"
    );
    println!(
        "\"corpus_note\":\"{} pages x {} KB of synthetic Australian-public-data-shaped HTML\"}}",
        pages, page_kb
    );
}
