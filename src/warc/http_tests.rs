//! Tests for the HTTP-block WARC shape: golden bytes, round trips through both
//! writers and the reader, gzip member-per-record, CDX offsets, redaction,
//! Transfer/Content-Encoding handling, legacy compatibility and the mutation
//! controls that prove the status/header checks can fail.

use super::http::{base32_nopad, redact_userinfo, render_exchange, RecordIds};
use super::*;
use chrono::TimeZone;

const GOLDEN: &[u8] = include_bytes!("../../examples/fixtures/warc/exchange.golden.warc");
const LEGACY: &[u8] = include_bytes!("../../examples/fixtures/warc/legacy_body_only.warc");
const GOLDEN_URI: &str = "http://example.com/a?b=1";
const GOLDEN_BODY: &[u8] = b"hello world";

fn golden_meta() -> WarcMeta {
    WarcMeta {
        fetched_at: Utc.with_ymd_and_hms(2026, 9, 30, 0, 0, 0).unwrap(),
        fetch_backend: "NativeFetcher",
        circuit_token: None,
        tlp: Some("AMBER".into()),
        retention_days: Some(30),
        parser_version: "test-0.1",
        is_part_of: None,
    }
}

fn golden_response() -> FetchResponse {
    FetchResponse {
        status: 200,
        headers: vec![
            ("Content-Type".into(), "text/html; charset=utf-8".into()),
            ("Set-Cookie".into(), "sid=abc; HttpOnly".into()),
            ("Content-Length".into(), "11".into()),
        ],
        body: GOLDEN_BODY.to_vec(),
    }
}

fn golden_request() -> WarcRequest {
    WarcRequest {
        method: "GET".into(),
        target: "/a?b=1".into(),
        headers: vec![
            ("Host".into(), "example.com".into()),
            ("Authorization".into(), "Bearer secret-token".into()),
            ("Accept".into(), "*/*".into()),
        ],
        body: Vec::new(),
        reconstructed: false,
    }
}

fn render_golden(resp: &FetchResponse, req: &WarcRequest, opts: &WarcOptions) -> Vec<u8> {
    let meta = golden_meta();
    let rec = WarcRecord {
        response: resp,
        target_uri: GOLDEN_URI,
        meta: &meta,
    };
    let r = render_exchange(
        opts,
        &rec,
        Some(req),
        &RecordIds {
            response: "<urn:uuid:00000000-0000-4000-8000-000000000002>",
            request: "<urn:uuid:00000000-0000-4000-8000-000000000001>",
            response_concurrent_to: &[],
        },
    );
    let mut out = r.request.expect("request rendered");
    out.extend_from_slice(&r.response);
    out
}

