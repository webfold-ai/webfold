//! End-to-end write → read round trip for the four-record capture set, and
//! the negative case: a corrupted digest must be detected, not tolerated.
//!
//! DELIBERATE UPDATE (2026-10): these assertions cover the record set the
//! writer emits AFTER this change — warcinfo + request + response + metadata,
//! each with `WARC-Block-Digest` / `WARC-Payload-Digest`, each at a true byte
//! offset in both the CDX and the `.idx` sidecar. Before this change the
//! writer emitted a lone `response` record at offset 0 with no standard
//! digest header.
//!
//! RECONCILED WITH THE HTTP-BLOCK SHAPE (PR #37): the default writer now emits
//! `WarcShape::HttpBlock` (WARC/1.1). The assertions that pin the original
//! body-only bytes (WARC/1.0 version line, `format: WARC File Format 1.0`,
//! the header-covering block-digest scope, the request text as the record
//! body) run against `WarcOptions::body_only()`; each has an `http_block_*`
//! twin for the default shape, and the shape-independent offset/index tests
//! run for both.

use super::*;

fn tempdir(tag: &str) -> std::path::PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("warc-roundtrip-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn fixture() -> (FetchResponse, WarcMeta) {
    let response = FetchResponse {
        status: 200,
        headers: vec![
            ("content-type".into(), "text/html; charset=utf-8".into()),
            ("server".into(), "nginx/1.18".into()),
        ],
        body: b"<html><body><h1>captured page</h1></body></html>".to_vec(),
    };
    let meta = WarcMeta {
        fetched_at: DateTime::parse_from_rfc3339("2026-10-04T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc),
        fetch_backend: "NativeFetcher",
        circuit_token: None,
        tlp: Some("AMBER".into()),
        retention_days: Some(30),
        parser_version: "0.1.0",
        is_part_of: Some("collection-2026-10".into()),
    };
    (response, meta)
}

/// The two shapes, with the WARC version line each writes.
fn shapes() -> [(WarcOptions, &'static str, &'static str); 2] {
    [
        (WarcOptions::default(), "http-block", "WARC/1.1"),
        (WarcOptions::body_only(), "body-only", "WARC/1.0"),
    ]
}

fn write_one(
    dir: &std::path::Path,
    gz: bool,
    opts: WarcOptions,
) -> (std::path::PathBuf, WarcSummary, String) {
    let (response, meta) = fixture();
    let url = "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz4.onion/forum";
    let path = dir.join(if gz { "rt.warc.gz" } else { "rt.warc" });
    let mut writer = WarcWriter::with_options(&path, gz, opts).unwrap();
    let placement = writer
        .write_response(&WarcRecord {
            response: &response,
            target_uri: url,
            meta: &meta,
        })
        .unwrap();
    let summary = writer.finish_with_trailer().unwrap();
    (path, summary, placement.record_id)
}

fn header<'a>(record: &'a ReadRecord, name: &str) -> Option<&'a str> {
    record
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Write one capture, read the whole file back, and assert the full record
/// set with matching ids — the property every downstream citation relies on.
#[test]
fn write_then_read_all_returns_the_four_record_set_with_matching_ids() {
    // Pins the BodyOnly (WARC/1.0) shape; see `http_block_write_then_read_all_...`.
    let dir = tempdir("gz");
    let (path, summary, response_id) = write_one(&dir, true, WarcOptions::body_only());
    assert_eq!(summary.records_written, 1);
    assert_eq!(summary.idx_path, index::index_path_for(&path));

    let decoded = gunzip_whole(&path);
    let records = read_all(&decoded[..]).expect("read_all");
    let types: Vec<&str> = records.iter().map(|r| r.warc_type.as_str()).collect();
    assert_eq!(types, vec!["warcinfo", "request", "response", "metadata"]);

    let warcinfo = &records[0];
    let request = &records[1];
    let response = &records[2];
    let metadata = &records[3];

    // warcinfo: software name + version, format, isPartOf.
    let warcinfo_id = header(warcinfo, "WARC-Record-ID").unwrap();
    assert!(warcinfo_id.starts_with("<urn:uuid:"));
    assert_eq!(header(warcinfo, "software"), Some("webfold/0.1.0"));
    assert_eq!(header(warcinfo, "format"), Some("WARC File Format 1.0"));
    assert_eq!(header(warcinfo, "isPartOf"), Some("collection-2026-10"));

    // Id pairing: request <-> response via WARC-Concurrent-To, and the
    // response also points back at this file's warcinfo.
    let request_id = header(request, "WARC-Record-ID").unwrap();
    assert_eq!(
        header(response, "WARC-Record-ID"),
        Some(response_id.as_str())
    );
    assert_eq!(
        header(request, "WARC-Concurrent-To"),
        Some(response_id.as_str())
    );
    let response_links: Vec<&str> = response
        .headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("WARC-Concurrent-To"))
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(
        response_links,
        vec![warcinfo_id, request_id],
        "a response points back at its warcinfo and its paired request"
    );
    assert_eq!(
        header(metadata, "WARC-Concurrent-To"),
        Some(response_id.as_str())
    );
    assert_ne!(request_id, response_id);
    assert_ne!(request_id, warcinfo_id);

    // The request record is a real HTTP request message.
    // (The reader splits an HTTP message into `head` + payload, so the whole
    // request text is `head ++ body`.)
    let request_body =
        String::from_utf8([request.head.as_slice(), request.body.as_slice()].concat()).unwrap();
    assert!(
        request_body.starts_with("GET /forum HTTP/1.1\r\n"),
        "{request_body}"
    );
    assert!(request_body.contains("Host: "));
    assert!(request_body.contains("User-Agent: webfold/0.1.0\r\n"));
    assert_eq!(
        header(request, "content-type"),
        Some("application/http; msgtype=request")
    );

    // The response carries both standard digests and the legacy header.
    let expected_payload = records::payload_digest(&response.body);
    assert_eq!(
        header(response, "WARC-Payload-Digest"),
        Some(expected_payload.as_str())
    );
    assert!(header(response, "WARC-Block-Digest")
        .unwrap()
        .starts_with("sha256:"));
    assert!(header(response, "Webfold-Body-SHA256-B64").is_some());
    assert_eq!(
        response.target_uri,
        "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz4.onion/forum"
    );
    assert_eq!(
        response.body,
        b"<html><body><h1>captured page</h1></body></html>"
    );

    // The metadata record carries the fetch facts a citation quotes.
    let fields = String::from_utf8(metadata.body.clone()).unwrap();
    assert!(
        fields.contains("fetchedAt: 2026-10-04T12:00:00"),
        "{fields}"
    );
    assert!(fields.contains("finalURL: http://"), "{fields}");
    assert!(fields.contains("status: 200"), "{fields}");
    assert!(
        fields.contains("contentType: text/html; charset=utf-8"),
        "{fields}"
    );
    assert!(fields.contains("contentSHA256: "), "{fields}");
    assert!(
        fields.contains(&format!("payloadDigest: {expected_payload}")),
        "metadata must name the response payload digest"
    );

    // Every digest in the file verifies as written.
    // (`ReadRecord::verify_block_digest` re-joins `head ++ body`, which the
    // free function cannot do for the request record whose head the reader split off.)
    for record in &records {
        record
            .verify_block_digest()
            .unwrap_or_else(|e| panic!("{} record block digest: {e}", record.warc_type));
    }
    records::verify_payload_digest(&response.headers, &response.body).expect("response payload");
    records::verify_payload_digest(&metadata.headers, &metadata.body).expect("metadata payload");
}

