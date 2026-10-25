//! Live-page measurement of no-JS recovery: fetch real pages for each framework through webfold's
//! own `NativeFetcher`, extract with `to_blocks`, and record whether the content was rendered in
//! the HTML, recovered from a payload, or is a shell, by framework and host.
//!
//! Ignored by default (it needs the network). Run:
//! `WF_SPA_OUT=out.jsonl cargo test --release --test spa_live_corpus -- --ignored --nocapture`
//! then `python3 tools/spa_corpus/summarize.py out.jsonl`. URLs and the keyword each page must
//! contain are in `tests/data/spa-live-urls.json`. Nothing here is asserted: the output is a measurement.
#![cfg(feature = "native")]

use serde::Deserialize;
use webfold::fetch::native::NativeFetcher;
use webfold::fetch::{FetchBackend, FetchOptions};

#[derive(Deserialize)]
struct Entry {
    framework: String,
    url: String,
    expect: String,
}

/// Framework fingerprints in the raw HTML, independent of whether extraction worked.
fn fingerprints(html: &str) -> Vec<&'static str> {
    let probes: [(&str, &str); 16] = [
        ("__NEXT_DATA__", "next-pages"),
        ("self.__next_f", "next-app"),
        ("__NUXT_DATA__", "nuxt3"),
        ("window.__NUXT__", "nuxt2"),
        ("__remixContext", "remix"),
        ("data-sveltekit", "sveltekit"),
        ("ng-version", "angular"),
        ("<astro-island", "astro-island"),
        ("qwik/json", "qwik"),
        ("_$HY", "solid"),
        ("M._.r", "marko6"),
        ("shadowroot", "declarative-shadow-dom"),
        ("___gatsby", "gatsby"),
        ("application/ld+json", "json-ld"),
        ("<noscript", "noscript"),
        ("id=\"root\"", "root-div"),
    ];
    probes
        .iter()
        .filter(|(needle, _)| html.contains(needle))
        .map(|(_, name)| *name)
        .collect()
}

/// The page reduced to what a client-rendered shell would ship: its scripts and Astro islands only,
/// no rendered body, no `<noscript>`. Extracting that measures what the payloads alone recover.
fn payload_only(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut kept = String::new();
    for (open, close) in [
        ("<script", "</script>"),
        ("<astro-island", "</astro-island>"),
    ] {
        let mut at = 0;
        while let Some(p) = lower[at..].find(open) {
            let start = at + p;
            let Some(e) = lower[start..].find(close) else {
                break;
            };
            kept.push_str(&html[start..start + e + close.len()]);
            at = start + e + close.len();
        }
    }
    format!("<!doctype html><html><head></head><body>{kept}</body></html>")
}

#[test]
#[ignore = "needs network; run with --ignored"]
fn live_corpus() {
    let list: Vec<Entry> = serde_json::from_str(include_str!("data/spa-live-urls.json")).unwrap();
    let out_path = std::env::var("WF_SPA_OUT").unwrap_or_else(|_| "spa-live.jsonl".into());
    let rt = tokio::runtime::Runtime::new().unwrap();
    let fetcher = NativeFetcher::new();
    let mut lines = Vec::new();
    for e in &list {
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 8,
            timeout_ms: 30_000,
            ..FetchOptions::default()
        };
        let t = std::time::Instant::now();
        let res = rt.block_on(fetcher.fetch(&e.url, &opts));
        let host = url::Url::parse(&e.url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default();
        let mut rec = serde_json::json!({"framework": e.framework, "url": e.url, "host": host, "expect": e.expect});
        match res {
            Err(err) => {
                rec["status"] = "fetch_error".into();
                rec["detail"] = err.into();
            }
            Ok(r) => {
                let html = String::from_utf8_lossy(&r.body).into_owned();
                rec["http"] = r.status.into();
                rec["bytes"] = r.body.len().into();
                rec["fingerprints"] = serde_json::json!(fingerprints(&html));
                if !(200..300).contains(&r.status) {
                    rec["status"] = "http_error".into();
                } else {
                    let blocks = webfold::to_blocks(&html, &e.url);
                    let recovery = webfold::html_extract::last_recovery();
                    let md = webfold::render(&blocks, None, 1).0;
                    let words = md.split_whitespace().count();
                    rec["words"] = words.into();
                    rec["recovery_sources"] = serde_json::json!(recovery.sources);
                    let has_expect = md.to_lowercase().contains(&e.expect.to_lowercase());
                    rec["has_expected_text"] = has_expect.into();
                    // what the payloads alone would recover if the rendered body were absent
                    let shell = payload_only(&html);
                    let shell_md = webfold::render(&webfold::to_blocks(&shell, &e.url), None, 1).0;
                    rec["payload_only_words"] = shell_md.split_whitespace().count().into();
                    rec["payload_only_sources"] =
                        serde_json::json!(webfold::html_extract::last_recovery().sources);
                    rec["payload_only_has_expected_text"] = shell_md
                        .to_lowercase()
                        .contains(&e.expect.to_lowercase())
                        .into();
                    rec["status"] = if words < 50 {
                        "shell"
                    } else if !has_expect {
                        "wrong_content"
                    } else if recovery.rendered {
                        "rendered"
                    } else if recovery.sources.is_empty() {
                        "rendered_sparse"
                    } else {
                        "recovered"
                    }
                    .into();
                }
            }
        }
        rec["ms"] = (t.elapsed().as_millis() as u64).into();
        eprintln!("{}", rec);
        lines.push(rec.to_string());
    }
    std::fs::write(&out_path, lines.join("\n") + "\n").unwrap();
}
