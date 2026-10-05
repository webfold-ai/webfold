//! Byte-offset index for a WARC file: the CDX sidecar (response records, the
//! 8-column shape webfold has always written) plus a full record index that
//! carries every record type, its `WARC-Record-ID` and its byte range.
//!
//! # Why two files
//!
//! The pre-2026-10 writer emitted `…\t0\t<body_len>` — offset hardcoded to
//! zero — so no consumer could seek anywhere in the file, and the
//! `urn:uuid` minted at write time appeared in no index at all, so a
//! citation could not name the record it came from. Fixing that by widening
//! the CDX line would have broken the 8-column contract existing consumers
//! (and this crate's own test) parse. Instead:
//!
//! * **CDX** keeps its exact 8 columns, but columns 7 and 8 are now the TRUE
//!   byte range of the record (for `.gz`, the compressed member's range, which
//!   is what a random-access reader seeks to).
//! * **`<file>.idx`** is a new sidecar listing EVERY record — warcinfo,
//!   request, response and metadata — with its record id, byte range and
//!   digests, so a citation can point at any of them.
//!
//! # Random access
//!
//! Each record is one self-contained gzip member (see `WarcWriter` in
//! `mod.rs`), so `[offset, offset + length)` is exactly one decompressable
//! member — seek there and decode, with no scan of the preceding records.

use std::path::{Path, PathBuf};

/// Where one record physically lives, and what identifies it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordPlacement {
    /// `WARC-Type` (`warcinfo` / `request` / `response` / `metadata`).
    pub warc_type: String,
    /// The `WARC-Record-ID`, brackets included.
    pub record_id: String,
    /// Byte offset of the record (compressed member start for `.gz`).
    pub offset: u64,
    /// Byte length on disk — the compressed member's length for `.gz`.
    pub length: u64,
    /// `WARC-Block-Digest`, when emitted.
    pub block_digest: Option<String>,
    /// `WARC-Payload-Digest`, when emitted.
    pub payload_digest: Option<String>,
    /// `sha256:<BASE32>` over the record body.
    pub content_sha: Option<String>,
}

impl RecordPlacement {
    /// The identity tuple a caller quotes in a citation.
    pub fn citation(&self) -> (&str, u64, u64) {
        (self.record_id.as_str(), self.offset, self.length)
    }
}

/// One parsed line of the full record index (`<warc>.idx`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntry {
    pub warc_type: String,
    pub record_id: String,
    pub offset: u64,
    pub length: u64,
    pub concurrent_to: Vec<String>,
    pub block_digest: Option<String>,
    pub payload_digest: Option<String>,
}

impl From<&IndexEntry> for RecordPlacement {
    fn from(e: &IndexEntry) -> Self {
        Self {
            warc_type: e.warc_type.clone(),
            record_id: e.record_id.clone(),
            offset: e.offset,
            length: e.length,
            block_digest: e.block_digest.clone(),
            payload_digest: e.payload_digest.clone(),
            content_sha: None,
        }
    }
}

/// Path of the full record index sidecar for a WARC path.
/// `/x/foo.warc.gz` → `/x/foo.warc.gz.idx`.
pub fn index_path_for(warc_path: &Path) -> PathBuf {
    let mut s = warc_path.as_os_str().to_os_string();
    s.push(".idx");
    PathBuf::from(s)
}

/// Render one `<warc>.idx` line: 7 tab-separated columns, no header row.
/// Empty fields are written as `-` so the column count never varies (a
/// record with no digest is `-`, not a missing column).
pub(crate) fn index_line(p: &RecordPlacement, concurrent_to: &[String]) -> String {
    let field = |o: &Option<String>| o.clone().unwrap_or_else(|| "-".to_string());
    let conc = if concurrent_to.is_empty() {
        "-".to_string()
    } else {
        concurrent_to.join(",")
    };
    format!(
        "{warc_type}\t{record_id}\t{offset}\t{length}\t{conc}\t{block}\t{payload}",
        warc_type = p.warc_type,
        record_id = p.record_id,
        offset = p.offset,
        length = p.length,
        conc = conc,
        block = field(&p.block_digest),
        payload = field(&p.payload_digest),
    )
}

/// Parse every line of a `<warc>.idx` sidecar. Malformed lines are skipped
/// rather than fatal — a truncated tail must not make the readable prefix
/// unreadable.
pub fn read_index(index_path: &Path) -> std::io::Result<Vec<IndexEntry>> {
    let text = std::fs::read_to_string(index_path)?;
    Ok(parse_index(&text))
}

