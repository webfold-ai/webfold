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
use std::time::Duration;
use webfold::search::exec::NativeExecutor;
use webfold::search::fetch_policy::{
    classify, next_route, History, HostPolicy, Next, Observation, Outcome, Route,
};
use webfold::search::route::{Executor, Raw};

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

/// Words of a text, lowercased, alphanumeric runs of three or more characters.
fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect()
}

/// The page's own `<title>` text, if any.
fn page_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let open_end = lower[start..].find('>')? + start + 1;
    let end = lower[open_end..].find("</title")? + open_end;
    Some(html[open_end..end].trim().to_string())
}

/// Share of the output's words that sit inside Markdown link labels.
fn link_share(md: &str) -> f64 {
    let (mut linked, mut total) = (0usize, 0usize);
    let mut rest = md;
    while let Some(open) = rest.find('[') {
        total += rest[..open].split_whitespace().count();
        let after = &rest[open + 1..];
        match after.find("](") {
            Some(close) if !after[..close].contains('\n') => {
                let n = after[..close].split_whitespace().count();
                linked += n;
                total += n;
                rest = &after[close + 2..];
                rest = rest.find(')').map_or("", |e| &rest[e + 1..]);
            }
            _ => rest = after,
        }
    }
    total += rest.split_whitespace().count();
    if total == 0 {
        0.0
    } else {
        linked as f64 / total as f64
    }
}

/// Distinct lines over all lines of three or more words: low means the output repeats itself.
fn distinct_line_ratio(md: &str) -> f64 {
    let lines: Vec<&str> = md
        .lines()
        .map(str::trim)
        .filter(|l| l.split_whitespace().count() >= 3)
        .collect();
    if lines.is_empty() {
        return 1.0;
    }
    let distinct: std::collections::HashSet<&str> = lines.iter().copied().collect();
    distinct.len() as f64 / lines.len() as f64
}

/// Fetch through webfold's own executor and the router's retry policy: 429 waits `Retry-After`,
/// transient errors retry, a challenge or 403 has nowhere to escalate to without a configured
/// browser/proxy and is final. Returns the last response (if any) and the trail of attempts.
fn fetch_with_policy(
    rt: &tokio::runtime::Runtime,
    exec: &NativeExecutor,
    url: &str,
) -> (Option<Raw>, Vec<String>) {
    let policy = HostPolicy::default();
    let mut history = History::default();
    let mut trail = Vec::new();
    let mut route = Route::DIRECT;
    loop {
        let res = rt.block_on(exec.run(url, route));
        let mut obs = Observation::default();
        let raw = match res {
            Ok(r) => {
                obs.status = Some(r.status);
                obs.content_type = r.content_type.clone();
                obs.retry_after = r.retry_after;
                obs.body_len = r.body.len();
                obs.body_head =
                    String::from_utf8_lossy(&r.body[..r.body.len().min(4096)]).into_owned();
                // a 2xx is only judged for challenge here; extraction is judged by the caller
                obs.extraction_valid = Some(true);
                Some(r)
            }
            Err(e) => {
                obs.error = Some(e);
                None
            }
        };
        let outcome = classify(&obs);
        trail.push(format!(
            "{}:{}",
            route.label(),
            serde_json::to_value(outcome)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default()
        ));
        history.tried.push((route, outcome));
        match next_route(&policy, route, outcome, obs.retry_after, &history) {
            Next::Done => return (raw, trail),
            Next::Retry { route: r, pause } => {
                std::thread::sleep(pause.min(Duration::from_secs(15)));
                route = r;
            }
        }
        let _ = Outcome::ResolvedFulltext;
    }
}

#[test]
#[ignore = "needs network; run with --ignored"]
fn live_corpus() {
    let list: Vec<Entry> = serde_json::from_str(include_str!("data/spa-live-urls.json")).unwrap();
    let out_path = std::env::var("WF_SPA_OUT").unwrap_or_else(|_| "spa-live.jsonl".into());
    let rt = tokio::runtime::Runtime::new().unwrap();
    let exec = NativeExecutor::new(std::collections::HashMap::new(), 30_000);
    let mut lines = Vec::new();
    for e in &list {
        let t = std::time::Instant::now();
        let (raw, trail) = fetch_with_policy(&rt, &exec, &e.url);
        let host = url::Url::parse(&e.url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default();
        let mut rec = serde_json::json!({"framework": e.framework, "url": e.url, "host": host, "expect": e.expect, "attempts": trail});
        match raw {
            None => rec["status"] = "fetch_error".into(),
            Some(r) => {
                let html = String::from_utf8_lossy(&r.body).into_owned();
                rec["http"] = r.status.into();
                rec["bytes"] = r.body.len().into();
                rec["fingerprints"] = serde_json::json!(fingerprints(&html));
                if !(200..300).contains(&r.status) {
                    rec["status"] = if matches!(r.status, 403 | 429 | 503) {
                        "blocked"
                    } else {
                        "http_error"
                    }
                    .into();
                } else {
                    let blocks = webfold::to_blocks(&html, &e.url);
                    let recovery = webfold::html_extract::last_recovery();
                    let md = webfold::render(&blocks, None, 1).0;
                    let words = md.split_whitespace().count();
                    rec["words"] = words.into();
                    rec["head"] = md.chars().take(240).collect::<String>().into();
                    rec["recovery_sources"] = serde_json::json!(recovery.sources);
                    let has_expect = md.to_lowercase().contains(&e.expect.to_lowercase());
                    rec["has_expected_text"] = has_expect.into();
                    // stronger checks than the keyword
                    let title = page_title(&html).unwrap_or_default();
                    let title_tokens: std::collections::HashSet<String> =
                        tokens(&title).into_iter().collect();
                    let head_tokens: std::collections::HashSet<String> = tokens(
                        &md.split_whitespace()
                            .take(400)
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                    .into_iter()
                    .collect();
                    let overlap = if title_tokens.len() < 2 {
                        None
                    } else {
                        Some(
                            title_tokens
                                .iter()
                                .filter(|t| head_tokens.contains(*t))
                                .count() as f64
                                / title_tokens.len() as f64,
                        )
                    };
                    let links = link_share(&md);
                    let distinct = distinct_line_ratio(&md);
                    rec["title"] = title.into();
                    rec["title_overlap"] = serde_json::json!(overlap);
                    rec["link_share"] = serde_json::json!(links);
                    rec["distinct_line_ratio"] = serde_json::json!(distinct);
                    let mut flags = Vec::new();
                    if !has_expect {
                        flags.push("keyword_missing");
                    }
                    if overlap.is_some_and(|o| o < 0.34) {
                        flags.push("title_mismatch");
                    }
                    if words >= 50 && links > 0.7 {
                        flags.push("link_dominated");
                    }
                    if distinct < 0.5 {
                        flags.push("repetitive");
                    }
                    rec["flags"] = serde_json::json!(flags);
                    // what the payloads alone would recover if the rendered body were absent
                    let shell = payload_only(&html);
                    let shell_md = webfold::render(&webfold::to_blocks(&shell, &e.url), None, 1).0;
                    rec["payload_only_words"] = shell_md.split_whitespace().count().into();
                    rec["payload_only_sources"] =
                        serde_json::json!(webfold::html_extract::last_recovery().sources);
                    rec["status"] = if words < 50 {
                        "shell"
                    } else if !flags.is_empty() {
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
