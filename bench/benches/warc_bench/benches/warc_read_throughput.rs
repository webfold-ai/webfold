//! Criterion benchmark — WARC read throughput (MB/s) per library.
//!
//! Writes a single shared WARC file once, then benches the read paths
//! against the same bytes. Same fixture across libraries so the
//! comparison is apples-to-apples.

use std::io::{Read, Write};
use std::time::Instant;

use criterion::{criterion_group, criterion_main, Criterion, Throughput};

const PAYLOAD_SIZE: usize = 16 * 1024;
const N_RECORDS: usize = 5_000;

fn synth_payload() -> Vec<u8> {
    let body = b"\
The dark-web absorption chain captures content from .onion v3 URLs \
through TorFetcher::fetch, then runs corpusforge::redact to replace \
PII with [ENTITY_TYPE] markers per domain-ontologies::darkweb, then \
sangsec::stix projects the IOCs onto STIX 2.1 bundles, then the WARC \
writer emits WARC/1.0 records with Webfold-namespaced headers \
(Webfold-Body-SHA256-B64, Webfold-Circuit-Token, Webfold-TLP, \
Webfold-Retention-Days, Webfold-Parser-Version, Webfold-Backend). \
The CDX sidecar (warc.gz.cdx) lists every record under a SURT key \
with the SHA-256 of the body.";
    let mut out = Vec::with_capacity(PAYLOAD_SIZE);
    while out.len() < PAYLOAD_SIZE {
        out.extend_from_slice(body);
    }
    out.truncate(PAYLOAD_SIZE);
    out
}

fn build_corpus() -> Vec<u8> {
    // Build a shared WARC using webfold::warc once, then read it back with
    // each library's reader.
    use webfold::fetch::FetchResponse;
    use webfold::warc::{WarcMeta, WarcRecord, WarcWriter};
    let tmp = std::env::temp_dir().join("warc_bench_read_input.warc.gz");
    let payload = synth_payload();
    let mut w = WarcWriter::new_gz(&tmp).expect("create warc");
    for i in 0..N_RECORDS {
        let meta = WarcMeta {
            fetched_at: chrono::Utc::now(),
            fetch_backend: "TorFetcher",
            circuit_token: Some(format!("ct-{i}")),
            tlp: Some("AMBER".into()),
            retention_days: Some(30),
            parser_version: env!("CARGO_PKG_VERSION"),
        };
        let url = format!("http://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.onion/post/{i}");
        let resp = FetchResponse {
            status: 200,
            headers: vec![("content-type".into(), "text/html".into())],
            body: payload.clone(),
        };
        let rec = WarcRecord { response: &resp, target_uri: &url, meta: &meta };
        w.write_response(&rec).expect("write");
    }
    w.finish_with_trailer().expect("finish");
    std::fs::read(&tmp).expect("read back")
}

fn bench_jeireader(c: &mut Criterion) {
    use rust_warc::WarcReader;
    let corpus = build_corpus();
    let total = corpus.len() as u64;
    let mut group = c.benchmark_group("warc_read/rust_warc");
    group.throughput(Throughput::Bytes(total));
    group.bench_function("read", |b| {
        b.iter(|| {
            let cursor = std::io::Cursor::new(&corpus);
            let mut r = WarcReader::new(cursor);
            let mut count = 0u64;
            while let Some(item) = r.next() {
                let _rec = item.expect("warc item");
                count += 1;
            }
            count
        });
    });
    group.finish();
}

fn bench_warc_parser(c: &mut Criterion) {
    use warc_parser::WarcReader;
    let corpus = build_corpus();
    let total = corpus.len() as u64;
    let mut group = c.benchmark_group("warc_read/warc_parser");
    group.throughput(Throughput::Bytes(total));
    group.bench_function("read", |b| {
        b.iter(|| {
            let cursor = std::io::Cursor::new(&corpus);
            let mut r = WarcReader::new(cursor);
            let mut count = 0u64;
            while let Some(item) = r.next_record() {
                let _ = item.expect("warc_parser item");
                count += 1;
            }
            count
        });
    });
    group.finish();
}

criterion_group!(benches, bench_jeireader, bench_warc_parser, bench_webfold_v2);
criterion_main!(benches);
// webfold v2 reader benchmark — same fixture as the others, parses via
// the streaming WarcReaderV2 (webfold#18). Pre-allocates the body based on
// Content-Length, single take+read_to_end per body.
fn bench_webfold_v2(c: &mut Criterion) {
    use webfold::warc::{read_all, WarcReaderV2};
    let corpus = build_corpus();
    let total = corpus.len() as u64;
    let mut group = c.benchmark_group("warc_read/webfold_v2");
    group.throughput(Throughput::Bytes(total));
    group.bench_function("read_all", |b| {
        b.iter(|| {
            let records = read_all(&corpus[..]).expect("read_all");
            records.len()
        });
    });
    group.bench_function("streaming", |b| {
        b.iter(|| {
            use std::io::Cursor;
            let cursor = Cursor::new(&corpus);
            let mut reader = WarcReaderV2::new(cursor);
            let mut count = 0u64;
            while let Some(item) = reader.next_record().expect("warc item") {
                count += 1;
                let _ = item;
            }
            count
        });
    });
    group.finish();
}
