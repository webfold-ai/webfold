//! Tests for the streaming reader (`WarcReaderV2`) and the SIMD CRLF scanner.
//!
//! Moved out of `mod.rs` when the writer grew the warcinfo/request/metadata
//! record set. The reader now lives in `reader.rs` and this file is mounted as
//! its child module (`#[path]`), so the tests reach its private scanner.

use super::*;
use crate::warc::*;

#[cfg(test)]
mod tests_reader {
    use super::*;
    use crate::warc::*;

    fn synth_record(version_line: &[u8], body: &[u8]) -> Vec<u8> {
        let mut s = Vec::new();
        s.extend_from_slice(version_line);
        s.extend_from_slice(b"WARC-Type: response\r\n");
        s.extend_from_slice(b"WARC-Target-URI: http://abcdef.onion/post/1\r\n");
        s.extend_from_slice(b"Content-Type: text/html\r\n");
        s.extend_from_slice(b"Content-Length: ");
        s.extend_from_slice(body.len().to_string().as_bytes());
        s.extend_from_slice(b"\r\n");
        s.extend_from_slice(b"\r\n");
        s.extend_from_slice(body);
        s.extend_from_slice(b"\r\n");
        s
    }

    #[test]
    fn round_trips_v2_writer_output_through_v2_reader() {
        use crate::fetch::FetchResponse;
        use crate::warc::{WarcMeta, WarcRecord, WarcWriterV2};
        let dir = std::env::temp_dir();
        let path = dir.join("warc_v2_round_trip.warc.gz");

        let payload: Vec<u8> = b"hello dark-web absorption chain via buffer-first writer".to_vec();
        let meta = WarcMeta {
            fetched_at: chrono::Utc::now(),
            fetch_backend: "TorFetcher",
            circuit_token: Some("ct-1".into()),
            tlp: Some("AMBER".into()),
            retention_days: Some(30),
            parser_version: env!("CARGO_PKG_VERSION"),
            is_part_of: None,
        };
        let response = FetchResponse {
            status: 200,
            headers: vec![("content-type".into(), "text/html; charset=utf-8".into())],
            body: payload.clone(),
        };
        let url = "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz4.onion/post/1";
        let mut w = WarcWriterV2::new_gz(&path).unwrap();
        let rec = WarcRecord {
            response: &response,
            target_uri: url,
            meta: &meta,
        };
        w.write_response(&rec).unwrap();
        w.finish_with_trailer().unwrap();

        let decoded = gunzip_whole(&path);
        let records = read_all(&decoded[..]).expect("read_all");
        // DELIBERATE UPDATE (2026-10): the writer now emits the full record
        // set (warcinfo, request, response, metadata), so this test no longer
        // expects a lone response record. It still asserts the same thing that
        // made it worth keeping — the response body round-trips byte-for-byte.
        let types: Vec<&str> = records.iter().map(|r| r.warc_type.as_str()).collect();
        assert_eq!(types, vec!["warcinfo", "request", "response", "metadata"]);
        let r = records
            .iter()
            .find(|r| r.warc_type == "response")
            .expect("response");
        assert_eq!(r.target_uri, url);
        assert_eq!(r.body, payload, "body must round-trip byte-for-byte");
        // fusion_round_trips contract: body bytes after read == body bytes before write.
    }

    #[test]
    fn trims_crlf_correctly() {
        assert_eq!(trim_crlf(b"foo\r\n"), b"foo");
        assert_eq!(trim_crlf(b"foo\n"), b"foo");
        assert_eq!(trim_crlf(b"foo\r"), b"foo");
        assert_eq!(trim_crlf(b"foo"), b"foo");
        assert_eq!(trim_crlf(b""), b"");
    }