fn tmp(name: &str) -> std::path::PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("warc-http-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn header<'a>(r: &'a ReadRecord, name: &str) -> Option<&'a str> {
    r.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// The assertion the status/header contract rests on. Returns Err describing
/// the first violated expectation, so a mutation control can require Err.
fn check_golden_exchange(records: &[ReadRecord]) -> Result<(), String> {
    if records.len() != 2 {
        return Err(format!("expected 2 records, got {}", records.len()));
    }
    let (req, resp) = (&records[0], &records[1]);
    if req.warc_type != "request" || resp.warc_type != "response" {
        return Err("record types are not request, response".into());
    }
    let head = resp.http.as_ref().ok_or("response has no http head")?;
    if head.status() != Some(200) {
        return Err(format!("status is {:?}, expected 200", head.status()));
    }
    if head.header("content-type") != Some("text/html; charset=utf-8") {
        return Err("Content-Type header lost".into());
    }
    if head.header("set-cookie") != Some("sid=abc; HttpOnly") {
        return Err("Set-Cookie header lost".into());
    }
    if resp.body != GOLDEN_BODY {
        return Err("payload differs".into());
    }
    if header(req, "WARC-Concurrent-To") != header(resp, "WARC-Record-ID") {
        return Err("request is not linked to the response".into());
    }
    match &req.http.as_ref().ok_or("request has no http head")?.start {
        HttpStart::Request { method, target, .. } if method == "GET" && target == "/a?b=1" => {}
        other => return Err(format!("unexpected request line {other:?}")),
    }
    Ok(())
}

// ── golden bytes ───────────────────────────────────────────────────────────

#[test]
fn golden_exchange_matches_fixture_byte_for_byte() {
    let got = render_golden(
        &golden_response(),
        &golden_request(),
        &WarcOptions::default(),
    );
    assert_eq!(got, GOLDEN, "rendered:\n{}", String::from_utf8_lossy(&got));
}

#[test]
fn golden_fixture_reads_back_as_a_full_exchange() {
    let records = read_all(GOLDEN).expect("golden parses");
    check_golden_exchange(&records).expect("golden satisfies the contract");
    assert_eq!(records[1].version, "1.1");
    // The stored Authorization is the redaction marker, never the secret.
    let req_head = records[0].http.as_ref().unwrap();
    assert_eq!(req_head.header("authorization"), Some(REDACTED));
    assert!(!String::from_utf8_lossy(GOLDEN).contains("secret-token"));
}

// ── mutation controls ──────────────────────────────────────────────────────

#[test]
fn mutation_control_wrong_status_breaks_golden_and_contract() {
    let mut resp = golden_response();
    resp.status = 404;
    let got = render_golden(&resp, &golden_request(), &WarcOptions::default());
    assert_ne!(got, GOLDEN, "a status change must change the bytes");
    let records = read_all(&got[..]).unwrap();
    assert!(
        check_golden_exchange(&records).is_err(),
        "the status/header contract must fail on a 404"
    );
}

#[test]
fn mutation_control_dropped_header_breaks_golden_and_contract() {
    let mut resp = golden_response();
    resp.headers.retain(|(k, _)| k != "Set-Cookie");
    let got = render_golden(&resp, &golden_request(), &WarcOptions::default());
    assert_ne!(got, GOLDEN);
    let records = read_all(&got[..]).unwrap();
    let err = check_golden_exchange(&records).unwrap_err();
    assert!(err.contains("Set-Cookie"), "{err}");
}

#[test]
fn mutation_control_legacy_body_only_shape_fails_the_contract() {
    // The pre-fix shape: response block is the body only. The contract
    // (status + headers in the WARC) must be unsatisfiable by it, which is the
    // sangsec#12 gap. UPDATED for the merged record set: the file now also has
    // warcinfo/metadata (and a BodyOnly request stub), so the contract is
    // checked on the request+response pair instead of on "the whole file".
    let dir = tmp("mut-legacy");
    let path = dir.join("legacy.warc");
    let meta = golden_meta();
    let resp = golden_response();
    let rec = WarcRecord {
        response: &resp,
        target_uri: GOLDEN_URI,
        meta: &meta,
    };
    let mut w = WarcWriter::with_options(&path, false, WarcOptions::body_only()).unwrap();
    w.write_exchange(&rec, Some(&golden_request())).unwrap();
    w.finish_with_trailer().unwrap();
    let records = read_all_path(&path).unwrap();
    let types: Vec<&str> = records.iter().map(|r| r.warc_type.as_str()).collect();
    assert_eq!(types, vec!["warcinfo", "request", "response", "metadata"]);
    let response = records.iter().find(|r| r.warc_type == "response").unwrap();
    assert!(response.http.is_none(), "BodyOnly stores no HTTP head");
    assert_eq!(response.version, "1.0");
    let pair: Vec<ReadRecord> = records
        .iter()
        .filter(|r| matches!(r.warc_type.as_str(), "request" | "response"))
        .cloned()
        .collect();
    let err = check_golden_exchange(&pair).unwrap_err();
    assert!(err.contains("no http head"), "{err}");
}

#[test]
fn mutation_control_redaction_off_leaks_the_secret() {
    let mut opts = WarcOptions::default();
    opts.redact_sensitive_headers.requests = false;
    let got = render_golden(&golden_response(), &golden_request(), &opts);
    assert!(String::from_utf8_lossy(&got).contains("Bearer secret-token"));
    assert_ne!(got, GOLDEN);
}

// ── round trips through the real writers ───────────────────────────────────

fn write_three(path: &Path, v2: bool, gz: bool) {
    let meta = golden_meta();
    let opts = WarcOptions::default();
    let resp_for = |i: usize| FetchResponse {
        status: 200 + i as u16,
        headers: vec![
            ("Content-Type".into(), "text/plain".into()),
            ("X-Seq".into(), i.to_string()),
        ],
        body: format!("body-{i}").repeat(300).into_bytes(),
    };
    let responses: Vec<FetchResponse> = (0..3).map(resp_for).collect();
    let uris: Vec<String> = (0..3).map(|i| format!("http://h.example/{i}")).collect();
    let req = golden_request();
    if v2 {
        let mut w = WarcWriterV2::with_options(path, gz, opts).unwrap();
        for i in 0..3 {
            let rec = WarcRecord {
                response: &responses[i],
                target_uri: &uris[i],
                meta: &meta,
            };
            w.write_exchange(&rec, Some(&req)).unwrap();
        }
        assert_eq!(w.finish_with_trailer().unwrap().records_written, 3);
    } else {
        let mut w = WarcWriter::with_options(path, gz, opts).unwrap();
        for i in 0..3 {
            let rec = WarcRecord {
                response: &responses[i],
                target_uri: &uris[i],
                meta: &meta,
            };
            w.write_exchange(&rec, Some(&req)).unwrap();
        }
        assert_eq!(w.finish_with_trailer().unwrap().records_written, 3);
    }
}

fn assert_three_round_trip(records: &[ReadRecord]) {
    // UPDATED for the merged record set: warcinfo first, then per capture
    // request + response + metadata (was: 3 request + 3 response records only).
    assert_eq!(records.len(), 1 + 3 * 3, "warcinfo + 3 x (req, resp, meta)");
    assert_eq!(records[0].warc_type, "warcinfo");
    assert_eq!(records[0].version, "1.1");
    for i in 0..3 {
        let (req, resp) = (&records[1 + 3 * i], &records[2 + 3 * i]);
        assert_eq!(records[3 + 3 * i].warc_type, "metadata");
        assert_eq!(
            header(&records[3 + 3 * i], "WARC-Concurrent-To"),
            header(resp, "WARC-Record-ID")
        );
        assert_eq!(req.warc_type, "request");
        assert_eq!(resp.warc_type, "response");
        assert_eq!(resp.target_uri, format!("http://h.example/{i}"));
        let head = resp.http.as_ref().unwrap();
        assert_eq!(head.status(), Some(200 + i as u16));
        assert_eq!(head.header("x-seq"), Some(i.to_string().as_str()));
        assert_eq!(resp.body, format!("body-{i}").repeat(300).into_bytes());
        assert_eq!(
            header(req, "WARC-Concurrent-To"),
            header(resp, "WARC-Record-ID")
        );
        // Every record of an HTTP-block file verifies as written: block digest
        // over the whole HTTP message, payload digest over the payload.
        for r in [req, resp] {
            r.verify_block_digest().unwrap_or_else(|e| panic!("{e}"));
        }
        resp.verify_payload_digest().unwrap();
    }
}

#[test]
fn round_trip_v1_and_v2_plain_and_gz() {
    let dir = tmp("rt");
    for (v2, gz) in [(false, false), (false, true), (true, false), (true, true)] {
        let path = dir.join(format!("rt-{v2}-{gz}.warc{}", if gz { ".gz" } else { "" }));
        write_three(&path, v2, gz);
        let records = read_all_path(&path).unwrap_or_else(|e| panic!("v2={v2} gz={gz}: {e}"));
        assert_three_round_trip(&records);
    }
}

#[test]
fn gzip_output_is_one_member_per_record() {
    let dir = tmp("members");
    let path = dir.join("m.warc.gz");
    write_three(&path, false, true);
    let bytes = std::fs::read(&path).unwrap();

    // A single-member decoder stops after the first record: this is exactly
    // why a reader must use a multi-member decoder (read_all_path does).
    let mut first_only = Vec::new();
    flate2::read::GzDecoder::new(&bytes[..])
        .read_to_end(&mut first_only)
        .unwrap();
    let first = read_all(&first_only[..]).unwrap();
    assert_eq!(first.len(), 1);
    // UPDATED: record 0 is now the warcinfo record (was: the first request).
    assert_eq!(first[0].warc_type, "warcinfo");

    // Each response record decompresses on its own from its CDX offset+length.
    let cdx = std::fs::read_to_string(dir.join("m.warc.gz.cdx")).unwrap();
    let lines: Vec<&str> = cdx.lines().collect();
    assert_eq!(lines.len(), 3);
    for (i, line) in lines.iter().enumerate() {
        let cols: Vec<&str> = line.split('\t').collect();
        assert_eq!(cols.len(), 8, "{line}");
        let (off, len): (usize, usize) = (cols[6].parse().unwrap(), cols[7].parse().unwrap());
        assert!(off > 0, "offset must be real, not the legacy placeholder 0");
        let mut one = Vec::new();
        flate2::read::GzDecoder::new(&bytes[off..off + len])
            .read_to_end(&mut one)
            .unwrap();
        let recs = read_all(&one[..]).unwrap();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].warc_type, "response");
        assert_eq!(recs[0].target_uri, cols[2]);
        assert_eq!(recs[0].target_uri, format!("http://h.example/{i}"));
        assert_eq!(cols[4], (200 + i).to_string(), "cdx status");
    }
}