/// The negative control: flip one payload byte on a parsed record and the
/// recorded digest must no longer verify — for both digest headers.
#[test]
fn corrupted_digest_is_detected() {
    // BodyOnly: the 1.0 block digest also covers the WARC headers.
    let dir = tempdir("corrupt");
    let (path, _, _) = write_one(&dir, true, WarcOptions::body_only());
    let decoded = gunzip_whole(&path);
    let records = read_all(&decoded[..]).expect("read_all");
    let response = records
        .iter()
        .find(|r| r.warc_type == "response")
        .expect("response record")
        .clone();

    // Clean record passes both checks.
    records::verify_payload_digest(&response.headers, &response.body).expect("clean payload");
    records::verify_block_digest(&response.headers, &response.body).expect("clean block");

    // One flipped payload bit fails the payload digest…
    let mut tampered_body = response.body.clone();
    tampered_body[0] ^= 0x01;
    assert!(
        records::verify_payload_digest(&response.headers, &tampered_body).is_err(),
        "a flipped payload byte must fail WARC-Payload-Digest verification"
    );
    // …and the block digest, since it covers the body too.
    assert!(
        records::verify_block_digest(&response.headers, &tampered_body).is_err(),
        "a flipped payload byte must fail WARC-Block-Digest verification"
    );

    // A tampered header (not the body) also fails the block digest: the block
    // digest covers the header block, not just the content.
    let mut tampered_headers = response.headers.clone();
    if let Some((_, v)) = tampered_headers
        .iter_mut()
        .find(|(k, _)| k == "Content-Type")
    {
        *v = "text/plain".into();
    }
    assert!(
        records::verify_block_digest(&tampered_headers, &response.body).is_err(),
        "a swapped Content-Type must fail WARC-Block-Digest verification"
    );

    // A record whose digest header was swapped for another valid-looking
    // digest is rejected too — this is the classic CDX/WARC mismatch.
    let mut swapped = response.clone();
    if let Some((_, v)) = swapped
        .headers
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case("WARC-Payload-Digest"))
    {
        *v = records::payload_digest(b"a different body entirely");
    }
    assert!(records::verify_payload_digest(&swapped.headers, &swapped.body).is_err());
}

