//! `webfold replay` — WARC + DOM snapshot join.
//!
//! Per the W-1 white-space move in
//! `web-agents-marketing/docs/PLATFORM-SURFACE-BROWSER-AGENT.md`:
//! a single-file audit artefact that joins the WARC exchange
//! (the bytes on the wire) with the canonical webfold extraction
//! (the canonical DOM). Together they answer the audit question
//! "what did the agent actually see, and what did it produce?"
//! in a single HTML file, without rrweb or MP4.
//!
//! Read a WARC/1.0 file (raw or gzipped) and produce a single HTML
//! replay: navigation index at the top, one section per record
//! with the WARC metadata, the canonical extraction (markdown +
//! block counts), and the raw HTML in a collapsible details block.

use std::fs;
use std::io::{Read, Write};
use std::process::Stdio;
use webfold::{render, to_blocks};

/// Maximum number of bytes of the raw HTML body to include per record.
/// The full body is captured in the WARC; the replay HTML only embeds
/// the first 50 KiB so a 200-record audit is ~10 MB instead of
/// unbounded. Override with `--full-html` to embed the full body.
const RAW_HTML_LIMIT: usize = 50 * 1024;

/// `webfold replay <file.warc|file.warc.gz> [--out replay.html] [--max n] [--full-html]`
///
/// Joins the WARC exchange with the canonical webfold extraction
/// into a single HTML audit artefact.
pub(super) fn run_replay(args: &[String]) {
    let warc_path = args.get(2).unwrap_or_else(|| {
        eprintln!(
            "usage: webfold replay <file.warc|file.warc.gz> [--out replay.html] [--max n] [--full-html]"
        );
        std::process::exit(2);
    });
    let out_path = super::arg_val(args, "--out").unwrap_or_else(|| "replay.html".to_string());
    let max = super::arg_usize(args, "--max").unwrap_or(usize::MAX);
    let full_html = super::arg_present(args, "--full-html");

    let raw = read_warc_bytes(warc_path);
    let records = webfold::warc::read_all(raw.as_slice()).unwrap_or_else(|e| {
        eprintln!("replay: parse WARC {warc_path:?}: {e}");
        std::process::exit(1);
    });
    // The audit view is what the agent saw: response (and resource) records. Request,
    // warcinfo and metadata records carry no page to extract.
    let records: Vec<webfold::warc::ReadRecord> =
        records.into_iter().filter(is_page_record).collect();
    let total = records.len().min(max);

    let mut html = String::with_capacity(64 * 1024 + total * 8 * 1024);
    html.push_str(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>webfold replay</title>
<style>
  body { font-family: ui-monospace, "SF Mono", Menlo, monospace; max-width: 1280px; margin: 2em auto; padding: 0 1em; color: #1a1a1a; }
  h1 { font-size: 1.4em; border-bottom: 1px solid #ccc; padding-bottom: 0.3em; }
  h2 { font-size: 1.1em; margin-top: 1.6em; word-break: break-all; }
  h3 { font-size: 0.95em; color: #444; margin-top: 1.2em; }
  .meta { color: #555; font-size: 0.85em; margin: 0.2em 0 0.6em 0; }
  .meta span { margin-right: 1em; }
  .toc { background: #f7f7f7; padding: 1em 1.4em; border-left: 3px solid #888; margin: 1.5em 0; }
  .toc ol { margin: 0.4em 0 0 1em; padding: 0; }
  .toc li { margin: 0.15em 0; }
  .record { border: 1px solid #ddd; padding: 1em 1.4em; margin: 2em 0; background: #fafafa; }
  .md { background: #fff; padding: 1em; border-left: 3px solid #5a5; max-height: 32em; overflow: auto; white-space: pre-wrap; word-wrap: break-word; }
  details { margin-top: 1em; }
  details pre { background: #fff; padding: 1em; border-left: 3px solid #a85; max-height: 24em; overflow: auto; font-size: 0.8em; white-space: pre-wrap; word-wrap: break-word; }
  summary { cursor: pointer; font-weight: 600; }
  .empty { color: #888; font-style: italic; }
  .nav { font-size: 0.85em; margin-top: 0.3em; }
  .nav a { margin-right: 0.8em; }
</style>
</head>
<body>
"#,
    );
    html.push_str("<h1>webfold replay</h1>\n");
    html.push_str(&format!(
        "<p class=\"meta\"><span>Source: <code>{}</code></span><span>Records: <strong>{total}</strong></span></p>\n",
        html_escape(warc_path)
    ));

    // Table of contents
    html.push_str("<div class=\"toc\"><strong>Index</strong><ol>\n");
    for (i, rec) in records.iter().take(max).enumerate() {
        let url = rec.target_uri.clone();
        let status = record_status(rec);
        let body_len = rec.body.len();
        html.push_str(&format!(
            "<li><a href=\"#rec-{i}\">{url}</a> <span class=\"meta\">(HTTP {status}, {body_len} bytes body)</span></li>\n",
            i = i, url = html_escape(&url), status = status, body_len = body_len
        ));
    }
    html.push_str("</ol></div>\n");

    // Per-record sections
    for (i, rec) in records.iter().take(max).enumerate() {
        html.push_str(&format_record(i, rec, full_html));
    }
    html.push_str("</body></html>\n");

    let mut f = fs::File::create(&out_path).unwrap_or_else(|e| {
        eprintln!("replay: create {out_path}: {e}");
        std::process::exit(1);
    });
    f.write_all(html.as_bytes()).unwrap_or_else(|e| {
        eprintln!("replay: write {out_path}: {e}");
        std::process::exit(1);
    });
    eprintln!(
        "replay: wrote {out_path} ({total} records, {} bytes HTML)",
        html.len()
    );
}

fn read_warc_bytes(path: &str) -> Vec<u8> {
    if path == "-" {
        let mut b = Vec::new();
        std::io::stdin()
            .read_to_end(&mut b)
            .expect("replay: read stdin");
        return decompress_if_gzipped(b, path);
    }
    if path.ends_with(".gz") {
        let mut child = std::process::Command::new("gunzip")
            .args(["-c", path])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| {
                eprintln!("replay: gunzip {path}: {e}");
                std::process::exit(1);
            });
        let mut out = Vec::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_end(&mut out)
            .unwrap_or_else(|e| {
                eprintln!("replay: read gunzip stdout: {e}");
                std::process::exit(1);
            });
        let _ = child.wait();
        return out;
    }
    let raw = fs::read(path).unwrap_or_else(|e| {
        eprintln!("replay: read {path}: {e}");
        std::process::exit(1);
    });
    decompress_if_gzipped(raw, path)
}

/// webfold's `warc::WarcWriter::new_gz` writes a gzipped stream by default
/// (the file is named `.warc` and not `.warc.gz` historically). Detect the
/// gzip magic bytes (`1f 8b`) so the replay reader handles both shapes
/// transparently.
fn decompress_if_gzipped(raw: Vec<u8>, path: &str) -> Vec<u8> {
    if raw.len() >= 2 && raw[0] == 0x1f && raw[1] == 0x8b {
        let mut child = std::process::Command::new("gunzip")
            .arg("-c")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| {
                eprintln!("replay: gunzip {path}: {e}");
                std::process::exit(1);
            });
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&raw)
            .unwrap_or_else(|e| {
                eprintln!("replay: gunzip stdin: {e}");
                std::process::exit(1);
            });
        let mut out = Vec::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_end(&mut out)
            .unwrap_or_else(|e| {
                eprintln!("replay: gunzip stdout: {e}");
                std::process::exit(1);
            });
        let _ = child.wait();
        return out;
    }
    raw
}

/// True for the records replay renders: `response` and `resource`, and legacy records
/// with no `WARC-Type`.
fn is_page_record(rec: &webfold::warc::ReadRecord) -> bool {
    let kind = rec.warc_type.trim();
    kind.is_empty()
        || kind.eq_ignore_ascii_case("response")
        || kind.eq_ignore_ascii_case("resource")
}

/// The record's HTTP status: the status line of an `application/http` block (the shape
/// `warc::WarcWriter` writes), else the status header of an older body-only capture.
/// 0 when neither is present.
fn record_status(rec: &webfold::warc::ReadRecord) -> u16 {
    rec.http
        .as_ref()
        .and_then(webfold::warc::HttpHead::status)
        .unwrap_or_else(|| parse_status(&rec.headers))
}

/// The status a body-only capture recorded in `Webfold-Http-Status` (or the older
/// `X-Webfold-Http-Status`); 0 when absent or unparsable.
fn parse_status(headers: &[(String, String)]) -> u16 {
    webfold_header(headers, "Http-Status")
        .trim()
        .parse()
        .unwrap_or(0)
}

/// The response's own `Content-Type`: from the HTTP head when the record is an HTTP block
/// (the WARC header there says `application/http`), else the WARC `Content-Type`.
fn record_content_type(rec: &webfold::warc::ReadRecord) -> String {
    match &rec.http {
        Some(head) => head.header("Content-Type").unwrap_or_default().to_string(),
        None => header_value(&rec.headers, "Content-Type").unwrap_or_default(),
    }
}

/// Decompressed payloads are capped so a hostile record cannot exhaust memory.
const DECODED_LIMIT: u64 = 64 * 1024 * 1024;

/// The payload as the page's bytes. The writer stores a `Content-Encoding` body exactly as
/// received, so gzip and deflate are undone here before extraction; another coding (br,
/// zstd) or a body that fails to decode is returned as stored, with a note saying so.
fn decoded_payload(
    rec: &webfold::warc::ReadRecord,
) -> (std::borrow::Cow<'_, [u8]>, Option<String>) {
    let coding = rec
        .http
        .as_ref()
        .and_then(|head| head.header("Content-Encoding"))
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty() && value != "identity");
    let Some(coding) = coding else {
        return (std::borrow::Cow::Borrowed(&rec.body), None);
    };
    let mut out = Vec::new();
    let decoded = match coding.as_str() {
        "gzip" | "x-gzip" => flate2::read::MultiGzDecoder::new(&rec.body[..])
            .take(DECODED_LIMIT)
            .read_to_end(&mut out),
        // `deflate` is zlib-wrapped by the spec; some servers send raw deflate.
        "deflate" => flate2::read::ZlibDecoder::new(&rec.body[..])
            .take(DECODED_LIMIT)
            .read_to_end(&mut out)
            .or_else(|_| {
                out.clear();
                flate2::read::DeflateDecoder::new(&rec.body[..])
                    .take(DECODED_LIMIT)
                    .read_to_end(&mut out)
            }),
        _ => {
            return (
                std::borrow::Cow::Borrowed(&rec.body),
                Some(format!("body is {coding}-encoded; shown as stored")),
            )
        }
    };
    match decoded {
        Ok(_) => (
            std::borrow::Cow::Owned(out),
            Some(format!("decoded from {coding}")),
        ),
        Err(e) => (
            std::borrow::Cow::Borrowed(&rec.body),
            Some(format!(
                "{coding} body did not decode ({e}); shown as stored"
            )),
        ),
    }
}

/// The longest prefix of `text` of at most `limit` bytes that ends on a char boundary.
fn char_prefix(text: &str, limit: usize) -> &str {
    let mut end = limit.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn format_record(i: usize, rec: &webfold::warc::ReadRecord, full_html: bool) -> String {
    let url = rec.target_uri.clone();
    let status = record_status(rec);
    let (body, coding_note) = decoded_payload(rec);
    let body_len = body.len();

    // Canonical extraction through webfold's own pipeline — the same
    // to_blocks/render pair the WARC was written with. This is the
    // "DOM snapshot" half of the join.
    let body_str = String::from_utf8_lossy(&body);
    let blocks = to_blocks(&body_str, &url);
    let (md, kept, dropped) = render(&blocks, None, 1);

    // WARC metadata: collect a few select headers we know about
    let warc_type = header_value(&rec.headers, "WARC-Type").unwrap_or_default();
    let warc_date = header_value(&rec.headers, "WARC-Date").unwrap_or_default();
    let content_type = record_content_type(rec);
    let backend = webfold_header(&rec.headers, "Backend");
    let tlp = webfold_header(&rec.headers, "TLP");
    let body_sha = webfold_header(&rec.headers, "Body-SHA256-B64");

    let mut s = String::with_capacity(8 * 1024 + body_len.min(RAW_HTML_LIMIT));
    s.push_str(&format!(
        "<div class=\"record\" id=\"rec-{i}\">\n<h2>{url}</h2>\n",
        i = i,
        url = html_escape(&url)
    ));
    s.push_str("<div class=\"meta\">");
    if status > 0 {
        s.push_str(&format!("<span>HTTP {status}</span>"));
    }
    s.push_str(&format!("<span>{body_len} bytes body</span>"));
    if !content_type.is_empty() {
        s.push_str(&format!(
            "<span>{ct}</span>",
            ct = html_escape(&content_type)
        ));
    }
    if !warc_type.is_empty() {
        s.push_str(&format!(
            "<span>WARC-Type: {wt}</span>",
            wt = html_escape(&warc_type)
        ));
    }
    if !warc_date.is_empty() {
        s.push_str(&format!(
            "<span>WARC-Date: {wd}</span>",
            wd = html_escape(&warc_date)
        ));
    }
    if !backend.is_empty() {
        s.push_str(&format!(
            "<span>backend: {b}</span>",
            b = html_escape(&backend)
        ));
    }
    if !tlp.is_empty() {
        s.push_str(&format!("<span>TLP: {t}</span>", t = html_escape(&tlp)));
    }
    if let Some(note) = &coding_note {
        s.push_str(&format!("<span>{n}</span>", n = html_escape(note)));
    }
    if !body_sha.is_empty() {
        s.push_str(&format!(
            "<span>body-sha256: {h}</span>",
            h = html_escape(&body_sha)
        ));
    }
    s.push_str("</div>\n");

    s.push_str(&format!(
        "<h3>Canonical extraction <span class=\"meta\">({kept} content blocks, {dropped} chrome dropped)</span></h3>\n"
    ));
    if md.trim().is_empty() {
        s.push_str("<p class=\"empty\">(canonical extraction produced no content)</p>\n");
    } else {
        s.push_str(&format!(
            "<div class=\"md\">{md}</div>\n",
            md = html_escape(&md)
        ));
    }

    // Raw HTML (collapsible; truncated to 50 KiB unless --full-html).
    let raw_html_limit = if full_html {
        body_len
    } else {
        body_len.min(RAW_HTML_LIMIT)
    };
    let raw_html = char_prefix(&body_str, raw_html_limit);
    let truncated = raw_html_limit < body_len;
    s.push_str("<details>\n");
    s.push_str(&format!(
        "<summary>Raw HTML ({raw_html_limit} bytes{trunc})</summary>\n",
        raw_html_limit = raw_html_limit,
        trunc = if truncated {
            format!(", truncated from {body_len}")
        } else {
            String::new()
        }
    ));
    s.push_str(&format!("<pre>{raw}</pre>\n", raw = html_escape(raw_html)));
    s.push_str("</details>\n");

    s.push_str("<div class=\"nav\">");
    s.push_str("<a href=\"#top\">↑ top</a>");
    s.push_str(&format!(
        " <a href=\"#rec-{prev}\">← prev</a>",
        prev = i.saturating_sub(1)
    ));
    s.push_str(&format!(
        " <a href=\"#rec-{next}\">next →</a>",
        next = i + 1
    ));
    s.push_str("</div>\n");

    s.push_str("</div>\n");
    s
}

/// A webfold WARC record field: `Webfold-<name>` as `warc::WarcWriter` writes it, else the
/// `X-Webfold-<name>` spelling of older captures. Empty when neither is present.
fn webfold_header(headers: &[(String, String)], name: &str) -> String {
    header_value(headers, &format!("Webfold-{name}"))
        .or_else(|| header_value(headers, &format!("X-Webfold-{name}")))
        .unwrap_or_default()
}

fn header_value(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_escape_specials() {
        assert_eq!(
            html_escape("<b>&\"'</b>"),
            "&lt;b&gt;&amp;&quot;&#39;&lt;/b&gt;"
        );
    }

    #[test]
    fn webfold_fields_read_the_writer_spelling_and_older_captures() {
        let current: Vec<(String, String)> = vec![
            ("Webfold-TLP".into(), "AMBER".into()),
            ("Webfold-Backend".into(), "NativeFetcher".into()),
        ];
        assert_eq!(webfold_header(&current, "TLP"), "AMBER");
        assert_eq!(webfold_header(&current, "Backend"), "NativeFetcher");
        let older: Vec<(String, String)> = vec![("X-Webfold-TLP".into(), "RED".into())];
        assert_eq!(webfold_header(&older, "TLP"), "RED");
        assert_eq!(webfold_header(&older, "Backend"), "");
    }

    #[test]
    fn parse_status_zero_when_missing() {
        let h: Vec<(String, String)> = vec![("Content-Type".into(), "text/html".into())];
        assert_eq!(parse_status(&h), 0);
    }

    #[test]
    fn writer_output_replays_its_status_and_content_type() {
        // `exchange.golden.warc` is `WarcWriter` output: a request record, then a 200
        // `application/http` response whose status lives in the HTTP status line.
        let records = webfold::warc::read_all(
            &include_bytes!("../../examples/fixtures/warc/exchange.golden.warc")[..],
        )
        .unwrap();
        assert_eq!(records.len(), 2);
        let pages: Vec<_> = records.into_iter().filter(is_page_record).collect();
        assert_eq!(pages.len(), 1, "the request record is not a page");
        let rec = &pages[0];
        assert_eq!(record_status(rec), 200);
        assert_eq!(record_content_type(rec), "text/html; charset=utf-8");
        let html = format_record(0, rec, false);
        assert!(html.contains("HTTP 200"), "status missing");
        assert!(html.contains("text/html; charset=utf-8"));
        assert!(!html.contains("application/http"));
    }

    fn http_record(headers: &[(&str, &str)], body: Vec<u8>) -> webfold::warc::ReadRecord {
        webfold::warc::ReadRecord {
            warc_type: "response".into(),
            target_uri: "https://example.com/".into(),
            headers: vec![(
                "Content-Type".into(),
                "application/http; msgtype=response".into(),
            )],
            body,
            version: "1.1".into(),
            http: Some(webfold::warc::HttpHead {
                start: webfold::warc::HttpStart::Response {
                    version: "HTTP/1.1".into(),
                    status: 404,
                    reason: "Not Found".into(),
                },
                headers: headers
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            }),
            head: Vec::new(),
        }
    }

    #[test]
    fn gzip_encoded_payloads_are_decoded_before_extraction() {
        let page = b"<html><body><main><h1>Compressed heading</h1><p>Body text that is long enough to keep.</p></main></body></html>";
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(page).unwrap();
        let rec = http_record(
            &[("Content-Type", "text/html"), ("Content-Encoding", "gzip")],
            enc.finish().unwrap(),
        );
        let html = format_record(0, &rec, false);
        assert!(html.contains("HTTP 404"));
        assert!(html.contains("decoded from gzip"));
        assert!(html.contains("Compressed heading"), "{html}");

        let rec = http_record(&[("Content-Encoding", "br")], b"\x1b\x00".to_vec());
        assert!(format_record(0, &rec, false).contains("br-encoded; shown as stored"));
    }

    #[test]
    fn raw_html_preview_cuts_on_a_char_boundary() {
        // 51200 is not a multiple of 3, so a byte cut there would split a euro sign.
        let body = "\u{20AC}".repeat(20_000).into_bytes();
        let rec = http_record(&[("Content-Type", "text/html")], body);
        let html = format_record(0, &rec, false);
        assert!(html.contains("truncated from 60000"));
    }

    #[test]
    fn parse_status_from_webfold_http_status() {
        let h: Vec<(String, String)> = vec![("Webfold-Http-Status".into(), "301".into())];
        assert_eq!(parse_status(&h), 301);
    }

    #[test]
    fn parse_status_from_x_webfold_http_status() {
        let h: Vec<(String, String)> = vec![
            ("Content-Type".into(), "text/html".into()),
            ("X-Webfold-Http-Status".into(), "200".into()),
        ];
        assert_eq!(parse_status(&h), 200);
    }

    #[test]
    fn format_record_includes_canonical_extraction_and_raw_html() {
        // A minimal WARC record + URL produces a non-empty replay section
        // containing both the canonical extraction and a collapsible raw
        // HTML block. The exact block count is fixture-dependent; assert
        // on shape, not the markdown body.
        let rec = webfold::warc::ReadRecord {
            warc_type: "response".into(),
            target_uri: "https://example.com".into(),
            headers: vec![
                ("Content-Type".into(), "text/html".into()),
                ("X-Webfold-Http-Status".into(), "200".into()),
            ],
            body: b"<html><head><title>Example</title></head><body><h1>Hi</h1><p>hello</p></body></html>".to_vec(),
            version: "1.0".into(),
            http: None,
            head: Vec::new(),
        };
        let html = format_record(0, &rec, false);
        assert!(html.contains("id=\"rec-0\""), "section id missing");
        assert!(html.contains("https://example.com"), "URL missing");
        assert!(html.contains("HTTP 200"), "status missing");
        assert!(
            html.contains("Canonical extraction"),
            "section heading missing"
        );
        assert!(html.contains("Raw HTML"), "raw-html details missing");
        assert!(html.contains("Hi"), "canonical extraction body missing");
        // The chrome-fold drops the wrapper; the body content is kept.
        assert!(html.contains("hello"), "body content not extracted");
    }
}