#[test]
fn plain_cdx_offsets_point_at_response_records() {
    let dir = tmp("cdxplain");
    let path = dir.join("p.warc");
    write_three(&path, true, false);
    let bytes = std::fs::read(&path).unwrap();
    let cdx = std::fs::read_to_string(dir.join("p.warc.cdx")).unwrap();
    for line in cdx.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        let (off, len): (usize, usize) = (cols[6].parse().unwrap(), cols[7].parse().unwrap());
        assert!(bytes[off..].starts_with(b"WARC/1.1\r\nWARC-Type: response\r\n"));
        let recs = read_all(&bytes[off..off + len]).unwrap();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].target_uri, cols[2]);
        assert_eq!(header(&recs[0], "Webfold-Body-SHA256-B64"), Some(cols[5]));
    }
    // The last record ends exactly at EOF: no stray trailer bytes. UPDATED:
    // the last record is the final capture's metadata record (was: its
    // response), so it is read from the `.idx` sidecar instead of the CDX.
    let idx = index::read_index(&index::index_path_for(&path)).unwrap();
    let last = idx.last().unwrap();
    assert_eq!(last.warc_type, "metadata");
    assert_eq!((last.offset + last.length) as usize, bytes.len());
}

#[test]
fn write_exchange_without_request_omits_the_request_record() {
    // UPDATED: `write_response` now pairs a reconstructed request (the #34
    // record set); "no request record" is `write_exchange(rec, None)`.
    let dir = tmp("noreq");
    let (meta, resp) = (golden_meta(), golden_response());
    let rec = WarcRecord {
        response: &resp,
        target_uri: GOLDEN_URI,
        meta: &meta,
    };
    let path = dir.join("n.warc");
    let mut w = WarcWriter::new(&path).unwrap();
    w.write_exchange(&rec, None).unwrap();
    w.finish_with_trailer().unwrap();
    let records = read_all_path(&path).unwrap();
    let types: Vec<&str> = records.iter().map(|r| r.warc_type.as_str()).collect();
    assert_eq!(types, vec!["warcinfo", "response", "metadata"]);
    assert_eq!(records[1].http.as_ref().unwrap().status(), Some(200));
    let links: Vec<&str> = records[1]
        .headers
        .iter()
        .filter(|(k, _)| k == "WARC-Concurrent-To")
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(links, vec![header(&records[0], "WARC-Record-ID").unwrap()]);

    // `write_response` reconstructs the request and says so.
    let path = dir.join("r.warc");
    let mut w = WarcWriter::new(&path).unwrap();
    w.write_response(&rec).unwrap();
    w.finish_with_trailer().unwrap();
    let records = read_all_path(&path).unwrap();
    let types: Vec<&str> = records.iter().map(|r| r.warc_type.as_str()).collect();
    assert_eq!(types, vec!["warcinfo", "request", "response", "metadata"]);
    assert_eq!(
        header(&records[1], "Webfold-Request-Reconstructed"),
        Some("true")
    );
    let head = records[1].http.as_ref().unwrap();
    assert_eq!(head.header("host"), Some("example.com"));
}