/// The CDX line and the `.idx` sidecar must describe the same bytes, and both
/// must point at the real record — not offset 0.
#[test]
fn cdx_and_index_agree_on_the_true_record_offset() {
    for (opts, label, _) in shapes() {
        let dir = tempdir(&format!("offsets-{label}"));
        let (path, summary, response_id) = write_one(&dir, true, opts);
        let cdx = index::read_cdx(&summary.cdx_path).expect("read cdx");
        assert_eq!(cdx.len(), 1, "one CDX row per response record");
        assert_eq!(
            cdx[0].url,
            "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz4.onion/forum"
        );
        assert_ne!(
            cdx[0].offset, 0,
            "the warcinfo record precedes the response"
        );

        let idx = index::read_index(&summary.idx_path).expect("read idx");
        assert_eq!(idx.len(), 4, "every record is indexed");
        let responses: Vec<&IndexEntry> =
            idx.iter().filter(|e| e.warc_type == "response").collect();
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0].record_id, response_id);
        assert_eq!(responses[0].offset, cdx[0].offset);
        assert_eq!(responses[0].length, cdx[0].length);
        assert!(
            responses[0].offset + responses[0].length <= std::fs::metadata(&path).unwrap().len()
        );

        // The recorded range decodes to exactly the record the CDX describes.
        let decoded =
            random::read_record_at(&path, cdx[0].offset, cdx[0].length).expect("seek+decode");
        assert_eq!(decoded.warc_type, "response");
        assert_eq!(random::record_id_of(&decoded), Some(response_id.as_str()));
        assert_eq!(
            decoded.body,
            b"<html><body><h1>captured page</h1></body></html>"
        );
    }
}

/// Multi-record files: every response gets a distinct, non-overlapping range,
/// and each range decodes to its own record.
#[test]
fn every_record_offset_is_distinct_and_non_overlapping() {
    for (opts, label, _) in shapes() {
        let dir = tempdir(&format!("multi-{label}"));
        let path = dir.join("multi.warc.gz");
        let (_, meta) = fixture();
        let mut writer = WarcWriter::with_options(&path, true, opts).unwrap();
        let mut placements = Vec::new();
        for i in 0..4 {
            let response = FetchResponse {
                status: 200 + (i as u16 % 3),
                headers: vec![("content-type".into(), "text/plain".into())],
                body: format!("payload number {i}").into_bytes(),
            };
            placements.push(
                writer
                    .write_response(&WarcRecord {
                        response: &response,
                        target_uri: &format!("http://a.onion/page/{i}"),
                        meta: &meta,
                    })
                    .unwrap(),
            );
        }
        let summary = writer.finish_with_trailer().unwrap();
        assert_eq!(summary.records_written, 4);

        let mut ranges: Vec<(u64, u64)> = placements
            .iter()
            .map(|p| (p.offset, p.offset + p.length))
            .collect();
        ranges.sort_unstable();
        for pair in ranges.windows(2) {
            assert!(
                pair[0].1 <= pair[1].0,
                "record ranges must not overlap: {:?}",
                ranges
            );
        }
        for (i, placement) in placements.iter().enumerate() {
            let decoded = random::read_record_at(&path, placement.offset, placement.length)
                .expect("random access");
            assert_eq!(decoded.body, format!("payload number {i}").into_bytes());
            assert_eq!(
                random::record_id_of(&decoded),
                Some(placement.record_id.as_str())
            );
        }
    }
}

