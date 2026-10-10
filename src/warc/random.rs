//! Random access into a webfold-written WARC file: seek to a recorded byte
//! range, decode exactly one gzip member, parse exactly one record.
//!
//! This is the payoff of recording real offsets (`warc/index.rs`) and of
//! writing one self-contained gzip member per record (`warc/mod.rs`). Before
//! both, the only way to reach record N was to decode records 0..N.
//!
//! No third-party reader is used or assumed: the member is handed to
//! `flate2`'s `GzDecoder` (already a dependency for the writer) and the
//! decoded bytes go through this crate's own [`super::WarcReaderV2`], the same
//! parser `read_all` uses — so random access and sequential access cannot
//! disagree about what a record is.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use flate2::read::GzDecoder;

use super::index::{IndexEntry, RecordPlacement};
use super::{ReadRecord, WarcReadError, WarcReaderV2};

/// Read exactly one record from `path` at the byte range `[offset, offset +
/// length)`. Works for both `.warc` (raw bytes) and `.warc.gz` (one gzip
/// member); the gzip magic bytes decide which.
///
/// `length` is the on-disk length, so the read is bounded: at most `length`
/// bytes are pulled off disk regardless of what the record claims to be.
/// Returns [`WarcReadError::Malformed`] if the range does not decode to
/// exactly one record — a truncated file, a stale offset, or a corrupted
/// member all land here rather than silently yielding garbage.
pub fn read_record_at(path: &Path, offset: u64, length: u64) -> Result<ReadRecord, WarcReadError> {
    let mut file = File::open(path).map_err(|e| {
        WarcReadError::Io(std::io::Error::new(
            e.kind(),
            format!("open {}: {e}", path.display()),
        ))
    })?;
    file.seek(SeekFrom::Start(offset))?;
    let mut raw = vec![
        0u8;
        usize::try_from(length).map_err(|_| {
            WarcReadError::Malformed("recorded record length exceeds address space")
        })?
    ];
    file.read_exact(&mut raw)?;

    let decoded: Vec<u8> = if raw.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::with_capacity(raw.len() * 2);
        GzDecoder::new(&raw[..]).read_to_end(&mut out)?;
        out
    } else {
        raw
    };

    let mut reader = WarcReaderV2::new(&decoded[..]);
    let record = reader.next_record()?.ok_or(WarcReadError::Malformed(
        "recorded range decoded to no record",
    ))?;
    if reader.next_record()?.is_some() {
        return Err(WarcReadError::Malformed(
            "recorded range decoded to more than one record",
        ));
    }
    Ok(record)
}

/// Decode the record an [`IndexEntry`] points at.
pub fn read_index_entry(path: &Path, entry: &IndexEntry) -> Result<ReadRecord, WarcReadError> {
    read_record_at(path, entry.offset, entry.length)
}

/// Decode the record a [`RecordPlacement`] points at.
pub fn read_placed_record(
    path: &Path,
    placement: &RecordPlacement,
) -> Result<ReadRecord, WarcReadError> {
    read_record_at(path, placement.offset, placement.length)
}