// ── Transfer-Encoding / Content-Encoding decisions ─────────────────────────

fn one_response(headers: Vec<(&str, &str)>, body: Vec<u8>) -> (Vec<u8>, ReadRecord) {
    let resp = FetchResponse {
        status: 200,
        headers: headers
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        body,
    };
    let bytes = render_golden(&resp, &golden_request(), &WarcOptions::default());
    let mut records = read_all(&bytes[..]).unwrap();
    (bytes, records.remove(1))
}

#[test]
fn chunked_transfer_encoding_is_replaced_by_content_length() {
    let body = b"already de-chunked by transport".to_vec();
    let (_, rec) = one_response(
        vec![
            ("Transfer-Encoding", "chunked"),
            ("Content-Length", "999"),
            ("Content-Type", "text/plain"),
        ],
        body.clone(),
    );
    let head = rec.http.unwrap();
    assert_eq!(head.header("transfer-encoding"), None);
    assert_eq!(
        head.header("content-length"),
        Some(body.len().to_string().as_str())
    );
    assert_eq!(
        head.header("x-webfold-original-transfer-encoding"),
        Some("chunked")
    );
    assert_eq!(rec.body, body);
}

#[test]
fn content_length_is_kept_verbatim_without_transfer_encoding() {
    // HEAD-style response: Content-Length describes a body that is not there.
    let (_, rec) = one_response(vec![("Content-Length", "1234")], Vec::new());
    assert_eq!(rec.http.unwrap().header("content-length"), Some("1234"));
    assert!(rec.body.is_empty());
}

#[test]
fn content_encoding_gzip_body_is_stored_as_received() {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(b"<html>compressed on the wire</html>")
        .unwrap();
    let gz = enc.finish().unwrap();
    let (bytes, rec) = one_response(
        vec![("Content-Encoding", "gzip"), ("Content-Type", "text/html")],
        gz.clone(),
    );
    let head = rec.http.as_ref().unwrap();
    assert_eq!(head.header("content-encoding"), Some("gzip"));
    assert_eq!(rec.body, gz, "payload stays compressed");
    let mut plain = Vec::new();
    flate2::read::GzDecoder::new(&rec.body[..])
        .read_to_end(&mut plain)
        .unwrap();
    assert_eq!(plain, b"<html>compressed on the wire</html>");
    let expect = format!(
        "WARC-Payload-Digest: sha256:{}",
        base32_nopad(&Sha256::digest(&gz))
    );
    assert!(String::from_utf8_lossy(&bytes).contains(&expect));
}

