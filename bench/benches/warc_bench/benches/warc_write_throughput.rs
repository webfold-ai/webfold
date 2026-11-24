//! Criterion benchmark — WARC write throughput (MB/s) per library.
//!
//! Runs `cargo bench --bench warc_write_throughput` and reports
//! per-library throughput. Same fixtures as the binary driver
//! (`src/main.rs`); criterion handles the iteration + reporting.

use criterion::{criterion_group, criterion_main, Criterion, Throughput};

const PAYLOAD_SIZE: usize = 16 * 1024;
const N_RECORDS: &[usize] = &[100, 1_000, 5_000];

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

fn stem_of(i: usize) -> String {
    let mut s = String::new();
    for _ in 0..56 {
        s.push('a');
    }
    format!("http://{s}.onion/post/{i}")
}

fn bench_webfold(c: &mut Criterion) {
    use webfold::fetch::FetchResponse;
    use webfold::warc::{WarcMeta, WarcRecord, WarcWriter};
    let payload = synth_payload();
    let mut group = c.benchmark_group("warc_write/webfold");
    for n in N_RECORDS {
        group.throughput(Throughput::Bytes((payload.len() * n) as u64));
        group.bench_with_input(format!("n={n}"), n, |b, &n| {
            b.iter(|| {
                let tmp = std::env::temp_dir().join(format!("warc_bench_webfold_{n}.warc.gz"));
                let mut w = WarcWriter::new_gz(&tmp).unwrap();
                for i in 0..*n {
                    let meta = WarcMeta {
                        fetched_at: chrono::Utc::now(),
                        fetch_backend: "TorFetcher",
                        circuit_token: Some(format!("ct-{i}")),
                        tlp: Some("AMBER".into()),
                        retention_days: Some(30),
                        parser_version: env!("CARGO_PKG_VERSION"),
                    };
                    let resp = FetchResponse {
                        status: 200,
                        headers: vec![("content-type".into(), "text/html".into())],
                        body: payload.clone(),
                    };
                    let rec = WarcRecord { response: &resp, target_uri: &stem_of(i), meta: &meta };
                    w.write_response(&rec).unwrap();
                }
                w.finish_with_trailer().unwrap();
            });
        });
    }
    group.finish();
}

fn bench_jedireza(c: &mut Criterion) {
    use warc::{RawRecordHeader, RecordBuilder, WarcWriter};
    let payload = synth_payload();
    let mut group = c.benchmark_group("warc_write/jedireza");
    for n in N_RECORDS {
        group.throughput(Throughput::Bytes((payload.len() * n) as u64));
        group.bench_with_input(format!("n={n}"), n, |b, &n| {
            b.iter(|| {
                let tmp = std::env::temp_dir().join(format!("warc_bench_jedireza_{n}.warc.gz"));
                let f = std::fs::File::create(&tmp).unwrap();
                let mut gz = flate2::write::GzEncoder::new(f, flate2::Compression::default());
                {
                    let mut w = WarcWriter::new(&mut gz);
                    for i in 0..*n {
                        let rec = RecordBuilder::new(&stem_of(i))
                            .content_type("text/html")
                            .body(payload.as_slice())
                            .build();
                        let _ = rec;
                        w.write_raw(RawRecordHeader::default(), &payload).unwrap();
                    }
                }
                gz.finish().unwrap();
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_webfold, bench_webfold_v2, bench_jedireza);
criterion_main!(benches);
// Substrate v2 benchmark — same fixture as v1 / jedireza, but uses
// webfold::warc::WarcWriterV2 (the buffer-first writer from webfold#17).
fn bench_webfold_v2(c: &mut Criterion) {
    use webfold::fetch::FetchResponse;
    use webfold::warc::{WarcMeta, WarcRecord, WarcWriterV2};
    let payload = synth_payload();
    let mut group = c.benchmark_group("warc_write/webfold_v2");
    for n in N_RECORDS {
        group.throughput(Throughput::Bytes((payload.len() * n) as u64));
        group.bench_with_input(format!("n={n}"), n, |b, &n| {
            b.iter(|| {
                let tmp = std::env::temp_dir().join(format!("warc_bench_webfold_v2_{n}.warc.gz"));
                let mut w = WarcWriterV2::new_gz(&tmp).unwrap();
                for i in 0..*n {
                    let meta = WarcMeta {
                        fetched_at: chrono::Utc::now(),
                        fetch_backend: "TorFetcher",
                        circuit_token: Some(format!("ct-{i}")),
                        tlp: Some("AMBER".into()),
                        retention_days: Some(30),
                        parser_version: env!("CARGO_PKG_VERSION"),
                    };
                    let resp = FetchResponse {
                        status: 200,
                        headers: vec![("content-type".into(), "text/html".into())],
                        body: payload.clone(),
                    };
                    let rec = WarcRecord { response: &resp, target_uri: &stem_of(i), meta: &meta };
                    w.write_response(&rec).unwrap();
                }
                w.finish_with_trailer().unwrap();
            });
        });
    }
    group.finish();
}