/// `isPartOf` is OMITTED, not emitted empty, when unset (the WARC spec
/// forbids an empty field value).
#[test]
fn is_part_of_is_omitted_when_unset() {
    for (opts, label, version) in shapes() {
        let dir = tempdir(&format!("nocolection-{label}"));
        let (response, mut meta) = fixture();
        meta.is_part_of = None;
        let path = dir.join("noco.warc");
        let mut writer = WarcWriter::with_options(&path, false, opts).unwrap();
        writer
            .write_response(&WarcRecord {
                response: &response,
                target_uri: "http://a.onion/",
                meta: &meta,
            })
            .unwrap();
        writer.finish_with_trailer().unwrap();
        let text = String::from_utf8(std::fs::read(&path).unwrap()).unwrap();
        let warcinfo = text
            .split(&format!("{version}\r\n"))
            .nth(1)
            .expect("warcinfo record");
        assert!(
            !warcinfo.contains("isPartOf"),
            "unset isPartOf must be absent"
        );
        assert!(warcinfo.contains("software: webfold/0.1.0"));
    }
}

/// Uncompressed `.warc` files carry the same four records at raw byte offsets
/// and read back through the same path.
#[test]
fn plain_warc_files_carry_the_same_record_set_at_raw_offsets() {
    for (opts, label, version) in shapes() {
        let dir = tempdir(&format!("plain-{label}"));
        let (path, summary, response_id) = write_one(&dir, false, opts);
        let bytes = std::fs::read(&path).unwrap();
        let records = read_all(&bytes[..]).expect("read_all");
        let types: Vec<&str> = records.iter().map(|r| r.warc_type.as_str()).collect();
        assert_eq!(types, vec!["warcinfo", "request", "response", "metadata"]);
        let cdx = index::read_cdx(&summary.cdx_path).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        let response_at = text.find("WARC-Type: response").expect("response record");
        let version_at = text[..response_at].rfind(version).expect("version line");
        assert_eq!(
            cdx[0].offset, version_at as u64,
            "for a plain .warc the CDX offset is the raw byte offset of the record"
        );
        let decoded = random::read_record_at(&path, cdx[0].offset, cdx[0].length).unwrap();
        assert_eq!(random::record_id_of(&decoded), Some(response_id.as_str()));
    }
}