#[test]
fn header_values_cannot_forge_headers_and_bad_names_are_counted() {
    let (bytes, rec) = one_response(
        vec![
            ("X-Evil", "a\r\nSet-Cookie: forged=1"),
            ("Bad Name", "x"),
            ("", "y"),
        ],
        b"b".to_vec(),
    );
    let head = rec.http.unwrap();
    assert_eq!(head.header("set-cookie"), None);
    assert_eq!(head.header("x-evil"), Some("a  Set-Cookie: forged=1"));
    assert_eq!(head.headers.len(), 1);
    assert!(String::from_utf8_lossy(&bytes).contains("Webfold-Dropped-Invalid-Headers: 2\r\n"));
}

// ── credentials ────────────────────────────────────────────────────────────

fn sensitive_request() -> WarcRequest {
    let mut r = golden_request();
    r.headers
        .push(("cookie".into(), "session=TOPSECRET".into()));
    r.headers
        .push(("Proxy-Authorization".into(), "Basic UFJPWFk=".into()));
    r
}

fn sensitive_response() -> FetchResponse {
    let mut r = golden_response();
    r.headers
        .push(("Set-Cookie".into(), "tracker=SETSECRET".into()));
    r
}

#[test]
fn default_redacts_request_credentials_but_not_set_cookie() {
    let bytes = render_golden(
        &sensitive_response(),
        &sensitive_request(),
        &WarcOptions::default(),
    );
    let text = String::from_utf8_lossy(&bytes).into_owned();
    for secret in ["secret-token", "TOPSECRET", "UFJPWFk="] {
        assert!(!text.contains(secret), "{secret} leaked");
    }
    assert!(text.contains("Set-Cookie: sid=abc; HttpOnly\r\n"));
    assert!(text.contains("Set-Cookie: tracker=SETSECRET\r\n"));
    let records = read_all(&bytes[..]).unwrap();
    let req = records[0].http.as_ref().unwrap();
    for name in ["authorization", "cookie", "proxy-authorization"] {
        assert_eq!(req.header(name), Some(REDACTED), "{name}");
    }
    assert_eq!(
        header(&records[0], "Webfold-Redacted-Headers"),
        Some("Authorization, cookie, Proxy-Authorization")
    );
    assert_eq!(header(&records[1], "Webfold-Redacted-Headers"), None);
}

#[test]
fn opt_in_response_redaction_and_opt_out_request_redaction() {
    let mut opts = WarcOptions::default();
    opts.redact_sensitive_headers.responses = true;
    let text = String::from_utf8_lossy(&render_golden(
        &sensitive_response(),
        &sensitive_request(),
        &opts,
    ))
    .into_owned();
    assert!(!text.contains("SETSECRET") && !text.contains("sid=abc"));
    assert!(text.contains("Set-Cookie: [REDACTED]\r\n"));
    assert!(text.contains("Webfold-Redacted-Headers: Set-Cookie\r\n"));

    opts.redact_sensitive_headers.requests = false;
    let text = String::from_utf8_lossy(&render_golden(
        &sensitive_response(),
        &sensitive_request(),
        &opts,
    ))
    .into_owned();
    assert!(text.contains("Authorization: Bearer secret-token\r\n"));
    assert!(text.contains("cookie: session=TOPSECRET\r\n"));
    assert!(!text.contains("SETSECRET"));
}

#[test]
fn url_userinfo_password_is_redacted_in_warc_and_cdx() {
    assert_eq!(
        redact_userinfo("https://alice:hunter2@host.example:8443/p?q=1"),
        "https://alice:[REDACTED]@host.example:8443/p?q=1"
    );
    assert_eq!(
        redact_userinfo("https://alice@host/"),
        "https://alice@host/"
    );
    assert_eq!(redact_userinfo("https://host/a@b:c"), "https://host/a@b:c");
    assert_eq!(redact_userinfo("not a url"), "not a url");

    let dir = tmp("userinfo");
    let path = dir.join("u.warc");
    let (meta, resp) = (golden_meta(), golden_response());
    let rec = WarcRecord {
        response: &resp,
        target_uri: "https://alice:hunter2@host.example/p",
        meta: &meta,
    };
    let mut w = WarcWriter::new(&path).unwrap();
    w.write_response(&rec).unwrap();
    w.finish_with_trailer().unwrap();
    let warc = std::fs::read_to_string(&path).unwrap();
    let cdx = std::fs::read_to_string(dir.join("u.warc.cdx")).unwrap();
    assert!(!warc.contains("hunter2") && !cdx.contains("hunter2"));
    assert!(warc.contains("WARC-Target-URI: https://alice:[REDACTED]@host.example/p\r\n"));
}

