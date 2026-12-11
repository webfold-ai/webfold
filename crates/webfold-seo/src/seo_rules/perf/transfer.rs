//! Transfer checks: HTTP/2 on the start origin, text compression and Brotli from the compression
//! probe, and the count of subresources the HTML references at load. Start-page facts are judged
//! on the start page only.

use super::*;

/// Text responses at or under this many identity bytes are too small to be worth compressing.
const COMPRESS_MIN_BYTES: u64 = 2 * KB as u64;

/// Static subresource references above this count are flagged.
const REQUEST_COUNT_MAX: usize = 100;

/// Start-page checks: HTTP/2 and the encoding of the start page and its subresources.
pub(super) fn start_checks(inputs: &SiteInputs, url: Option<&str>, out: &mut Vec<Finding>) {
    let net = &inputs.probes.net;
    if net.http2 == Some(false) {
        warn(
            out,
            "PERF_HTTP2_MISSING",
            url,
            false,
            "The start page's origin did not negotiate HTTP/2 in the TLS handshake (ALPN chose another protocol or none)".to_string(),
        );
    }

    let probed: Vec<&crate::seo_probe::net::CompressionFact> = net
        .compression
        .iter()
        .filter(|c| c.error.is_none())
        .filter(|c| c.identity_bytes.is_some_and(|b| b > COMPRESS_MIN_BYTES))
        .collect();

    let plain: Vec<String> = probed
        .iter()
        .filter(|c| c.content_encoding.is_none())
        .map(|c| {
            format!(
                "{} ({} KB)",
                c.url,
                c.identity_bytes.unwrap_or(0) / KB as u64
            )
        })
        .collect();
    if !plain.is_empty() {
        warn(
            out,
            "PERF_TEXT_UNCOMPRESSED",
            url,
            false,
            format!(
                "{} text response(s) over 2 KB are served without gzip or Brotli: {}",
                plain.len(),
                list(&plain, 5)
            ),
        );
    }

    let gzip_only: Vec<String> = probed
        .iter()
        .filter(|c| {
            c.content_encoding
                .as_deref()
                .is_some_and(|e| e.trim().eq_ignore_ascii_case("gzip"))
        })
        .map(|c| c.url.clone())
        .collect();
    if !gzip_only.is_empty() {
        warn(
            out,
            "PERF_BROTLI_NOT_USED",
            url,
            false,
            format!(
                "{} response(s) use gzip where Brotli is smaller: {}",
                gzip_only.len(),
                list(&gzip_only, 5)
            ),
        );
    }
}

/// Static references to subresources in the page's HTML: scripts, images, frames, media,
/// stylesheets, icons and preloads. A count of what the markup asks the browser to fetch at load,
/// not a network trace.
pub(super) fn request_count(doc: &Doc, url: Option<&str>, out: &mut Vec<Finding>) {
    let refs = doc
        .els
        .iter()
        .filter(|e| match e.name.as_str() {
            "script" | "img" | "iframe" | "video" | "audio" | "source" | "embed" => {
                src_of(e).is_some()
            }
            "link" => {
                e.attr("href").is_some()
                    && ["stylesheet", "icon", "preload", "modulepreload", "manifest"]
                        .iter()
                        .any(|t| rel_has(e, t))
            }
            _ => false,
        })
        .count();
    if refs > REQUEST_COUNT_MAX {
        warn(
            out,
            "PERF_REQUEST_COUNT_HIGH",
            url,
            false,
            format!(
                "The HTML references {refs} subresources to load (over {REQUEST_COUNT_MAX}); this counts static references, not a network trace"
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_count_counts_static_references() {
        let many: String = (0..120)
            .map(|i| format!("<img src=\"/i{i}.png\">"))
            .collect();
        let doc = Doc::parse(&format!("<body>{many}<a href=\"/x\">x</a></body>"));
        let mut out = Vec::new();
        request_count(&doc, Some("https://ex.test/"), &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].code, "PERF_REQUEST_COUNT_HIGH");

        let few = Doc::parse(
            "<body><img src=\"/a.png\"><link rel=\"stylesheet\" href=\"/a.css\"></body>",
        );
        let mut quiet = Vec::new();
        request_count(&few, Some("https://ex.test/"), &mut quiet);
        assert!(quiet.is_empty());
    }
}