/// The `WARC-Record-ID` header of a parsed record.
pub fn record_id_of(record: &ReadRecord) -> Option<&str> {
    record
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("WARC-Record-ID"))
        .map(|(_, v)| v.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::warc::{WarcMeta, WarcRecord, WarcWriter};

    fn resp(body: &[u8]) -> crate::fetch::FetchResponse {
        crate::fetch::FetchResponse {
            status: 200,
            headers: vec![("content-type".into(), "text/plain".into())],
            body: body.to_vec(),
        }
    }

    /// Seek to a recorded offset, decode exactly one gzip member, and assert
    /// it round-trips to the same record the writer made.
    #[test]
    fn seeks_to_a_recorded_offset_and_decodes_exactly_one_member() {
        let dir = std::env::temp_dir().join(format!("warc-random-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("random.warc.gz");
        let meta = WarcMeta::new();
        let first = resp(b"first record payload");
        let second = resp(b"second record payload, different length on purpose");
        let third = resp(b"third");
        let mut w = WarcWriter::new_gz(&path).unwrap();
        let uris = ["http://a.onion/1", "http://a.onion/2", "http://a.onion/3"];
        let bodies = [&first, &second, &third];
        for (uri, r) in uris.iter().zip(bodies.iter()) {
            let rec = WarcRecord {
                response: r,
                target_uri: uri,
                meta: &meta,
            };
            let placed = w.write_response(&rec).unwrap();
            assert!(placed.offset > 0, "the warcinfo record precedes record 1");
            assert_eq!(placed.warc_type, "response");
            assert!(!placed.record_id.is_empty());
        }
        let summary = w.finish_with_trailer().unwrap();
        assert_eq!(summary.records_written, 3);

        let index = super::super::index::read_index(&super::super::index::index_path_for(&path))
            .expect("read index sidecar");
        let responses: Vec<&IndexEntry> =
            index.iter().filter(|e| e.warc_type == "response").collect();
        assert_eq!(responses.len(), 3);
        assert!(responses[1].offset > responses[0].offset);
        assert_ne!(
            responses[0].record_id, responses[1].record_id,
            "each record gets its own urn:uuid"
        );

        for ((entry, expected), uri) in responses.iter().zip(bodies.iter()).zip(uris.iter()) {
            let decoded = read_index_entry(&path, entry).expect("decode one member");
            assert_eq!(decoded.warc_type, "response");
            assert_eq!(decoded.body, expected.body, "body must round-trip");
            assert_eq!(&decoded.target_uri, uri);
            assert_eq!(record_id_of(&decoded), Some(entry.record_id.as_str()));
        }
    }

    /// A stale offset (one byte before a member starts) must fail loudly, not
    /// decode the wrong bytes as a record.
    #[test]
    fn stale_offset_is_rejected() {
        let dir = std::env::temp_dir().join(format!("warc-stale-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stale.warc.gz");
        let meta = WarcMeta::new();
        let response = resp(b"payload one");
        let response2 = resp(b"payload two");
        let mut w = WarcWriter::new_gz(&path).unwrap();
        for (uri, r) in [
            ("http://a.onion/1", &response),
            ("http://a.onion/2", &response2),
        ] {
            w.write_response(&WarcRecord {
                response: r,
                target_uri: uri,
                meta: &meta,
            })
            .unwrap();
        }
        w.finish_with_trailer().unwrap();
        let index =
            super::super::index::read_index(&super::super::index::index_path_for(&path)).unwrap();
        let last = index
            .iter()
            .rev()
            .find(|e| e.warc_type == "response")
            .unwrap();
        let shifted = IndexEntry {
            offset: last.offset + 1,
            ..last.clone()
        };
        assert!(
            read_index_entry(&path, &shifted).is_err(),
            "a one-byte-shifted offset must not decode to a record"
        );
    }

    /// Negation of the digest contract: flip one payload byte after writing
    /// and the recorded payload digest must no longer verify.
    #[test]
    fn corrupted_payload_breaks_digest_verification() {
        let dir = std::env::temp_dir().join(format!("warc-corrupt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("corrupt.warc.gz");
        let meta = WarcMeta::new();
        let response = resp(b"the original payload bytes");
        let mut w = WarcWriter::new_gz(&path).unwrap();
        let placed = w
            .write_response(&WarcRecord {
                response: &response,
                target_uri: "http://a.onion/x",
                meta: &meta,
            })
            .unwrap();
        w.finish_with_trailer().unwrap();
        let index =
            super::super::index::read_index(&super::super::index::index_path_for(&path)).unwrap();
        let response_entry = index.iter().find(|e| e.warc_type == "response").unwrap();

        let clean = read_index_entry(&path, response_entry).expect("clean read");
        assert_eq!(clean.body, response.body, "body round-trips");
        super::super::records::verify_payload_digest(&clean.headers, &clean.body)
            .expect("clean record verifies");
        // The default (HTTP-block) record's `body` is the payload, not the whole
        // block, so the block digest is checked through the version-aware method.
        clean
            .verify_block_digest()
            .expect("clean record block digest verifies");

        let mut tampered = clean.clone();
        tampered.body[0] ^= 0x20;
        assert!(
            super::super::records::verify_payload_digest(&tampered.headers, &tampered.body)
                .is_err(),
            "a single flipped payload bit must fail digest verification"
        );

        // The recorded placement must describe the same bytes we just read.
        assert_eq!(placed.record_id, response_entry.record_id);
        assert_eq!(placed.offset, response_entry.offset);
        assert_eq!(placed.length, response_entry.length);
        assert_eq!(
            placed.payload_digest.as_deref(),
            response_entry.payload_digest.as_deref()
        );
    }
}