#[test]
fn request_from_options_is_marked_reconstructed_and_keeps_extra_headers() {
    let opts = FetchOptions {
        user_agent: Some("webfold-test/1".into()),
        extra_headers: Some(vec![("Authorization".into(), "Bearer abc".into())]),
        ..FetchOptions::default()
    };
    let req = WarcRequest::from_options("https://u:p@h.example:81/x/y?z=1#frag", &opts);
    assert_eq!(req.method, "GET");
    assert_eq!(req.target, "/x/y?z=1");
    assert_eq!(
        req.headers[0],
        ("Host".to_string(), "h.example:81".to_string())
    );
    assert_eq!(req.headers[1].0, "User-Agent");
    assert!(req.reconstructed);
    assert_eq!(
        WarcRequest::from_options("https://h.example?q=1", &opts).target,
        "/?q=1"
    );
    assert_eq!(
        WarcRequest::from_options("https://h.example", &opts).target,
        "/"
    );

    let meta = golden_meta();
    let resp = golden_response();
    let rec = WarcRecord {
        response: &resp,
        target_uri: "https://h.example/x",
        meta: &meta,
    };
    let r = render_exchange(
        &WarcOptions::default(),
        &rec,
        Some(&req),
        &RecordIds {
            response: "<urn:uuid:a>",
            request: "<urn:uuid:b>",
            response_concurrent_to: &[],
        },
    );
    let text = String::from_utf8_lossy(&r.request.unwrap()).into_owned();
    assert!(text.contains("Webfold-Request-Reconstructed: true\r\n"));
    assert!(text.contains("Authorization: [REDACTED]\r\n"));
}

// ── reader compatibility (both shapes) ─────────────────────────────────────

#[test]
fn legacy_fixture_still_reads_and_has_no_http_head() {
    let records = read_all(LEGACY).expect("legacy fixture parses");
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].version, "1.0");
    assert!(records.iter().all(|r| r.http.is_none()));
    assert_eq!(records[0].body, b"<html>one</html>");
    assert_eq!(records[1].body, b"plain two");
    assert_eq!(records[1].target_uri, "http://old.example/two");
}

#[test]
fn a_file_mixing_both_shapes_reads_in_order() {
    let mut mixed = LEGACY.to_vec();
    // A legacy trailer sits between: the reader must continue past it.
    mixed.extend_from_slice(GOLDEN);
    let records = read_all(&mixed[..]).expect("mixed parses");
    assert_eq!(records.len(), 4);
    assert!(records[0].http.is_none() && records[1].http.is_none());
    assert_eq!(records[2].warc_type, "request");
    assert_eq!(records[3].http.as_ref().unwrap().status(), Some(200));
    assert_eq!(records[3].body, GOLDEN_BODY);
}

#[test]
fn body_only_writer_keeps_the_legacy_response_shape() {
    // UPDATED for the merged record set. Still pinned: WARC/1.0, the response
    // block is exactly the body, no HTTP head, the response Content-Type is
    // the body's MIME type, CDX has 8 columns. Changed: the file now opens
    // with warcinfo and carries request/metadata (the #34 record set), ends
    // with the 1.0 trailer, and the CDX offset/length are the record's true
    // byte range instead of the placeholder `0` / body length.
    for v2 in [false, true] {
        let dir = tmp("legacy-writer");
        let path = dir.join(format!("l-{v2}.warc"));
        let (meta, resp) = (golden_meta(), golden_response());
        let rec = WarcRecord {
            response: &resp,
            target_uri: GOLDEN_URI,
            meta: &meta,
        };
        if v2 {
            let mut w = WarcWriterV2::with_options(&path, false, WarcOptions::body_only()).unwrap();
            w.write_response(&rec).unwrap();
            w.finish_with_trailer().unwrap();
        } else {
            let mut w = WarcWriter::with_options(&path, false, WarcOptions::body_only()).unwrap();
            w.write_response(&rec).unwrap();
            w.finish_with_trailer().unwrap();
        }
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"WARC/1.0\r\n"));
        assert!(!String::from_utf8_lossy(&bytes).contains("WARC/1.1"));
        let records = read_all(&bytes[..]).unwrap();
        assert!(records.iter().all(|r| r.version == "1.0"));
        let response = records.iter().find(|r| r.warc_type == "response").unwrap();
        assert!(response.http.is_none());
        assert_eq!(response.body, GOLDEN_BODY);
        assert!(response.head.is_empty());
        assert_eq!(
            header(response, "Content-Type"),
            Some("text/html; charset=utf-8")
        );
        assert_eq!(header(response, "Content-Length"), Some("11"));
        response.verify_block_digest().unwrap();
        response.verify_payload_digest().unwrap();
        let cdx = std::fs::read_to_string(dir.join(format!("l-{v2}.warc.cdx"))).unwrap();
        let cols: Vec<&str> = cdx.trim_end().split('\t').collect();
        assert_eq!(cols.len(), 8);
        assert_ne!(cols[6], "0", "offset is the true record offset now");
        let (off, len): (usize, usize) = (cols[6].parse().unwrap(), cols[7].parse().unwrap());
        assert!(bytes[off..off + len].starts_with(b"WARC/1.0\r\nWARC-Type: response\r\n"));
    }
}

