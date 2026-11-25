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
/// Sources with a size kept (`SourceMapFact::source_sizes`).
pub(super) const MAX_SIZED_SOURCES: usize = 500;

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
        let generated = run
            .content
            .as_deref()
            .filter(|text| text.len() == run.bytes);
        out.push(fetch_map(cx, &run.url, reference, generated));
    }
    out
}

fn fetch_map(
    cx: &ProbeCx<'_>,
    script_url: &str,
    reference: &str,
    generated: Option<&str>,
) -> SourceMapFact {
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
    if fact.valid {
        if let (Some(text), Some(mappings)) = (
            generated,
            value.get("mappings").and_then(serde_json::Value::as_str),
        ) {
            fact.source_sizes = source_sizes(mappings, text, &sources);
        }
    }
    fact.sources = sources.into_iter().take(MAX_SOURCES).collect();
    fact
}

/// Bytes of generated code each source accounts for, from the map's `mappings`. A segment covers the
/// generated text from its column to the next segment's column on its line (or the line's end), and
/// the covered bytes go to the source the segment names. Largest first, at most `MAX_SIZED_SOURCES`.
pub(super) fn source_sizes(
    mappings: &str,
    generated: &str,
    sources: &[String],
) -> Vec<(String, u64)> {
    let mut bytes = vec![0u64; sources.len()];
    let lines: Vec<&str> = generated.split('\n').collect();
    let mut source_index: i64 = 0;
    for (line_no, segments) in mappings.split(';').enumerate() {
        let Some(line) = lines.get(line_no) else {
            break;
        };
        if segments.is_empty() {
            continue;
        }
        let offsets = unit_offsets(line);
        let units = offsets.len() - 1;
        let mut gen_col: i64 = 0;
        // (generated column in UTF-16 units, source index when the segment names one)
        let mut marks: Vec<(usize, Option<usize>)> = Vec::new();
        for segment in segments.split(',') {
            let Some(fields) = vlq_fields(segment) else {
                continue;
            };
            let Some(&column_delta) = fields.first() else {
                continue;
            };
            gen_col += column_delta;
            let source = if fields.len() >= 4 {
                source_index += fields[1];
                usize::try_from(source_index)
                    .ok()
                    .filter(|i| *i < sources.len())
            } else {
                None
            };
            marks.push((
                usize::try_from(gen_col.max(0))
                    .unwrap_or(usize::MAX)
                    .min(units),
                source,
            ));
        }
        for (k, &(start, source)) in marks.iter().enumerate() {
            let Some(src) = source else {
                continue;
            };
            let end = marks.get(k + 1).map_or(units, |m| m.0);
            if end > start {
                bytes[src] += (offsets[end] - offsets[start]) as u64;
            }
        }
    }
    let mut out: Vec<(String, u64)> = sources
        .iter()
        .zip(bytes)
        .filter(|(_, b)| *b > 0)
        .map(|(name, b)| (name.clone(), b))
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out.truncate(MAX_SIZED_SOURCES);
    out
}

/// Byte offset of each UTF-16 unit boundary of `line`: entry `u` is where unit `u` starts, and the
/// last entry is the line's byte length. A character outside the BMP spans two units, both starting
/// at its first byte.
fn unit_offsets(line: &str) -> Vec<usize> {
    let mut out = Vec::with_capacity(line.len() + 1);
    out.push(0);
    for (i, c) in line.char_indices() {
        for _ in 1..c.len_utf16() {
            out.push(i);
        }
        out.push(i + c.len_utf8());
    }
    out
}

/// The signed values of one base64-VLQ segment. None when a character is not base64 or the last
/// value is not terminated.
fn vlq_fields(segment: &str) -> Option<Vec<i64>> {
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut value: i64 = 0;
    let mut shift: u32 = 0;
    for byte in segment.bytes() {
        let digit = i64::try_from(B64.iter().position(|c| *c == byte)?).ok()?;
        if shift > 50 {
            return None;
        }
        value += (digit & 31) << shift;
        if digit & 32 != 0 {
            shift += 5;
        } else {
            let magnitude = value >> 1;
            out.push(if value & 1 == 1 {
                -magnitude
            } else {
                magnitude
            });
            value = 0;
            shift = 0;
        }
    }
    (shift == 0 && !out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vlq_decodes_signed_values() {
        assert_eq!(vlq_fields("AAAA"), Some(vec![0, 0, 0, 0]));
        assert_eq!(vlq_fields("AACA"), Some(vec![0, 0, 1, 0]));
        assert_eq!(vlq_fields("D"), Some(vec![-1]));
        assert_eq!(vlq_fields("g"), None, "unterminated");
        assert_eq!(vlq_fields("!"), None, "not base64");
    }

    #[test]
    fn source_sizes_split_each_line_between_its_segments() {
        // Line 1 "var a=1;" (8 bytes): source 0 covers cols 0..4, source 1 covers cols 4..8 (`IBCA`:
        // column +4, source +1: `C`). Line 2 "b();" (4 bytes) is source 1 again (running index).
        let generated = "var a=1;\nb();";
        let mappings = "AAAA,ICCA;AAAA";
        let sizes = source_sizes(
            mappings,
            generated,
            &["a.js".to_string(), "b.js".to_string()],
        );
        let map: std::collections::HashMap<String, u64> = sizes.into_iter().collect();
        assert_eq!(map.get("a.js"), Some(&4));
        assert_eq!(map.get("b.js"), Some(&8));
    }

    #[test]
    fn source_sizes_count_bytes_not_units_for_multibyte_text() {
        // "é" is two bytes and one UTF-16 unit; the first segment covers "é", the second "x": 3 bytes.
        let generated = "\u{e9}x";
        let sizes = source_sizes("AAAA,CACA", generated, &["m.js".to_string()]);
        assert_eq!(sizes, vec![("m.js".to_string(), 3)]);
    }

    #[test]
    fn source_sizes_ignore_segments_without_a_source() {
        let sizes = source_sizes("A", "abc", &["m.js".to_string()]);
        assert!(sizes.is_empty());
    }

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
