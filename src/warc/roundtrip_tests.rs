//! End-to-end write → read round trip for the four-record capture set, and
//! the negative case: a corrupted digest must be detected, not tolerated.
//!
//! DELIBERATE UPDATE (2026-10): these assertions cover the record set the
//! writer emits AFTER this change — warcinfo + request + response + metadata,
//! each with `WARC-Block-Digest` / `WARC-Payload-Digest`, each at a true byte
//! offset in both the CDX and the `.idx` sidecar. Before this change the
//! writer emitted a lone `response` record at offset 0 with no standard
//! digest header.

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

fn write_one(dir: &std::path::Path, gz: bool) -> (std::path::PathBuf, WarcSummary, String) {
    let (response, meta) = fixture();
    let url = "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz4.onion/forum";
    let path = dir.join(if gz { "rt.warc.gz" } else { "rt.warc" });
    let mut writer = if gz {
        WarcWriter::new_gz(&path).unwrap()
    } else {
        WarcWriter::new(&path).unwrap()
    };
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
    let dir = tempdir("gz");
    let (path, summary, response_id) = write_one(&dir, true);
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
    let request_body = String::from_utf8(request.body.clone()).unwrap();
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
    for record in &records {
        records::verify_block_digest(&record.headers, &record.body)
            .unwrap_or_else(|e| panic!("{} record block digest: {e}", record.warc_type));
    }
    records::verify_payload_digest(&response.headers, &response.body).expect("response payload");
    records::verify_payload_digest(&metadata.headers, &metadata.body).expect("metadata payload");
}

/// The negative control: flip one payload byte on a parsed record and the
/// recorded digest must no longer verify — for both digest headers.
#[test]
fn corrupted_digest_is_detected() {
    let dir = tempdir("corrupt");
    let (path, _, _) = write_one(&dir, true);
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
    let dir = tempdir("offsets");
    let (path, summary, response_id) = write_one(&dir, true);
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
    let responses: Vec<&IndexEntry> = idx.iter().filter(|e| e.warc_type == "response").collect();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].record_id, response_id);
    assert_eq!(responses[0].offset, cdx[0].offset);
    assert_eq!(responses[0].length, cdx[0].length);
    assert!(responses[0].offset + responses[0].length <= std::fs::metadata(&path).unwrap().len());

    // The recorded range decodes to exactly the record the CDX describes.
    let decoded = random::read_record_at(&path, cdx[0].offset, cdx[0].length).expect("seek+decode");
    assert_eq!(decoded.warc_type, "response");
    assert_eq!(random::record_id_of(&decoded), Some(response_id.as_str()));
    assert_eq!(
        decoded.body,
        b"<html><body><h1>captured page</h1></body></html>"
    );
}

/// Multi-record files: every response gets a distinct, non-overlapping range,
/// and each range decodes to its own record.
#[test]
fn every_record_offset_is_distinct_and_non_overlapping() {
    let dir = tempdir("multi");
    let path = dir.join("multi.warc.gz");
    let (_, meta) = fixture();
    let mut writer = WarcWriter::new_gz(&path).unwrap();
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

/// `isPartOf` is OMITTED, not emitted empty, when unset (the WARC spec
/// forbids an empty field value).
#[test]
fn is_part_of_is_omitted_when_unset() {
    let dir = tempdir("nocolection");
    let (response, mut meta) = fixture();
    meta.is_part_of = None;
    let path = dir.join("noco.warc");
    let mut writer = WarcWriter::new(&path).unwrap();
    writer
        .write_response(&WarcRecord {
            response: &response,
            target_uri: "http://a.onion/",
            meta: &meta,
        })
        .unwrap();
    writer.finish_with_trailer().unwrap();
    let text = String::from_utf8(std::fs::read(&path).unwrap()).unwrap();
    let warcinfo = text.split("WARC/1.0\r\n").nth(1).expect("warcinfo record");
    assert!(
        !warcinfo.contains("isPartOf"),
        "unset isPartOf must be absent"
    );
    assert!(warcinfo.contains("software: webfold/0.1.0"));
}

/// Uncompressed `.warc` files carry the same four records at raw byte offsets
/// and read back through the same path.
#[test]
fn plain_warc_files_carry_the_same_record_set_at_raw_offsets() {
    let dir = tempdir("plain");
    let (path, summary, response_id) = write_one(&dir, false);
    let bytes = std::fs::read(&path).unwrap();
    let records = read_all(&bytes[..]).expect("read_all");
    let types: Vec<&str> = records.iter().map(|r| r.warc_type.as_str()).collect();
    assert_eq!(types, vec!["warcinfo", "request", "response", "metadata"]);
    let cdx = index::read_cdx(&summary.cdx_path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    let response_at = text.find("WARC-Type: response").expect("response record");
    let version_at = text[..response_at].rfind("WARC/1.0").expect("version line");
    assert_eq!(
        cdx[0].offset, version_at as u64,
        "for a plain .warc the CDX offset is the raw byte offset of the record"
    );
    let decoded = random::read_record_at(&path, cdx[0].offset, cdx[0].length).unwrap();
    assert_eq!(random::record_id_of(&decoded), Some(response_id.as_str()));
}