#[test]
fn legacy_gz_stream_still_reads_via_read_all_path() {
    // UPDATED: the writer no longer produces a single-stream gzip (every
    // record is its own member), so the legacy stream is built here from the
    // legacy fixture; the property under test is the READER's compatibility.
    use flate2::write::GzEncoder;
    let dir = tmp("legacy-gz");
    let path = dir.join("l.warc.gz");
    let mut enc = GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(LEGACY).unwrap();
    std::fs::write(&path, enc.finish().unwrap()).unwrap();
    let records = read_all_path(&path).unwrap();
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|r| r.http.is_none()));
    assert_eq!(records[0].body, b"<html>one</html>");
}

#[test]
fn payload_offset_handles_both_shapes() {
    let block = b"HTTP/1.1 200 OK\r\nA: b\r\n\r\nBODY";
    assert_eq!(
        payload_offset(Some(RESPONSE_CONTENT_TYPE), block),
        Some(block.len() - 4)
    );
    assert_eq!(payload_offset(None, block), Some(block.len() - 4));
    // Legacy: Content-Type is the body's MIME type, the block is all payload.
    assert_eq!(payload_offset(Some("text/html"), b"<p>x</p>"), Some(0));
    assert_eq!(find_header_end(b"HTTP/1.1 200 OK\nA: b\n\nBODY"), Some(22));
    assert_eq!(find_header_end(b"no terminator"), None);
}

#[test]
fn http_block_parse_errors_are_reported() {
    let rec = |ct: &str, block: &str| {
        format!(
            "WARC/1.1\r\nWARC-Type: response\r\nContent-Type: {ct}\r\nContent-Length: {}\r\n\r\n{block}\r\n\r\n",
            block.len()
        )
    };
    for bad in [
        "NOTHTTP 200 OK\r\n\r\n",
        "HTTP/1.1 20 OK\r\n\r\n",
        "HTTP/1.1 200 OK\r\nNo-Colon\r\n\r\n",
        "HTTP/1.1 200 OK\r\nA: b\r\n",
    ] {
        let r = read_all(rec(RESPONSE_CONTENT_TYPE, bad).as_bytes());
        assert!(r.is_err(), "{bad:?} should be rejected");
    }
    // obs-fold continuation joins onto the previous value
    let ok = read_all(
        rec(
            RESPONSE_CONTENT_TYPE,
            "HTTP/1.1 200 OK\r\nA: b\r\n  c\r\n\r\nX",
        )
        .as_bytes(),
    )
    .unwrap();
    assert_eq!(ok[0].http.as_ref().unwrap().header("a"), Some("b c"));
    assert_eq!(ok[0].body, b"X");
    // A non-http Content-Type is never parsed as HTTP, whatever the bytes.
    let legacy_like = read_all(rec("text/html", "HTTP/1.1 200 OK\r\n\r\nX").as_bytes()).unwrap();
    assert!(legacy_like[0].http.is_none());
}

#[test]
fn base32_matches_rfc4648_vectors() {
    // RFC 4648 section 10, padding stripped.
    assert_eq!(base32_nopad(b""), "");
    assert_eq!(base32_nopad(b"f"), "MY");
    assert_eq!(base32_nopad(b"fo"), "MZXQ");
    assert_eq!(base32_nopad(b"foo"), "MZXW6");
    assert_eq!(base32_nopad(b"foob"), "MZXW6YQ");
    assert_eq!(base32_nopad(b"fooba"), "MZXW6YTB");
    assert_eq!(base32_nopad(b"foobar"), "MZXW6YTBOI");
    assert_eq!(base32_nopad(&Sha256::digest(b"")).len(), 52);
}

// ── documented BodyOnly record set, request method, public verifier ────────

fn write_records(
    opts: WarcOptions,
    req: Option<&WarcRequest>,
    reconstruct: bool,
) -> Vec<ReadRecord> {
    let dir = tmp("shape-docs");
    let path = dir.join(format!("{}.warc", Uuid::new_v4()));
    let (meta, resp) = (golden_meta(), golden_response());
    let rec = WarcRecord {
        response: &resp,
        target_uri: GOLDEN_URI,
        meta: &meta,
    };
    let mut w = WarcWriter::with_options(&path, false, opts).unwrap();
    if reconstruct {
        w.write_response(&rec).unwrap();
    } else {
        w.write_exchange(&rec, req).unwrap();
    }
    w.finish_with_trailer().unwrap();
    read_all_path(&path).unwrap()
}

fn types(records: &[ReadRecord]) -> Vec<&str> {
    records.iter().map(|r| r.warc_type.as_str()).collect()
}