/// HttpBlock twin of `write_then_read_all_returns_the_four_record_set_...`:
/// the default writer's file is WARC/1.1 throughout, the response block is a
/// real HTTP message, and every digest verifies against the scope its version
/// defines.
#[test]
fn http_block_write_then_read_all_returns_the_four_record_set_with_matching_ids() {
    let dir = tempdir("http-block-gz");
    let (path, summary, response_id) = write_one(&dir, true, WarcOptions::default());
    assert_eq!(summary.records_written, 1);

    let records = read_all(&gunzip_whole(&path)[..]).expect("read_all");
    let types: Vec<&str> = records.iter().map(|r| r.warc_type.as_str()).collect();
    assert_eq!(types, vec!["warcinfo", "request", "response", "metadata"]);
    assert!(
        records.iter().all(|r| r.version == "1.1"),
        "one version per file"
    );
    let (warcinfo, request, response, metadata) =
        (&records[0], &records[1], &records[2], &records[3]);

    assert_eq!(header(warcinfo, "format"), Some("WARC File Format 1.1"));
    assert_eq!(header(warcinfo, "software"), Some("webfold/0.1.0"));
    assert_eq!(header(warcinfo, "isPartOf"), Some("collection-2026-10"));

    // Pairing: request <-> response, response -> warcinfo + request,
    // metadata -> response.
    let warcinfo_id = header(warcinfo, "WARC-Record-ID").unwrap();
    let request_id = header(request, "WARC-Record-ID").unwrap();
    assert_eq!(
        header(response, "WARC-Record-ID"),
        Some(response_id.as_str())
    );
    assert_eq!(
        header(request, "WARC-Concurrent-To"),
        Some(response_id.as_str())
    );
    let links: Vec<&str> = response
        .headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("WARC-Concurrent-To"))
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(links, vec![warcinfo_id, request_id]);
    assert_eq!(
        header(metadata, "WARC-Concurrent-To"),
        Some(response_id.as_str())
    );

    // The request record is a real, reconstructed HTTP request message.
    assert_eq!(
        header(request, "Content-Type"),
        Some("application/http; msgtype=request")
    );
    let req_head = request.http.as_ref().expect("request http head");
    assert!(matches!(
        &req_head.start,
        HttpStart::Request { method, target, .. } if method == "GET" && target == "/forum"
    ));
    assert_eq!(req_head.header("user-agent"), Some("webfold/0.1.0"));
    assert_eq!(
        header(request, "Webfold-Request-Reconstructed"),
        Some("true")
    );

    // The response block is the HTTP message: status line + headers + body.
    assert_eq!(
        header(response, "Content-Type"),
        Some("application/http; msgtype=response")
    );
    let head = response.http.as_ref().expect("response http head");
    assert_eq!(head.status(), Some(200));
    assert_eq!(
        head.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(head.header("server"), Some("nginx/1.18"));
    assert_eq!(
        response.body,
        b"<html><body><h1>captured page</h1></body></html>"
    );
    assert!(header(response, "Webfold-Body-SHA256-B64").is_some());

    // Payload digest = payload; block digest = whole block (head ++ payload).
    let payload_digest = records::payload_digest(&response.body);
    assert_eq!(
        header(response, "WARC-Payload-Digest"),
        Some(payload_digest.as_str())
    );
    let block = [response.head.as_slice(), response.body.as_slice()].concat();
    assert_eq!(
        header(response, "WARC-Block-Digest"),
        Some(records::payload_digest(&block).as_str())
    );
    assert_ne!(payload_digest, records::payload_digest(&block));
    let fields = String::from_utf8(metadata.body.clone()).unwrap();
    assert!(fields.contains("status: 200"), "{fields}");
    assert!(
        fields.contains(&format!("payloadDigest: {payload_digest}")),
        "{fields}"
    );

    for record in &records {
        record
            .verify_block_digest()
            .unwrap_or_else(|e| panic!("{} block digest: {e}", record.warc_type));
    }
    response.verify_payload_digest().unwrap();
    metadata.verify_payload_digest().unwrap();
    // No file trailer: the last record ends with the standard CRLF CRLF.
    assert!(gunzip_whole(&path).ends_with(b"\r\n\r\n"));
}

/// HttpBlock twin of `corrupted_digest_is_detected`.
#[test]
fn http_block_corrupted_digest_is_detected() {
    let dir = tempdir("http-block-corrupt");
    let (path, _, _) = write_one(&dir, true, WarcOptions::default());
    let records = read_all(&gunzip_whole(&path)[..]).unwrap();
    let response = records
        .iter()
        .find(|r| r.warc_type == "response")
        .unwrap()
        .clone();
    response.verify_payload_digest().expect("clean payload");
    response.verify_block_digest().expect("clean block");

    // A flipped payload byte fails both digests.
    let mut tampered = response.clone();
    tampered.body[0] ^= 0x01;
    assert!(tampered.verify_payload_digest().is_err());
    assert!(tampered.verify_block_digest().is_err());

    // A flipped byte in the stored HTTP head (the status line) leaves the
    // payload digest alone and fails the block digest: that is the property
    // that the block digest covers the whole HTTP message, not just the body.
    let mut tampered = response.clone();
    tampered.head[9] = b'4'; // HTTP/1.1 200 -> 400
    assert!(tampered.verify_payload_digest().is_ok());
    assert!(tampered.verify_block_digest().is_err());

    // A swapped payload-digest header is rejected.
    let mut swapped = response.clone();
    if let Some((_, v)) = swapped
        .headers
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case("WARC-Payload-Digest"))
    {
        *v = records::payload_digest(b"a different body entirely");
    }
    assert!(swapped.verify_payload_digest().is_err());
}