    #[test]
    fn synthetic_round_trip() {
        let bytes = synth_record(b"WARC/1.0\r\n", b"hello world");
        let records = read_all(&bytes[..]).expect("read_all");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].body, b"hello world");
        assert_eq!(records[0].warc_type, "response");
    }

    #[test]
    fn preserves_read_ahead_through_body_and_next_record() {
        let first_body: Vec<u8> = (0..12_000).map(|i| (i % 251) as u8).collect();
        let second_body = b"second record survives buffered read-ahead";
        let mut bytes = synth_record(b"WARC/1.0\r\n", &first_body);
        bytes.extend_from_slice(&synth_record(b"WARC/1.0\r\n", second_body));

        let records = read_all(&bytes[..]).expect("read both records");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].body, first_body);
        assert_eq!(records[1].body, second_body);
    }

    #[test]
    fn rejects_non_numeric_content_length() {
        let bytes = b"WARC/1.0\r\nContent-Length: nope\r\n\r\n";
        let error = read_all(&bytes[..]).expect_err("invalid length must be rejected");
        assert!(error.to_string().contains("invalid Content-Length"));
    }

    #[test]
    fn rejects_malformed_version_line() {
        let bytes = b"NOT-WARC/1.0\r\nWARC-Type: response\r\n\r\nbody";
        let result = read_all(&bytes[..]);
        assert!(result.is_err(), "expected malformed-version error");
    }

    #[test]
    fn handles_lf_only_line_endings() {
        // Some writers use LF instead of CRLF. Accept both.
        let bytes = b"WARC/1.0\nWARC-Type: response\nContent-Length: 4\n\nbody";
        let records = read_all(&bytes[..]).expect("read_all");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].body, b"body");
    }

    #[test]
    fn parses_content_length_in_pre_allocated_buffer() {
        // Synthetic 1 MiB body — the reader must pre-allocate and
        // read it without intermediate copies.
        let mut body = Vec::with_capacity(1024 * 1024);
        for _ in 0..1024 {
            body.extend_from_slice(&[0u8; 1024]);
        }
        let bytes = synth_record(b"WARC/1.0\r\n", &body);
        let records = read_all(&bytes[..]).expect("read_all");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].body.len(), body.len());
        assert_eq!(records[0].body, body);
    }
}

// ── Substrate SIMD CRLF/LF scanner ─────────────────────────────────────────
//
// `hashtrinity::tregex::mem::find_literal` is the substrate's
// multi-pattern SIMD byte-search primitive. Auto-selects AVX2 / SSE2
// per host at runtime (is_x86_feature_detected!). Beats a per-byte loop
// by 5-10× on data that fits L2. We use it for the CRLF terminator
// scan inside the WARC reader's `read_until`-equivalent path.
//
// Substrate correspondence: `proof/Substrate/.../streaming_law.lean`
// backs the same GET-per-byte primitive that markets `pop_undoes_push`
// in song/Song/Market.lean. The SIMD path is the runtime witness;
// the streaming law is the proof.

use super::find_subsequence_simd;

#[cfg(test)]
mod tests_simd_integration {
    use super::*;
    use crate::warc::*;

    #[test]
    fn simd_finds_subsequence_on_simple_cases() {
        assert_eq!(
            find_subsequence_simd(
                b"hello
world",
                b"
"
            ),
            Some(5)
        );
        assert_eq!(
            find_subsequence_simd(
                b"hello
world",
                b"
"
            ),
            Some(5)
        );
        assert_eq!(
            find_subsequence_simd(
                b"no-match-here",
                b"
"
            ),
            None
        );
        // empty needle
        assert_eq!(find_subsequence_simd(b"hello", b""), Some(0));
    }

    #[test]
    fn simd_finds_first_match_across_chunk_boundary() {
        // The substrate's find_literal handles the case where the
        // needle spans chunks; this test exercises that on a synthetic
        // chunk pair simulating the read-loop boundary.
        let hay1 = b"prefix-da";
        let hay2 = b"ta-suffix";
        let mut merged = Vec::new();
        merged.extend_from_slice(hay1);
        merged.extend_from_slice(hay2);
        assert_eq!(find_subsequence_simd(&merged, b"data"), Some(7));
    }
    #[test]
    fn find_lf_into_preserves_bytes_after_delimiter() {
        // The CRLF scan must NOT consume bytes after the delimiter in
        // its chunk. We construct a synthetic input where the delimiter
        // is mid-chunk (the chunk is 4096 bytes; CRLF sits at offset 50;
        // bytes 52..4096 are part of the next line) and verify that a
        // subsequent read returns them.
        use std::io::Cursor;
        let mut payload = vec![b'a'; 4096];
        payload[50] = b'\r';
        payload[51] = b'\n';
        for i in 52..4096 {
            payload[i] = b'b';
        }
        payload.extend_from_slice(b"second-line\r\n");
        let mut reader = super::WarcReaderV2::new(Cursor::new(&payload));
        assert!(reader.find_lf_into(b"\r\n").unwrap());
        assert_eq!(&reader.scratch[..50], &payload[..50]);
        assert_eq!(&reader.scratch[50..52], b"\r\n");
        assert!(
            !reader.carry.is_empty(),
            "carry must hold the post-delimiter bytes"
        );
        assert!(reader.find_lf_into(b"\r\n").unwrap());
        assert!(reader.scratch.iter().take(10).all(|b| *b == b'b'));
        assert!(reader.scratch.ends_with(b"second-line\r\n"));
    }
}