/// Parse index text. Split out from [`read_index`] so the format is testable
/// without touching the filesystem.
pub fn parse_index(text: &str) -> Vec<IndexEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 4 {
            continue;
        }
        let (Ok(offset), Ok(length)) = (cols[2].parse::<u64>(), cols[3].parse::<u64>()) else {
            continue;
        };
        let dash = |s: Option<&&str>| -> Option<String> {
            s.map(|v| (*v).to_string()).filter(|v| v != "-")
        };
        out.push(IndexEntry {
            warc_type: cols[0].to_string(),
            record_id: cols[1].to_string(),
            offset,
            length,
            concurrent_to: cols
                .get(4)
                .filter(|c| **c != "-")
                .map(|c| c.split(',').map(str::to_string).collect())
                .unwrap_or_default(),
            block_digest: dash(cols.get(5)),
            payload_digest: dash(cols.get(6)),
        });
    }
    out
}

/// One parsed CDX line — the response-record row, in webfold's existing
/// 8-column order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CdxEntry {
    /// Sort-friendly rewritten URI.
    pub surt: String,
    /// `YYYYMMDDhhmmss` capture timestamp.
    pub timestamp: String,
    /// The original URL as requested.
    pub url: String,
    pub mime: String,
    pub status: String,
    /// base64 SHA-256 of the response body (webfold's long-standing column).
    pub digest: String,
    /// TRUE byte offset of the record in the WARC file.
    pub offset: u64,
    /// TRUE byte length of the record (the compressed member, for `.gz`).
    pub length: u64,
}

/// Parse CDX text. Malformed rows are skipped, not fatal.
pub fn parse_cdx(text: &str) -> Vec<CdxEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 8 {
            continue;
        }
        let (Ok(offset), Ok(length)) = (cols[6].parse::<u64>(), cols[7].parse::<u64>()) else {
            continue;
        };
        out.push(CdxEntry {
            surt: cols[0].to_string(),
            timestamp: cols[1].to_string(),
            url: cols[2].to_string(),
            mime: cols[3].to_string(),
            status: cols[4].to_string(),
            digest: cols[5].to_string(),
            offset,
            length,
        });
    }
    out
}

/// Read the CDX sidecar for a WARC path.
pub fn read_cdx(cdx_path: &Path) -> std::io::Result<Vec<CdxEntry>> {
    Ok(parse_cdx(&std::fs::read_to_string(cdx_path)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placement() -> RecordPlacement {
        RecordPlacement {
            warc_type: "response".into(),
            record_id: "<urn:uuid:r1>".into(),
            offset: 1234,
            length: 56,
            block_digest: Some("sha256:AAA".into()),
            payload_digest: None,
            content_sha: Some("sha256:BBB".into()),
        }
    }

    #[test]
    fn index_line_round_trips_through_the_parser() {
        let line = index_line(&placement(), &["<urn:uuid:w1>".to_string()]);
        let parsed = parse_index(&line);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].warc_type, "response");
        assert_eq!(parsed[0].record_id, "<urn:uuid:r1>");
        assert_eq!(parsed[0].offset, 1234);
        assert_eq!(parsed[0].length, 56);
        assert_eq!(parsed[0].concurrent_to, vec!["<urn:uuid:w1>".to_string()]);
        assert_eq!(parsed[0].block_digest.as_deref(), Some("sha256:AAA"));
        assert_eq!(parsed[0].payload_digest, None, "`-` means absent");
    }

    #[test]
    fn index_parser_skips_malformed_lines_but_keeps_the_prefix() {
        let text = format!(
            "{}\ngarbage\n{}\nbad\toffset\tx\t1\t-\t-\n",
            index_line(&placement(), &[]),
            index_line(
                &RecordPlacement {
                    warc_type: "warcinfo".into(),
                    record_id: "<urn:uuid:w1>".into(),
                    offset: 0,
                    length: 90,
                    ..placement()
                },
                &[]
            )
        );
        let parsed = parse_index(&text);
        assert_eq!(parsed.len(), 2, "truncated tail must not poison the prefix");
        assert_eq!(parsed[1].warc_type, "warcinfo");
        assert_eq!(parsed[1].offset, 0);
    }

    #[test]
    fn cdx_parser_reads_every_column_including_real_offsets() {
        let line = "https://com,example,\thttps://example.com/\thttps://example.com/\ttext/html\t200\tSHA\t4096\t128";
        let parsed = parse_cdx(line);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].offset, 4096);
        assert_eq!(parsed[0].length, 128);
        assert_eq!(parsed[0].status, "200");
        assert_eq!(parsed[0].url, "https://example.com/");
    }

    #[test]
    fn citation_triple_is_the_identity_a_citation_quotes() {
        let placement = placement();
        let (id, offset, length) = placement.citation();
        assert_eq!(id, "<urn:uuid:r1>");
        assert_eq!((offset, length), (1234, 56));
    }

    #[test]
    fn index_path_appends_after_the_warc_extension() {
        assert_eq!(
            index_path_for(Path::new("/x/foo.warc.gz")),
            PathBuf::from("/x/foo.warc.gz.idx")
        );
    }
}
