//! The `webfold warc` / `webfold dump` readers accept both WARC shapes: the HTTP-block
//! shape (default writer, Common Crawl) and the legacy body-only shape. Drives the real
//! compiled binary against WARCs written by the library writers; no network.

use std::path::{Path, PathBuf};
use std::process::Command;

use webfold::fetch::FetchResponse;
use webfold::warc::{WarcMeta, WarcOptions, WarcRecord, WarcRequest, WarcWriter};

const HTML: &[u8] = b"<html><body><article><h1>Title</h1><p>Some body text for the page.</p></article></body></html>";

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("webfold-warc-http-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(path: &Path, gz: bool, opts: WarcOptions) {
    let resp = FetchResponse {
        status: 200,
        headers: vec![("Content-Type".into(), "text/html".into())],
        body: HTML.to_vec(),
    };
    let meta = WarcMeta::new();
    let rec = WarcRecord {
        response: &resp,
        target_uri: "http://example.test/page",
        meta: &meta,
    };
    let req = WarcRequest::from_options("http://example.test/page", &Default::default());
    let mut w = WarcWriter::with_options(path, gz, opts).unwrap();
    w.write_exchange(&rec, Some(&req)).unwrap();
    w.finish_with_trailer().unwrap();
}

fn pages_reported(path: &Path) -> usize {
    let out = Command::new(env!("CARGO_BIN_EXE_webfold"))
        .args(["warc", path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    // Both report styles contain `<n> pages in <t>s` (streaming: `warc: 1 pages in 0.00s`).
    err.lines()
        .find_map(|l| {
            let words: Vec<&str> = l.split_whitespace().collect();
            words
                .windows(3)
                .find(|w| w[1] == "pages" && w[2] == "in")
                .and_then(|w| w[0].parse::<usize>().ok())
        })
        .unwrap_or_else(|| panic!("no page-count line in {err}"))
}

#[test]
fn warc_command_counts_the_response_in_both_shapes_plain_and_gz() {
    let dir = scratch("count");
    for (name, gz, opts) in [
        ("http.warc", false, WarcOptions::default()),
        ("http.warc.gz", true, WarcOptions::default()),
        ("legacy.warc", false, WarcOptions::body_only()),
        ("legacy.warc.gz", true, WarcOptions::body_only()),
    ] {
        let path = dir.join(name);
        write(&path, gz, opts);
        assert_eq!(
            pages_reported(&path),
            1,
            "{name}: one response, request not counted"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn dump_command_extracts_the_payload_from_both_shapes() {
    let dir = scratch("dump");
    for (name, opts) in [
        ("http.warc.gz", WarcOptions::default()),
        ("legacy.warc.gz", WarcOptions::body_only()),
    ] {
        let path = dir.join(name);
        write(&path, true, opts);
        let out_dir = dir.join(format!("out-{name}"));
        let out = Command::new(env!("CARGO_BIN_EXE_webfold"))
            .args(["dump", path.to_str().unwrap(), out_dir.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out);
        let dumped = std::fs::read(out_dir.join("p000000.html")).unwrap();
        assert_eq!(
            dumped, HTML,
            "{name}: dumped bytes must be the bare payload"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}