#[test]
fn body_only_record_set_matches_its_documentation() {
    // The docs on `WarcShape::BodyOnly` / `WarcOptions::body_only`: WARC/1.0,
    // the same four records as HttpBlock, request record is a STUB (caller's
    // method + Host/User-Agent/Accept; other caller headers are not archived),
    // response block is the body only. `write_exchange(rec, None)` drops the
    // request record and nothing else.
    let mut post = golden_request();
    post.headers
        .push(("X-Caller-Only".into(), "must-not-be-archived".into()));
    for (label, records) in [
        (
            "write_response",
            write_records(WarcOptions::body_only(), None, true),
        ),
        (
            "write_exchange(Some)",
            write_records(WarcOptions::body_only(), Some(&post), false),
        ),
    ] {
        assert_eq!(
            types(&records),
            vec!["warcinfo", "request", "response", "metadata"],
            "{label}"
        );
        assert!(records.iter().all(|r| r.version == "1.0"), "{label}");
        let stub = records[1].http.as_ref().expect("stub is an HTTP request");
        assert!(matches!(&stub.start, HttpStart::Request { method, .. } if method == "GET"));
        assert!(stub.header("host").is_some() && stub.header("user-agent").is_some());
        assert!(stub.header("x-caller-only").is_none(), "{label}: stub only");
        assert!(
            stub.header("authorization").is_none(),
            "{label}: no credentials"
        );
        assert!(
            records[2].http.is_none() && records[2].head.is_empty(),
            "{label}"
        );
        assert_eq!(records[2].body, GOLDEN_BODY, "{label}");
    }
    let none = write_records(WarcOptions::body_only(), None, false);
    assert_eq!(types(&none), vec!["warcinfo", "response", "metadata"]);
}

#[test]
fn post_request_method_reaches_the_request_block_and_the_metadata_record() {
    let mut req = golden_request();
    req.method = "POST".into();
    req.body = b"a=1".to_vec();
    for opts in [WarcOptions::default(), WarcOptions::body_only()] {
        let label = format!("{:?}", opts.shape);
        let records = write_records(opts, Some(&req), false);
        assert_eq!(
            types(&records),
            vec!["warcinfo", "request", "response", "metadata"]
        );
        let start = &records[1].http.as_ref().unwrap().start;
        assert!(
            matches!(start, HttpStart::Request { method, .. } if method == "POST"),
            "{label}: request block says {start:?}"
        );
        let fields = String::from_utf8_lossy(&records[3].body).into_owned();
        assert!(fields.contains("httpMethod: POST\n"), "{label}: {fields}");
    }
    // A reconstructed request stays GET, in the request block and the metadata.
    for opts in [WarcOptions::default(), WarcOptions::body_only()] {
        let records = write_records(opts, None, true);
        assert!(matches!(
            &records[1].http.as_ref().unwrap().start,
            HttpStart::Request { method, .. } if method == "GET"
        ));
        assert!(String::from_utf8_lossy(&records[3].body).contains("httpMethod: GET\n"));
    }
    // A method that cannot be a token cannot forge a metadata field.
    let mut evil = golden_request();
    evil.method = "GET\nstatus: 999".into();
    let records = write_records(WarcOptions::default(), Some(&evil), false);
    let fields = String::from_utf8_lossy(&records[3].body).into_owned();
    assert!(!fields.contains("status: 999"), "{fields}");
}

#[test]
fn public_block_digest_verifier_accepts_default_records_and_rejects_tampered_ones() {
    let records = write_records(WarcOptions::default(), None, true);
    assert!(records.iter().all(|r| r.version == "1.1"));
    for r in &records {
        crate::warc::verify_block_digest(r)
            .unwrap_or_else(|e| panic!("valid {} record rejected: {e}", r.warc_type));
    }
    let response = records[2].clone();
    let mut bad_payload = response.clone();
    bad_payload.body[0] ^= 0x01;
    assert!(crate::warc::verify_block_digest(&bad_payload).is_err());
    let mut bad_head = response.clone();
    bad_head.head[9] = b'4'; // 200 -> 400
    assert!(crate::warc::verify_block_digest(&bad_head).is_err());

    // BodyOnly (1.0) records verify through the same entry point...
    for r in &write_records(WarcOptions::body_only(), None, true) {
        crate::warc::verify_block_digest(r).unwrap();
    }
    // ...and the 1.0-only function is honest about its scope: it accepts a
    // 1.0 content block and refuses a valid 1.1 record.
    let legacy = write_records(WarcOptions::body_only(), None, true);
    crate::warc::verify_block_digest_warc10(&legacy[2].headers, &legacy[2].body).unwrap();
    let block = [response.head.as_slice(), response.body.as_slice()].concat();
    assert!(crate::warc::verify_block_digest_warc10(&response.headers, &block).is_err());
}
