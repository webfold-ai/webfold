//! Source maps of first-party scripts, fetched through the audit's fetch backend.

use super::facts::{ScriptRun, SourceMapFact};
use crate::fetch::FetchOptions;
use crate::seo_probe::ProbeCx;

/// Maps fetched per page.
const MAX_MAPS: usize = 10;
/// Largest map body read, in bytes.
const MAX_MAP_BYTES: usize = 5 * 1024 * 1024;
/// `sources` entries kept.
const MAX_SOURCES: usize = 200;

/// The `sourceMappingURL` a script names in its trailing comment, if any.
pub(super) fn map_from_comment(text: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        let line = line.trim();
        let rest = line
            .strip_prefix("//# sourceMappingURL=")
            .or_else(|| line.strip_prefix("//@ sourceMappingURL="))
            .or_else(|| line.strip_prefix("/*# sourceMappingURL="))?;
        let value = rest.trim_end_matches("*/").trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// The map a `SourceMap` or `X-SourceMap` response header names, if any.
pub(super) fn map_from_headers(headers: &[(String, String)]) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("sourcemap") || k.eq_ignore_ascii_case("x-sourcemap"))
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// True when `script_url` is on the same host as the audit's origin.
fn first_party(origin: &str, script_url: &str) -> bool {
    let host = |u: &str| {
        url::Url::parse(u)
            .ok()
            .and_then(|p| p.host_str().map(str::to_string))
    };
    match (host(origin), host(script_url)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Fetch and check the maps of the first-party scripts that name one, at most `MAX_MAPS`.
pub(super) fn collect(cx: &ProbeCx<'_>, runs: &[ScriptRun]) -> Vec<SourceMapFact> {
    let mut out = Vec::new();
    for run in runs {
        if out.len() >= MAX_MAPS {
            break;
        }
        let Some(reference) = run.source_map_url.as_deref() else {
            continue;
        };
        if run.url.is_empty() || !first_party(cx.origin, &run.url) {
            continue;
        }
        out.push(fetch_map(cx, &run.url, reference));
    }
    out
}

fn fetch_map(cx: &ProbeCx<'_>, script_url: &str, reference: &str) -> SourceMapFact {
    let mut fact = SourceMapFact {
        script_url: script_url.to_string(),
        ..SourceMapFact::default()
    };
    if reference.starts_with("data:") {
        fact.map_url = Some(reference.chars().take(120).collect());
        fact.error = Some("inline data: source maps are not fetched".to_string());
        return fact;
    }
    let Some(abs) = crate::crawl_plan::resolve(script_url, reference) else {
        fact.error = Some(format!("cannot resolve source map reference {reference}"));
        return fact;
    };
    fact.map_url = Some(abs.clone());
    let resp = match cx
        .rt
        .block_on(cx.backend.fetch(&abs, &FetchOptions::default()))
    {
        Ok(resp) => resp,
        Err(e) => {
            fact.error = Some(e);
            return fact;
        }
    };
    fact.status = resp.status;
    if !(200..300).contains(&resp.status) {
        fact.error = Some(format!("HTTP status {}", resp.status));
        return fact;
    }
    if resp.body.len() > MAX_MAP_BYTES {
        fact.error = Some("source map is larger than 5 MB".to_string());
        return fact;
    }
    let value: serde_json::Value = match serde_json::from_slice(&resp.body) {
        Ok(v) => v,
        Err(e) => {
            fact.error = Some(format!("not JSON: {e}"));
            return fact;
        }
    };
    let sources: Vec<String> = value
        .get("sources")
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|s| s.as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default();
    let has_mappings = value
        .get("mappings")
        .is_some_and(serde_json::Value::is_string);
    let contents = value
        .get("sourcesContent")
        .and_then(serde_json::Value::as_array);
    fact.missing_sources_content = (0..sources.len())
        .filter(|i| {
            contents
                .and_then(|c| c.get(*i))
                .is_none_or(|v| !v.is_string())
        })
        .count();
    fact.valid = value
        .get("sources")
        .is_some_and(serde_json::Value::is_array)
        && has_mappings;
    if !fact.valid {
        fact.error = Some("map has no sources array or no mappings string".to_string());
    }
    fact.sources = sources.into_iter().take(MAX_SOURCES).collect();
    fact
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_reference_comes_from_the_last_comment_line() {
        let text = "var a = 1;\n//# sourceMappingURL=app.js.map\n";
        assert_eq!(map_from_comment(text).as_deref(), Some("app.js.map"));
        assert_eq!(map_from_comment("var a = 1;"), None);
    }

    #[test]
    fn map_reference_comes_from_the_header() {
        let headers = vec![("SourceMap".to_string(), "/m.map".to_string())];
        assert_eq!(map_from_headers(&headers).as_deref(), Some("/m.map"));
    }

    #[test]
    fn first_party_compares_hosts() {
        assert!(first_party("https://site.test", "https://site.test/a.js"));
        assert!(!first_party(
            "https://site.test",
            "https://cdn.other.test/a.js"
        ));
    }
}
