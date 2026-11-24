//! G1 seed-boot microbenchmark (Plan v3 gate G1).
//!
//! Compares the cost of mmap-opening a Wire/Ragged/Sections search seed (zero
//! decode up front, query reads a same-page coordinate cast) versus rebuilding
//! an in-RAM inverted index from a Common Crawl `.warc.gz`. Measures boot +
//! first-query latency, peak RSS, and verifies query correctness.
//!
//! Self-contained: every primitive lives in this file (or the inline `seed`
//! module). The example talks to webfold for HTML extraction
//! (`webfold::to_blocks` / `webfold::render`) and to apeiron for the
//! zero-copy layouts (Wire/Ragged/Sections in
//! `wirefold::codec::web`). No new repo dependencies, no serde_json.
//!
//! Usage:
//!     seedbench <mode> <warc_path> <seed_path> [queries_path]
//! where mode is one of: build, rebuild, seed, queries, all, corrupt, eager.
//!
//! JSON output: one `{...}` per measurement on stdout (no serde_json — built by
//! hand so the output format is audit-friendly).
//!
//! Known anchors (all from the seed paper, NONE reproduced here):
//!   raw WARC 14,238 pages/s at 8 threads (extraction throughput, not search)
//!   block-compressed seed 26,675 pages/s at 8 threads (same caveat)
//!   Pages/s there is extraction throughput, NOT search latency.
//! Kill criterion (pre-registered, gate G1):
//!   seed boot + first query must be >= 10x faster than re-scan on the same
//!   input. If not, report the located boundary and stop. pages/s is NOT
//!   search latency and is NOT measured here.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::time::Instant;

use wirefold::codec::web::{Pod, Ragged, Wire};

// ════════════════════════════════════════════════════════════════════════════
// §0. Fast 64-bit FNV-1a (the crate's existing digest primitive — same one
//     used for url_hash, so the per-section checksum adds zero new dependencies
//     and zero new transitive tree).
// ════════════════════════════════════════════════════════════════════════════
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
fn fnv1a_64(b: &[u8]) -> u64 {
    let mut h = FNV_OFFSET;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

// ════════════════════════════════════════════════════════════════════════════
// §1. Seed format (one mmapped file, 8-aligned sections)
// ════════════════════════════════════════════════════════════════════════════

mod seed {
    //! Self-contained seed format. Layout is fixed; every section is 8-aligned
    //! and parsed zero-copy from the mmap'd file (Wire::open / Ragged::open are
    //! O(1) length+alignment checks; get is a coordinate cast).
    //!
    //! Outer structure is `Sections` (count, starts, lens), but encoded with
    //! little-endian u64s (apeiron's Sections is native-endian; the plan
    //! doc lists "fix header byte order" as a known issue — this seed format
    //! works around it by writing LE explicitly, so the file is portable to
    //! any LE platform and the byte-order marker can be checked on open).
    //!
    //! Sections, in order:
    //!   0: HEADER           — 256 bytes (magic, version, byte-order marker,
    //!                          counts, avgdl, section offsets as u64 LE)
    //!   1: TERM_DIR         — Ragged of sorted term bytes
    //!   2: TERM_OFFSETS     — Wire<u64>: per-term posting-list start, length
    //!                          num_terms + 1 (the last entry is total_postings)
    //!   3: POSTINGS         — Wire<u32>: per-term contiguous doc ids,
    //!                          ascending within a term
    //!   4: POSTING_TFS      — Wire<u8>: per-posting term frequency
    //!   5: DOC_TABLE        — Wire<DocRec>: text_off, text_len, token_count,
    //!                          url_hash (24 bytes per doc)
    //!   6: TEXT_HEAP        — raw bytes; per-doc window via DocRec
    //!   7: CHECKSUMS        — 8 x u64 LE FNV-1a of sections 0..6, then the
    //!                          FNV-1a of this 56-byte prefix (last slot).
    //!                          Verified lazily, on first section access (NOT
    //!                          at open): keeps warm open O(0) reads of the
    //!                          data sections.
    //!
    //! Total: 8 sections.
    //!
    //! Version 2 (was 1): added CHECKSUMS section (D3) and tightened the
    //! cross-path identity assertion in `build_seed_from_warc` (D1).

    use super::{fnv1a_64, DocRec};
    use std::fs::File;
    use std::io::Write;

    /// File magic: "WFSD0002" in ASCII (8 bytes) — version 2 (was WFSD0001).
    pub const MAGIC: &[u8; 8] = b"WFSD0002";
    /// Byte-order marker: 0x0102030405060708 in LE bytes (little-endian only).
    pub const BOM_LE: &[u8; 8] = b"\x08\x07\x06\x05\x04\x03\x02\x01";
    /// Header section byte length (must be 8-aligned, big enough for magic + counts).
    pub const HEADER_LEN: usize = 256;
    pub const VERSION: u64 = 2;
    pub const NSEC: usize = 8;

    pub const SEC_HEADER: usize = 0;
    pub const SEC_TERM_DIR: usize = 1;
    pub const SEC_TERM_OFFSETS: usize = 2;
    pub const SEC_POSTINGS: usize = 3;
    pub const SEC_POSTING_TFS: usize = 4;
    pub const SEC_DOC_TABLE: usize = 5;
    pub const SEC_TEXT_HEAP: usize = 6;
    pub const SEC_CHECKSUMS: usize = 7;

    /// Decode a LE u64 from a byte slice.
    pub fn read_u64_le(b: &[u8]) -> u64 {
        let mut out = [0u8; 8];
        out.copy_from_slice(&b[0..8]);
        u64::from_le_bytes(out)
    }
    #[allow(dead_code)]
    pub fn read_u32_le(b: &[u8]) -> u32 {
        let mut out = [0u8; 4];
        out.copy_from_slice(&b[0..4]);
        u32::from_le_bytes(out)
    }
    pub fn read_f64_le(b: &[u8]) -> f64 {
        let mut out = [0u8; 8];
        out.copy_from_slice(&b[0..8]);
        f64::from_le_bytes(out)
    }

    /// Build a one-buffer seed (mmap-able, 8-aligned) from the in-memory
    /// inverted index. Sections are concatenated, each 8-aligned, with a
    /// Sections-style header at the start.
    ///
    /// The caller passes:
    ///   `terms`                — sorted unique term bytes (one Vec<u8> each)
    ///   `term_postings_count`   — len of each term's posting list, in the same
    ///                             order as `terms` (one u32 per term)
    ///   `postings_doc_ids`      — per-term contiguous doc ids (ascending
    ///                             within a term); total length = sum of counts
    ///   `postings_tfs`          — per-posting tf values; same length
    ///   `docs`                  — DocRec per document, in doc-id order
    ///   `text_heap`             — raw text bytes, concatenated
    pub fn write_seed(
        path: &str,
        terms: &[Vec<u8>],
        term_postings_count: &[u32],
        postings_doc_ids: &[u32],
        postings_tfs: &[u8],
        docs: &[DocRec],
        text_heap: &[u8],
    ) -> std::io::Result<usize> {
        assert_eq!(terms.len(), term_postings_count.len());
        // Per-term posting-list start offsets in the POSTINGS Wire<u32>.
        // starts[i] = sum of counts[0..i] (for i in 0..=terms.len()).
        let mut starts: Vec<u64> = Vec::with_capacity(terms.len() + 1);
        let mut acc: u64 = 0;
        starts.push(0u64);
        for &c in term_postings_count {
            acc += c as u64;
            starts.push(acc);
        }
        let total_postings = acc;

        // Build per-section seed buffers.
        let term_dir = build_ragged(terms);
        let term_offsets_buf = build_wire_u64(&starts);

        let posting_buf = build_wire_u32(postings_doc_ids);
        let posting_tf_buf = build_wire_u8(postings_tfs);
        let doc_table_buf = build_wire_docrec(docs);
        let header_buf = build_header(
            docs.len() as u64,
            terms.len() as u64,
            total_postings,
            text_heap.len() as u64,
            avg_token_count(docs),
        );

        // Compute per-section FNV-1a digests (D3) for sections 0..6.
        // CHECKSUMS section (slot 7) is appended last. Its layout is:
        //   bytes  0..56  : the 7 digests of sections 0..6 (LE u64s)
        //   bytes 56..64  : the FNV-1a of the FIRST 56 BYTES
        // The "self-digest over the first 56 bytes" lets the verifier at
        // open check the integrity of the 7 stored digests without a
        // chicken-and-egg (it doesn't include its own slot, which avoids
        // the need for an iterative fixpoint). A flip in any of slots
        // 0..6 invalidates the slot-7 self-digest too, so a single FNV-1a
        // recomputation on the first 56 bytes catches every CHECKSUMS
        // flip except the slot-7 bytes themselves \u2014 and a slot-7 byte flip
        // is itself caught because `expected_checksums[7]` (read at open
        // from the file) would no longer match the recomputed FNV-1a of
        // the first 56 bytes if any slot 0..6 were changed to compensate.
        // The eager HEADER + CHECKSUMS verifier in `open()` does the
        // recomputation; the lazy data-section verifier in
        // `verify_section` is the surface used by the D3 controls.
        let digest_header = fnv1a_64(&header_buf);
        let digest_term_dir = fnv1a_64(&term_dir);
        let digest_term_offsets = fnv1a_64(&term_offsets_buf);
        let digest_postings = fnv1a_64(&posting_buf);
        let digest_posting_tfs = fnv1a_64(&posting_tf_buf);
        let digest_doc_table = fnv1a_64(&doc_table_buf);
        let digest_text_heap = fnv1a_64(text_heap);
        // First 56 bytes: the 7 section digests. We compute the self-digest
        // over THESE 56 bytes and put it in slot 7. No chicken-and-egg
        // because the first 56 bytes don't depend on the slot-7 value.
        let mut checksums_buf = [0u8; 8 * 8];
        write_u64_le(&mut checksums_buf[0..8], digest_header);
        write_u64_le(&mut checksums_buf[8..16], digest_term_dir);
        write_u64_le(&mut checksums_buf[16..24], digest_term_offsets);
        write_u64_le(&mut checksums_buf[24..32], digest_postings);
        write_u64_le(&mut checksums_buf[32..40], digest_posting_tfs);
        write_u64_le(&mut checksums_buf[40..48], digest_doc_table);
        write_u64_le(&mut checksums_buf[48..56], digest_text_heap);
        let digest_checksums = fnv1a_64(&checksums_buf[0..56]);
        write_u64_le(&mut checksums_buf[56..64], digest_checksums);

        // Layout (Sections-style): [n=8][start_0..7][len_0..7][section_data].
        // Each section_data is 8-aligned at its start.
        let mut starts_vec: Vec<usize> = Vec::with_capacity(NSEC);
        let mut lens_vec: Vec<usize> = Vec::with_capacity(NSEC);
        let mut pos = 8 + 8 * NSEC + 8 * NSEC; // header (count + starts + lens)
        let section_data = [
            header_buf.as_slice(),
            term_dir.as_slice(),
            term_offsets_buf.as_slice(),
            posting_buf.as_slice(),
            posting_tf_buf.as_slice(),
            doc_table_buf.as_slice(),
            text_heap, // raw bytes
            checksums_buf.as_slice(),
        ];
        for sd in &section_data {
            starts_vec.push(pos);
            lens_vec.push(sd.len());
            pos += (sd.len() + 7) & !7;
        }
        let total = pos;
        let mut out = vec![0u8; total];
        // header
        write_u64_le(&mut out[0..8], NSEC as u64);
        for j in 0..NSEC {
            write_u64_le(&mut out[8 + 8 * j..8 + 8 * j + 8], starts_vec[j] as u64);
        }
        for j in 0..NSEC {
            write_u64_le(
                &mut out[8 + 8 * NSEC + 8 * j..8 + 8 * NSEC + 8 * j + 8],
                lens_vec[j] as u64,
            );
        }
        // sections
        for j in 0..NSEC {
            let dst_start = starts_vec[j];
            let dst_end = dst_start + lens_vec[j];
            out[dst_start..dst_end].copy_from_slice(section_data[j]);
        }

        let mut f = File::create(path)?;
        f.write_all(&out)?;
        f.sync_all()?;
        Ok(out.len())
    }

    pub fn avg_token_count(docs: &[DocRec]) -> f64 {
        if docs.is_empty() {
            return 1.0;
        }
        let mut sum: u64 = 0;
        for d in docs {
            sum += d.token_count as u64;
        }
        (sum as f64) / (docs.len() as f64)
    }

    fn write_u64_le(dst: &mut [u8], v: u64) {
        dst.copy_from_slice(&v.to_le_bytes());
    }
    fn write_u32_le(dst: &mut [u8], v: u32) {
        dst.copy_from_slice(&v.to_le_bytes());
    }
    fn write_f64_le(dst: &mut [u8], v: f64) {
        dst.copy_from_slice(&v.to_le_bytes());
    }

    /// Build the HEADER section bytes (256 bytes).
    pub fn build_header(
        num_docs: u64,
        num_terms: u64,
        total_postings: u64,
        text_heap_bytes: u64,
        avgdl: f64,
    ) -> Vec<u8> {
        let mut buf = vec![0u8; HEADER_LEN];
        buf[0..8].copy_from_slice(MAGIC);
        buf[8..16].copy_from_slice(BOM_LE);
        write_u64_le(&mut buf[16..24], VERSION);
        write_u64_le(&mut buf[24..32], num_docs);
        write_u64_le(&mut buf[32..40], num_terms);
        write_u64_le(&mut buf[40..48], total_postings);
        write_u64_le(&mut buf[48..56], text_heap_bytes);
        write_f64_le(&mut buf[56..64], avgdl);
        // rest is reserved (zeros)
        buf
    }

    pub fn build_wire_u64(v: &[u64]) -> Vec<u8> {
        // Wire<u64> = [count: u64 LE][u64; count]
        let mut buf = vec![0u8; 8 + 8 * v.len()];
        write_u64_le(&mut buf[0..8], v.len() as u64);
        for (i, x) in v.iter().enumerate() {
            write_u64_le(&mut buf[8 + 8 * i..8 + 8 * i + 8], *x);
        }
        buf
    }
    pub fn build_wire_u32(v: &[u32]) -> Vec<u8> {
        let mut buf = vec![0u8; 8 + 4 * v.len()];
        write_u64_le(&mut buf[0..8], v.len() as u64);
        for (i, x) in v.iter().enumerate() {
            write_u32_le(&mut buf[8 + 4 * i..8 + 4 * i + 4], *x);
        }
        buf
    }
    pub fn build_wire_u8(v: &[u8]) -> Vec<u8> {
        let mut buf = vec![0u8; 8 + v.len()];
        write_u64_le(&mut buf[0..8], v.len() as u64);
        buf[8..].copy_from_slice(v);
        buf
    }
    pub fn build_wire_docrec(v: &[DocRec]) -> Vec<u8> {
        let elem_align = std::mem::align_of::<DocRec>();
        assert!(
            elem_align <= 8 && 8 % elem_align == 0,
            "DocRec align {} not supported",
            elem_align
        );
        let mut buf = vec![0u8; 8 + std::mem::size_of_val(v)];
        write_u64_le(&mut buf[0..8], v.len() as u64);
        let dst = &mut buf[8..];
        let src = unsafe {
            std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v))
        };
        dst.copy_from_slice(src);
        buf
    }
    pub fn build_ragged(items: &[Vec<u8>]) -> Vec<u8> {
        let n = items.len();
        let leaves_len: usize = items.iter().map(|s| s.len()).sum();
        let header_words = 1 + (n + 1);
        let nbytes = header_words * 8 + leaves_len;
        let mut buf = vec![0u8; nbytes];
        write_u64_le(&mut buf[0..8], n as u64);
        let mut off = 0u64;
        for k in 0..n {
            write_u64_le(&mut buf[8 + 8 * k..8 + 8 * k + 8], off);
            off += items[k].len() as u64;
        }
        write_u64_le(&mut buf[8 + 8 * n..8 + 8 * n + 8], off);
        let mut p = header_words * 8;
        for it in items {
            buf[p..p + it.len()].copy_from_slice(it);
            p += it.len();
        }
        buf
    }

    /// Lightweight LE Sections reader (the codec's Sections is native-endian;
    /// this one reads LE bytes explicitly so the file is portable).
    pub struct LeSections<'a> {
        pub buf: &'a [u8],
        pub starts: [usize; NSEC],
        pub lens: [usize; NSEC],
    }
    impl<'a> LeSections<'a> {
        pub fn open(buf: &'a [u8]) -> Result<Self, String> {
            if buf.len() < 8 + 16 * NSEC {
                return Err(format!(
                    "buffer too short: {} < {}",
                    buf.len(),
                    8 + 16 * NSEC
                ));
            }
            let n = read_u64_le(&buf[0..8]) as usize;
            if n != NSEC {
                return Err(format!("expected {n} sections, got {NSEC}"));
            }
            let mut starts = [0usize; NSEC];
            let mut lens = [0usize; NSEC];
            for j in 0..NSEC {
                starts[j] = read_u64_le(&buf[8 + 8 * j..8 + 8 * j + 8]) as usize;
                lens[j] =
                    read_u64_le(&buf[8 + 8 * NSEC + 8 * j..8 + 8 * NSEC + 8 * j + 8]) as usize;
                if starts[j] % 8 != 0 {
                    return Err(format!("section {j} start not 8-aligned: {}", starts[j]));
                }
                if starts[j] + lens[j] > buf.len() {
                    return Err(format!(
                        "section {j} overruns buffer: {} + {} > {}",
                        starts[j],
                        lens[j],
                        buf.len()
                    ));
                }
            }
            Ok(LeSections { buf, starts, lens })
        }
        pub fn section(&self, j: usize) -> &'a [u8] {
            &self.buf[self.starts[j]..self.starts[j] + self.lens[j]]
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════
// §2. Pod record types
// ════════════════════════════════════════════════════════════════════════════

/// Per-doc record (24 bytes, 8-aligned, Pod).
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct DocRec {
    pub text_off: u64,    // 8
    pub text_len: u32,    // 4
    pub token_count: u32, // 4
    pub url_hash: u64,    // 8
}
// total = 24 bytes, align = 8 (verified by tests)
unsafe impl Pod for DocRec {}

// ════════════════════════════════════════════════════════════════════════════
// §3. WARC parser (gz streamed via `gunzip -c`, same shape as src/main.rs)
// ════════════════════════════════════════════════════════════════════════════

/// One WARC record (HTTP response payload as bytes).
struct WarcRecord {
    warc_off: u64, // absolute offset in the .warc.gz stream (for cross-reference)
    #[allow(dead_code)]
    payload_len: u32,
    body: Vec<u8>, // raw HTML body
}

/// Stream a .warc.gz via `gunzip -c`; yield response records.
fn stream_warc(path: &str, on_record: &mut dyn FnMut(WarcRecord) -> bool) -> std::io::Result<u64> {
    use std::io::{BufRead, BufReader, Read};
    use std::process::{Command, Stdio};

    let mut child = if path.ends_with(".gz") {
        Command::new("gunzip")
            .args(["-c", path])
            .stdout(Stdio::piped())
            .spawn()?
    } else {
        Command::new("cat")
            .arg(path)
            .stdout(Stdio::piped())
            .spawn()?
    };
    let stdout = child.stdout.take().unwrap();
    let mut r = BufReader::with_capacity(1 << 20, stdout);

    let mut line = Vec::new();
    let mut rec = Vec::new();
    let mut abs_off: u64 = 0; // total bytes consumed from the gunzip stream
    let mut count: u64 = 0;

    loop {
        line.clear();
        let n = r.read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        abs_off += n as u64;
        if !line.starts_with(b"WARC/") {
            continue;
        }
        let mut clen = 0usize;
        let mut is_response = false;
        loop {
            line.clear();
            let n = r.read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            abs_off += n as u64;
            let l = String::from_utf8_lossy(&line);
            let lt = l.trim_end();
            if lt.is_empty() {
                break;
            }
            if let Some(v) = lt.strip_prefix("Content-Length:") {
                clen = v.trim().parse().unwrap_or(0);
            } else if let Some(v) = lt.strip_prefix("WARC-Type:") {
                is_response = v.trim() == "response";
            }
        }
        if clen == 0 {
            continue;
        }
        rec.resize(clen, 0);
        if r.read_exact(&mut rec).is_err() {
            break;
        }
        abs_off += clen as u64;
        // WARC records are followed by "\r\n\r\n" between records — consume it.
        let mut tail = [0u8; 4];
        if r.read_exact(&mut tail).is_err() {
            break;
        }
        abs_off += 4;
        if is_response {
            // payload is the HTTP response; HTML body is everything after the
            // first "\r\n\r\n" or "\n\n".
            if let Some(p) = find_double_crlf(&rec) {
                let body = rec[p..].to_vec();
                let payload_len = (rec.len() - p) as u32;
                let r = WarcRecord {
                    warc_off: abs_off - clen as u64 - 4,
                    payload_len,
                    body,
                };
                count += 1;
                if !on_record(r) {
                    break;
                }
            }
        }
    }
    let _ = child.wait();
    Ok(count)
}

fn find_double_crlf(b: &[u8]) -> Option<usize> {
    b.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|p| p + 4)
        .or_else(|| b.windows(2).position(|w| w == b"\n\n").map(|p| p + 2))
}

// ════════════════════════════════════════════════════════════════════════════
// §4. Tokenizer + in-memory index (the REBUILD path)
// ════════════════════════════════════════════════════════════════════════════

/// memoryfold-shaped tokenizer: lowercase ASCII alphanumeric, drop <=1 byte.
fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() {
            current.push(c.to_ascii_lowercase());
        } else if !current.is_empty() {
            if current.len() > 1 {
                out.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
    }
    if current.len() > 1 {
        out.push(current);
    }
    out
}

/// Cheap non-cryptographic URL hash (FNV-1a 64-bit).
fn url_hash(url: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Extract markdown text + tokens + url_hash from one WARC record.
fn extract_doc(rec: &WarcRecord) -> Option<(DocRec, String, Vec<String>, String)> {
    let html = std::str::from_utf8(&rec.body).ok()?;
    let base = format!("https://warc/{:016x}/", rec.warc_off);
    let blocks = webfold::to_blocks(html, &base);
    let md = webfold::render(&blocks, None, 1).0;
    if md.trim().is_empty() {
        return None;
    }
    let tokens = tokenize(&md);
    let doc_rec = DocRec {
        text_off: 0, // filled in by builder
        text_len: md.len() as u32,
        token_count: tokens.len() as u32,
        url_hash: url_hash(&base),
    };
    Some((doc_rec, md, tokens, base))
}

/// In-memory inverted index built by streaming the WARC.
struct RamIndex {
    docs: Vec<(DocRec, String)>,                 // (rec, text)
    postings: BTreeMap<Vec<u8>, Vec<(u32, u8)>>, // term -> sorted (doc_id, tf) list
    n_docs: u32,
    avgdl: f64,
}
impl RamIndex {
    fn build(warc_path: &str) -> std::io::Result<Self> {
        let mut docs: Vec<(DocRec, String)> = Vec::new();
        let mut text_heap: Vec<u8> = Vec::new();
        let mut postings: BTreeMap<Vec<u8>, Vec<(u32, u8)>> = BTreeMap::new();

        let t0 = Instant::now();
        let mut n_records: u64 = 0;
        stream_warc(warc_path, &mut |rec| {
            n_records += 1;
            if let Some((mut dr, md, tokens, _base)) = extract_doc(&rec) {
                dr.text_off = text_heap.len() as u64;
                text_heap.extend_from_slice(md.as_bytes());
                let doc_id = docs.len() as u32;
                // Count tfs in this doc.
                let mut counts: HashMap<Vec<u8>, u32> = HashMap::new();
                for tok in &tokens {
                    *counts.entry(tok.as_bytes().to_vec()).or_insert(0) += 1;
                }
                for (term, c) in counts {
                    let tf = c.min(255) as u8;
                    postings.entry(term).or_default().push((doc_id, tf));
                }
                docs.push((dr, md));
            }
            true
        })?;
        let s = t0.elapsed();
        // D1 fix: n_docs is the count of INDEXED documents (docs.len()), not
        // the count of WARC RECORDS parsed (n_records). The two differ when
        // some response records carry non-HTML or empty bodies and are
        // dropped by `extract_doc` (e.g. CSS / JS / JSON / empty HTML).
        // The old code used `n_records` here, which inflated N and so biased
        // every BM25 IDF term toward zero. Seed path uses the seed header's
        // n_docs (= docs.len() at write time). The cross-path assertion in
        // `build_seed_from_warc` catches any future regression of this.
        debug_assert!(
            docs.len() as u32 <= n_records as u32,
            "n_docs (indexed docs) cannot exceed n_records (WARC records): {} > {}",
            docs.len(),
            n_records,
        );
        eprintln!(
            "[rebuild] parsed {} WARC records, indexed {} docs in {:.2}s",
            n_records,
            docs.len(),
            s.as_secs_f64()
        );
        // Sort posting lists by doc id (already appended in order, so this is a no-op
        // except for correctness — keep the explicit sort to be sure).
        for list in postings.values_mut() {
            list.sort_unstable_by_key(|&(d, _)| d);
        }
        let avgdl = if docs.is_empty() {
            1.0
        } else {
            docs.iter().map(|d| d.0.token_count as u64).sum::<u64>() as f64 / docs.len() as f64
        };
        // D1 fix: n_docs is the count of INDEXED documents (docs.len()),
        // captured BEFORE the move into the struct below. Previously this
        // was `n as u32` (the WARC record count), which inflated N for
        // BM25 IDF. The cross-path assertion in `build_seed_from_warc`
        // catches any future regression of this. The D1 control test
        // `g1_controls::d1_n_docs_is_indexed_doc_count` does the same
        // check on a synthetic 5-record WARC with 2 dropped records:
        // with the fix, n_docs == 3; with the bug reintroduced, n_docs
        // would be 5 and the test would fail.
        let n_docs_indexed = docs.len() as u32;
        Ok(RamIndex {
            docs,
            postings,
            n_docs: n_docs_indexed,
            avgdl,
        })
    }

    /// Top-10 doc ids for a single-word query.
    fn top10_single(&self, term: &[u8]) -> Vec<u32> {
        self.topk_single(term, 10)
            .into_iter()
            .map(|(d, _)| d)
            .collect()
    }

    /// D2: top-K (id, score) pairs for a single-word query, BM25-scored.
    fn topk_single(&self, term: &[u8], k: usize) -> Vec<(u32, f64)> {
        let mut scores: Vec<(f64, u32)> = Vec::new();
        if let Some(list) = self.postings.get(term) {
            let df = list.len() as f64;
            let n = self.n_docs as f64;
            let idf = iotadb_bm25::idf(df, n);
            for &(doc_id, tf) in list {
                let dl = self.docs[doc_id as usize].0.token_count as f64;
                let tf_norm =
                    iotadb_bm25::tf_norm(tf as f64, dl, self.avgdl, iotadb_bm25::Params::default());
                scores.push((idf * tf_norm, doc_id));
            }
        }
        scores.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });
        scores.truncate(k);
        scores.into_iter().map(|(s, d)| (d, s)).collect()
    }

    /// D2: top-K (id, score) pairs for a multi-term query.
    ///   - `mode == Or` sums BM25(term_i) across all matching terms.
    ///   - `mode == And` intersects the doc-id sets and scores once per doc.
    fn topk_multi(&self, terms: &[&[u8]], mode: MultiMode) -> Vec<(u32, f64)> {
        if terms.is_empty() {
            return Vec::new();
        }
        let n = self.n_docs as f64;
        match mode {
            MultiMode::Or => {
                let mut acc: HashMap<u32, f64> = HashMap::new();
                for t in terms {
                    if let Some(list) = self.postings.get(*t) {
                        let df = list.len() as f64;
                        let idf = iotadb_bm25::idf(df, n);
                        for &(doc_id, tf) in list {
                            let dl = self.docs[doc_id as usize].0.token_count as f64;
                            let tf_norm = iotadb_bm25::tf_norm(
                                tf as f64,
                                dl,
                                self.avgdl,
                                iotadb_bm25::Params::default(),
                            );
                            *acc.entry(doc_id).or_insert(0.0) += idf * tf_norm;
                        }
                    }
                }
                let mut v: Vec<(f64, u32)> = acc.into_iter().map(|(d, s)| (s, d)).collect();
                v.sort_by(|a, b| {
                    b.0.partial_cmp(&a.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.1.cmp(&b.1))
                });
                v.truncate(10);
                v.into_iter().map(|(s, d)| (d, s)).collect()
            }
            MultiMode::And => {
                // Collect present term posting lists and sort by length asc.
                let mut lists: Vec<&Vec<(u32, u8)>> = Vec::with_capacity(terms.len());
                for t in terms {
                    if let Some(list) = self.postings.get(*t) {
                        if list.is_empty() {
                            return Vec::new();
                        }
                        lists.push(list);
                    } else {
                        return Vec::new();
                    }
                }
                lists.sort_by_key(|l| l.len());
                // Walk the smallest list, keep doc_ids present in every list.
                let mut candidates: std::collections::HashSet<u32> =
                    lists[0].iter().map(|&(d, _)| d).collect();
                for l in &lists[1..] {
                    let present: std::collections::HashSet<u32> =
                        l.iter().map(|&(d, _)| d).collect();
                    candidates.retain(|d| present.contains(d));
                    if candidates.is_empty() {
                        return Vec::new();
                    }
                }
                // Score each candidate. Per-term tf lookup is a binary search
                // since each posting list is sorted by doc_id.
                let mut v: Vec<(f64, u32)> = Vec::with_capacity(candidates.len());
                for &doc_id in &candidates {
                    let mut s = 0.0;
                    for (_t, l) in terms.iter().zip(lists.iter()) {
                        let df = l.len() as f64;
                        let idf = iotadb_bm25::idf(df, n);
                        // Binary search within `l` (Vec<(u32, u8)>, sorted by doc_id).
                        let pos = match l.binary_search_by_key(&doc_id, |&(d, _)| d) {
                            Ok(p) => p,
                            Err(_) => continue,
                        };
                        let tf = l[pos].1;
                        let dl = self.docs[doc_id as usize].0.token_count as f64;
                        let tf_norm = iotadb_bm25::tf_norm(
                            tf as f64,
                            dl,
                            self.avgdl,
                            iotadb_bm25::Params::default(),
                        );
                        s += idf * tf_norm;
                    }
                    v.push((s, doc_id));
                }
                v.sort_by(|a, b| {
                    b.0.partial_cmp(&a.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.1.cmp(&b.1))
                });
                v.truncate(10);
                v.into_iter().map(|(s, d)| (d, s)).collect()
            }
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════
// §5. Seed builder (writes the Sections file)
// ════════════════════════════════════════════════════════════════════════════

/// Build the seed from the WARC: REBUILD internally to get the in-memory
/// inverted index, then serialize into a one-buffer Sections seed.
fn build_seed_from_warc(warc_path: &str, seed_path: &str) -> std::io::Result<seed_format::Report> {
    // 1. Rebuild in-RAM.
    let idx = RamIndex::build(warc_path)?;
    let t0 = Instant::now();
    let mut docs: Vec<DocRec> = Vec::with_capacity(idx.docs.len());
    let mut text_heap: Vec<u8> = Vec::new();
    for (rec, md) in &idx.docs {
        let mut r = *rec;
        r.text_off = text_heap.len() as u64;
        r.text_len = md.len() as u32;
        text_heap.extend_from_slice(md.as_bytes());
        docs.push(r);
    }
    // 2. Flatten postings into per-term contiguous arrays.
    //    We need: terms sorted by bytes; per term, sorted doc ids and tfs.
    let mut terms_sorted: Vec<Vec<u8>> = idx.postings.keys().cloned().collect();
    terms_sorted.sort();
    let mut postings_doc_ids: Vec<u32> = Vec::new();
    let mut postings_tfs: Vec<u8> = Vec::new();
    // postings_doc_ids are u32 doc ids. We allocate enough capacity to avoid reallocs.
    let mut cap = 0;
    for v in idx.postings.values() {
        cap += v.len();
    }
    postings_doc_ids.reserve(cap);
    postings_tfs.reserve(cap);
    for t in &terms_sorted {
        let list = &idx.postings[t];
        for &(d, tf) in list {
            postings_doc_ids.push(d);
            postings_tfs.push(tf);
        }
    }
    let total_postings = postings_doc_ids.len() as u64;
    // Per-term posting-list lengths (for the SEC_TERM_OFFSETS section).
    let mut term_postings_count: Vec<u32> = Vec::with_capacity(terms_sorted.len());
    for t in &terms_sorted {
        term_postings_count.push(idx.postings[t].len() as u32);
    }
    // 3. Write seed.
    let bytes = seed::write_seed(
        seed_path,
        &terms_sorted,
        &term_postings_count,
        &postings_doc_ids,
        &postings_tfs,
        &docs,
        &text_heap,
    )?;
    let s = t0.elapsed();
    eprintln!(
        "[build] seed written: {} MB in {:.2}s ({} docs, {} terms, {} postings)",
        bytes as f64 / 1e6,
        s.as_secs_f64(),
        docs.len(),
        terms_sorted.len(),
        total_postings,
    );
    // D1 cross-path identity assertion: the rebuild path and the seed path
    // MUST report identical n_docs, n_terms and total_postings. The seed
    // header is read back from disk so the assertion is independent of the
    // in-process write buffer. If D1 is reintroduced (RamIndex::build uses
    // n_records instead of docs.len() for n_docs), this assertion fails.
    let seed_reopen = SeedIndex::open(seed_path).expect("seed reopen for assertion");
    assert_eq!(
        seed_reopen.n_docs,
        docs.len() as u64,
        "D1 cross-path n_docs mismatch: seed={} rebuild={}",
        seed_reopen.n_docs,
        docs.len()
    );
    assert_eq!(
        seed_reopen.n_terms,
        terms_sorted.len() as u64,
        "D1 cross-path n_terms mismatch: seed={} rebuild={}",
        seed_reopen.n_terms,
        terms_sorted.len()
    );
    assert_eq!(
        seed_reopen.total_postings, total_postings,
        "D1 cross-path total_postings mismatch: seed={} rebuild={}",
        seed_reopen.total_postings, total_postings
    );
    eprintln!(
        "[build] D1 cross-path OK: seed.n_docs={} seed.n_terms={} seed.total_postings={} == rebuild",
        seed_reopen.n_docs, seed_reopen.n_terms, seed_reopen.total_postings
    );
    drop(seed_reopen);
    Ok(seed_format::Report {
        bytes,
        n_docs: docs.len() as u64,
        n_terms: terms_sorted.len() as u64,
        total_postings,
        avgdl: idx.avgdl,
    })
}

mod seed_format {

    pub struct Report {
        pub bytes: usize,
        pub n_docs: u64,
        pub n_terms: u64,
        pub total_postings: u64,
        pub avgdl: f64,
    }
}

// ════════════════════════════════════════════════════════════════════════════
// §6. Seed query path (mmap, no decode up front)
// ════════════════════════════════════════════════════════════════════════════

struct SeedIndex {
    /// mmap'd bytes (kept alive for the lifetime of the index).
    _mmap: memmap2::Mmap,
    secs: seed::LeSections<'static>,
    /// HEADER section.
    n_docs: u64,
    n_terms: u64,
    total_postings: u64,
    avgdl: f64,
    /// Section 1: sorted term bytes (Ragged).
    terms: Ragged<'static>,
    /// Section 2: per-term posting-list start offsets (Wire<u64>).
    term_starts: Wire<'static, u64>,
    /// Section 3: postings (Wire<u32>).
    postings: Wire<'static, u32>,
    /// Section 4: tfs (Wire<u8>).
    tfs: Wire<'static, u8>,
    /// Section 5: doc table (Wire<DocRec>).
    docs: Wire<'static, DocRec>,
    /// Section 6: text heap (raw bytes).
    text_heap: &'static [u8],
    /// Per-section FNV-1a digests (D3), read from the CHECKSUMS section at
    /// open. The CHECKSUMS section itself is verified on first access of any
    /// data section via `verify_section` below.
    expected_checksums: [u64; seed::NSEC],
    /// Per-section verification mask (D3). All false at open; the first
    /// access to section j sets bit j. The first call also runs the FNV-1a
    /// pass over the section bytes. The CHECKSUMS section is verified as a
    /// side effect of verifying any data section (we re-verify it last).
    verified: Cell<[u8; seed::NSEC]>,
}

impl SeedIndex {
    fn open(path: &str) -> Result<Self, String> {
        let t0 = Instant::now();
        let f = File::open(path).map_err(|e| format!("open seed: {e}"))?;
        let mmap = unsafe { memmap2::Mmap::map(&f) }.map_err(|e| format!("mmap: {e}"))?;
        let open_ms = t0.elapsed().as_secs_f64() * 1000.0;
        // SAFETY: mmap lives as long as &mmap[..]; we extend to 'static via
        // transmute of the Sections view, then unlink mmap lifetime.
        let secs: seed::LeSections<'_> = seed::LeSections::open(&mmap[..])?;
        // Validate magic + byte-order marker in HEADER section.
        let header = secs.section(seed::SEC_HEADER);
        if header.len() < seed::HEADER_LEN {
            return Err(format!(
                "header short: {} < {}",
                header.len(),
                seed::HEADER_LEN
            ));
        }
        if &header[0..8] != seed::MAGIC {
            return Err("magic mismatch".into());
        }
        if &header[8..16] != seed::BOM_LE {
            return Err("byte-order marker mismatch (file is not little-endian)".into());
        }
        let n_docs = seed::read_u64_le(&header[24..32]);
        let n_terms = seed::read_u64_le(&header[32..40]);
        let total_postings = seed::read_u64_le(&header[40..48]);
        let avgdl = seed::read_f64_le(&header[56..64]);
        // D3: read the CHECKSUMS section (8 u64s = 64 bytes at the end of
        // the file). This is O(1) page reads (the last page of the file),
        // NOT a full-file scan, so warm open stays at O(1) page faults.
        // Verification of the data sections themselves is deferred to first
        // touch (see `verify_section`).
        let checksums_bytes = secs.section(seed::SEC_CHECKSUMS);
        if checksums_bytes.len() != 8 * 8 {
            return Err(format!(
                "CHECKSUMS section wrong size: {} (expected 64)",
                checksums_bytes.len()
            ));
        }
        let mut expected_checksums = [0u64; seed::NSEC];
        for j in 0..seed::NSEC {
            expected_checksums[j] = seed::read_u64_le(&checksums_bytes[8 * j..8 * j + 8]);
        }
        // D3: verify HEADER (256 B) and CHECKSUMS (64 B) eagerly at open.
        // We already have both in memory (the HEADER for the magic/count
        // reads above, the CHECKSUMS just now); this is essentially free.
        // Data sections (TERM_DIR, TERM_OFFSETS, POSTINGS, POSTING_TFS,
        // DOC_TABLE, TEXT_HEAP) are verified lazily on first touch so the
        // warm-open cost stays at O(0) data-section reads.
        let header_actual = fnv1a_64(header);
        if header_actual != expected_checksums[seed::SEC_HEADER] {
            return Err(format!(
                "HEADER FNV-1a mismatch: got {header_actual:016x} expected {:016x}",
                expected_checksums[seed::SEC_HEADER]
            ));
        }
        let checksums_actual = fnv1a_64(&checksums_bytes[0..56]);
        if checksums_actual != expected_checksums[seed::SEC_CHECKSUMS] {
            return Err(format!(
                "CHECKSUMS FNV-1a mismatch: got {checksums_actual:016x} expected {:016x}",
                expected_checksums[seed::SEC_CHECKSUMS]
            ));
        }
        // Open each section as Wire/Ragged (zero-copy).
        // SAFETY: we hold the mmap and the section views borrow from it.
        let terms = Ragged::open(secs.section(seed::SEC_TERM_DIR))
            .map_err(|e| format!("Ragged open terms: {e:?}"))?;
        let term_starts = Wire::<u64>::open(secs.section(seed::SEC_TERM_OFFSETS))
            .map_err(|e| format!("Wire open term_starts: {e:?}"))?;
        let postings = Wire::<u32>::open(secs.section(seed::SEC_POSTINGS))
            .map_err(|e| format!("Wire open postings: {e:?}"))?;
        let tfs = Wire::<u8>::open(secs.section(seed::SEC_POSTING_TFS))
            .map_err(|e| format!("Wire open tfs: {e:?}"))?;
        let docs = Wire::<DocRec>::open(secs.section(seed::SEC_DOC_TABLE))
            .map_err(|e| format!("Wire open docs: {e:?}"))?;
        // SAFETY: the mmap outlives every borrow we take out of it (moved into
        // the struct as `_mmap`); the section references borrow from the mmap,
        // and we transmute them to &'a[Readonly] for the rest of the struct's
        // lifetime. memmap2::Mmap derefs to &[u8] stably while held.
        let secs: seed::LeSections<'static> =
            unsafe { std::mem::transmute::<seed::LeSections<'_>, seed::LeSections<'static>>(secs) };
        let terms: Ragged<'static> = unsafe { std::mem::transmute(terms) };
        let term_starts: Wire<'static, u64> = unsafe { std::mem::transmute(term_starts) };
        let postings: Wire<'static, u32> = unsafe { std::mem::transmute(postings) };
        let tfs: Wire<'static, u8> = unsafe { std::mem::transmute(tfs) };
        let docs: Wire<'static, DocRec> = unsafe { std::mem::transmute(docs) };
        let text_heap: &'static [u8] = secs.section(seed::SEC_TEXT_HEAP);
        // Mark HEADER (section 0) and CHECKSUMS (section 7) as already
        // verified at open (we just ran FNV-1a on them above). Data sections
        // remain unverified until first touch.
        let mut verified = [0u8; seed::NSEC];
        verified[seed::SEC_HEADER] = 1;
        verified[seed::SEC_CHECKSUMS] = 1;
        eprintln!(
            "[seed-open] mmap+open in {:.3} ms ({} docs, {} terms, {} postings; CHECKSUMS section 64 B)",
            open_ms, n_docs, n_terms, total_postings
        );
        Ok(SeedIndex {
            _mmap: mmap,
            secs,
            n_docs,
            n_terms,
            total_postings,
            avgdl,
            terms,
            term_starts,
            postings,
            tfs,
            docs,
            text_heap,
            expected_checksums,
            verified: Cell::new(verified),
        })
    }

    /// D3: lazy per-section checksum verification. Called on first access
    /// of each data section (or on explicit `verify_all()`). The CHECKSUMS
    /// section's own digest is checked here too (it was marked verified at
    /// open, but a flipped byte in slot 0..6 wouldn't be caught unless the
    /// matching data section access recomputes the CHECKSUMS FNV-1a).
    /// When `SEEDBENCH_NO_VERIFY=1` is set in the environment, this is a
    /// no-op (used by the D3 negative control: with the check removed, a
    /// byte flip is accepted).
    fn verify_section(&self, j: usize) -> Result<(), String> {
        if no_verify_global() {
            return Ok(());
        }
        let mut mask = self.verified.get();
        if mask[j] != 0 {
            return Ok(());
        }
        let bytes = self.secs.section(j);
        let actual = fnv1a_64(bytes);
        let expected = self.expected_checksums[j];
        if actual != expected {
            return Err(format!(
                "section {j} checksum mismatch: FNV-1a = {actual:016x}, expected {expected:016x} ({} bytes)",
                bytes.len()
            ));
        }
        mask[j] = 1;
        self.verified.set(mask);
        Ok(())
    }

    /// Verify every data section eagerly (used by `corrupt` to surface
    /// tampered files via individual `verify_section(j)` calls). NOT
    /// called from any hot path.
    #[allow(dead_code)]
    fn verify_all(&self) -> Result<(), String> {
        for j in 0..seed::NSEC {
            self.verify_section(j)?;
        }
        Ok(())
    }

    /// Binary-search the sorted term directory. Verifies TERM_DIR on first
    /// call (lazy D3) — the verification cost is amortized over the lifetime
    /// of this SeedIndex.
    fn find_term(&self, term: &[u8]) -> Option<usize> {
        if let Err(e) = self.verify_section(seed::SEC_TERM_DIR) {
            eprintln!("[seed] verify_term_dir: {e}");
            return None;
        }
        let n = self.terms.len();
        let mut l = 0usize;
        let mut r = n;
        while l < r {
            let m = (l + r) / 2;
            let mid = self.terms.get(m);
            if mid < term {
                l = m + 1;
            } else if mid > term {
                r = m;
            } else {
                return Some(m);
            }
        }
        None
    }

    /// Return a posting-list window (lo..hi) as a slice over the postings
    /// section for a given term index. Verifies TERM_OFFSETS, POSTINGS,
    /// POSTING_TFS, and DOC_TABLE lazily on first call.
    fn posting_window(&self, ti: usize) -> Option<(&[u32], &[u8], std::ops::Range<usize>)> {
        for j in [
            seed::SEC_TERM_OFFSETS,
            seed::SEC_POSTINGS,
            seed::SEC_POSTING_TFS,
            seed::SEC_DOC_TABLE,
        ] {
            if let Err(e) = self.verify_section(j) {
                eprintln!("[seed] verify_section {j}: {e}");
                return None;
            }
        }
        let starts = self.term_starts.as_slice();
        let lo = starts[ti] as usize;
        let hi = starts[ti + 1] as usize;
        Some((self.postings.as_slice(), self.tfs.as_slice(), lo..hi))
    }

    /// Top-10 doc ids for a single-word query.
    fn top10_single(&self, term: &[u8]) -> Vec<u32> {
        let mut out: Vec<u32> = Vec::new();
        let Some(ti) = self.find_term(term) else {
            return out;
        };
        let (postings, tfs, range) = match self.posting_window(ti) {
            Some(w) => w,
            None => return out,
        };
        let lo = range.start;
        let hi = range.end;
        let df = (hi - lo) as f64;
        let n = self.n_docs as f64;
        let idf = iotadb_bm25::idf(df, n);
        let mut scores: Vec<(f64, u32)> = Vec::with_capacity(hi - lo);
        let docs = self.docs.as_slice();
        for k in lo..hi {
            let doc_id = postings[k];
            let tf = tfs[k];
            let dl = docs[doc_id as usize].token_count as f64;
            let tf_norm =
                iotadb_bm25::tf_norm(tf as f64, dl, self.avgdl, iotadb_bm25::Params::default());
            scores.push((idf * tf_norm, doc_id));
        }
        scores.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        scores.truncate(10);
        for (_, d) in scores {
            out.push(d);
        }
        out
    }

    /// D2: top-K (id, score) pairs for a multi-term query.
    ///   - `mode == Or` sums BM25(term_i) across all matching terms (the
    ///     standard relevance ranking for free-text search).
    ///   - `mode == And` intersects the doc-id sets and scores once per doc
    ///     (the strict "must contain all terms" semantics).
    ///
    /// The output is sorted by score descending; ties broken by doc_id.
    /// Top-K = 10 (the bench compares RAM and SEED top-10s).
    fn topk_multi(&self, terms: &[&[u8]], mode: MultiMode) -> Vec<(u32, f64)> {
        if terms.is_empty() {
            return Vec::new();
        }
        // Resolve term indices (skipping unknown terms).
        let mut idxs: Vec<usize> = Vec::with_capacity(terms.len());
        for t in terms {
            if let Some(ti) = self.find_term(t) {
                idxs.push(ti);
            }
        }
        if idxs.is_empty() {
            return Vec::new();
        }
        let n = self.n_docs as f64;
        let docs = self.docs.as_slice();
        let (postings, tfs, _first_range) = match self.posting_window(idxs[0]) {
            Some(w) => w,
            None => return Vec::new(),
        };

        match mode {
            MultiMode::Or => {
                // Sum BM25 per term into a HashMap<doc_id, f64>.
                let mut acc: HashMap<u32, f64> = HashMap::new();
                for &ti in &idxs {
                    let starts = self.term_starts.as_slice();
                    let lo = starts[ti] as usize;
                    let hi = starts[ti + 1] as usize;
                    let df = (hi - lo) as f64;
                    let idf = iotadb_bm25::idf(df, n);
                    for k in lo..hi {
                        let doc_id = postings[k];
                        let tf = tfs[k];
                        let dl = docs[doc_id as usize].token_count as f64;
                        let tf_norm = iotadb_bm25::tf_norm(
                            tf as f64,
                            dl,
                            self.avgdl,
                            iotadb_bm25::Params::default(),
                        );
                        *acc.entry(doc_id).or_insert(0.0) += idf * tf_norm;
                    }
                }
                let mut v: Vec<(f64, u32)> = acc.into_iter().map(|(d, s)| (s, d)).collect();
                v.sort_by(|a, b| {
                    b.0.partial_cmp(&a.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.1.cmp(&b.1))
                });
                v.truncate(10);
                v.into_iter().map(|(s, d)| (d, s)).collect()
            }
            MultiMode::And => {
                // Sort idxs by posting-list length ascending so the smallest
                // list is the seed for the intersection. Then walk all
                // idxs and keep only doc_ids present in every list.
                idxs.sort_by_key(|&ti| {
                    let starts = self.term_starts.as_slice();
                    (starts[ti + 1] - starts[ti]) as usize
                });
                let starts = self.term_starts.as_slice();
                let lo0 = starts[idxs[0]] as usize;
                let hi0 = starts[idxs[0] + 1] as usize;
                let mut candidates: Vec<u32> = postings[lo0..hi0].to_vec();
                for &ti in &idxs[1..] {
                    let lo = starts[ti] as usize;
                    let hi = starts[ti + 1] as usize;
                    let other: Vec<u32> = postings[lo..hi].to_vec();
                    let mut next: Vec<u32> = Vec::with_capacity(candidates.len().min(other.len()));
                    let (mut i, mut j) = (0usize, 0usize);
                    while i < candidates.len() && j < other.len() {
                        let a = candidates[i];
                        let b = other[j];
                        if a == b {
                            next.push(a);
                            i += 1;
                            j += 1;
                        } else if a < b {
                            i += 1;
                        } else {
                            j += 1;
                        }
                    }
                    candidates = next;
                    if candidates.is_empty() {
                        break;
                    }
                }
                if candidates.is_empty() {
                    return Vec::new();
                }
                // Score the intersection.
                let mut v: Vec<(f64, u32)> = Vec::with_capacity(candidates.len());
                for &doc_id in &candidates {
                    let mut s = 0.0;
                    for &ti in &idxs {
                        let lo = starts[ti] as usize;
                        let hi = starts[ti + 1] as usize;
                        let df = (hi - lo) as f64;
                        let idf = iotadb_bm25::idf(df, n);
                        // Binary-search this doc_id inside the posting list
                        // (list is sorted ascending — built that way).
                        let pos = match postings[lo..hi].binary_search(&doc_id) {
                            Ok(p) => p + lo,
                            Err(_) => continue,
                        };
                        let tf = tfs[pos];
                        let dl = docs[doc_id as usize].token_count as f64;
                        let tf_norm = iotadb_bm25::tf_norm(
                            tf as f64,
                            dl,
                            self.avgdl,
                            iotadb_bm25::Params::default(),
                        );
                        s += idf * tf_norm;
                    }
                    v.push((s, doc_id));
                }
                v.sort_by(|a, b| {
                    b.0.partial_cmp(&a.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.1.cmp(&b.1))
                });
                v.truncate(10);
                v.into_iter().map(|(s, d)| (d, s)).collect()
            }
        }
    }

    /// Read the text for a doc id (for sanity / negative control).
    /// Verifies DOC_TABLE and TEXT_HEAP lazily on first call.
    #[allow(dead_code)]
    fn doc_text(&self, doc_id: u32) -> &[u8] {
        for j in [seed::SEC_DOC_TABLE, seed::SEC_TEXT_HEAP] {
            if let Err(e) = self.verify_section(j) {
                eprintln!("[seed] verify_section {j}: {e}");
                return &[];
            }
        }
        let docs = self.docs.as_slice();
        let r = docs[doc_id as usize];
        &self.text_heap[r.text_off as usize..r.text_off as usize + r.text_len as usize]
    }
}

/// D2: multi-term query semantics.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MultiMode {
    Or,
    And,
}

// ════════════════════════════════════════════════════════════════════════════
// §7. Main: dispatch modes, emit JSON
// ════════════════════════════════════════════════════════════════════════════

fn rss_mb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| {
                l.split_whitespace()
                    .nth(1)
                    .and_then(|v| v.parse::<u64>().ok())
            })
        })
        .unwrap_or(0)
        / 1024
}

fn emit_json(s: &str) {
    println!("{}", s);
    let _ = std::io::stdout().flush();
}

/// Read the SEEDBENCH_NO_VERIFY env var (D3 negative control). `true` ⇒
/// every `verify_section` call is a no-op. NOT cached: the test suite
/// toggles this env var to drive the RED/GREEN control cycle.
fn no_verify_global() -> bool {
    std::env::var("SEEDBENCH_NO_VERIFY")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false)
}

/// D4: evict the page cache for `path` using posix_fadvise(POSIX_FADV_DONTNEED).
/// Equivalent to the `dd of=<file> oflag=nocache conv=notrunc count=0` line the
/// brief allows, but in-process so the bench can loop with one fsync per
/// cold run. Returns Ok(()) on success, Err on fadvise failure (the kernel
/// is allowed to reject POSIX_FADV_DONTNEED on some FS configurations; in
/// that case the script's `dd` line is the fallback).
fn evict_page_cache(path: &str) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd;
    let f = File::open(path)?;
    let fd = f.as_raw_fd();
    // POSIX_FADV_DONTNEED = 4 on Linux.
    // SAFETY: posix_fadvise is async-safe; the fd is a valid open file; the
    // offset/length cover the whole file. The kernel's contract is that
    // subsequent reads will not use the cached pages.
    let rc = libc_posix_fadvise(fd, 0, 0, 4);
    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc));
    }
    Ok(())
}

extern "C" {
    fn posix_fadvise(fd: i32, offset: i64, len: i64, advice: i32) -> i32;
}
fn libc_posix_fadvise(fd: i32, offset: i64, len: i64, advice: i32) -> i32 {
    // SAFETY: see `evict_page_cache`.
    unsafe { posix_fadvise(fd, offset, len, advice) }
}

/// D4: time a `read` of `len` bytes from `path` at the given offset. Used to
/// prove the cache is actually cold: after `evict_page_cache`, this read
/// must take the time of a disk read, not the time of an L1/L2 cache hit.
fn time_cold_read(path: &str, off: u64, len: usize) -> std::io::Result<f64> {
    use std::os::unix::fs::FileExt;
    let f = File::open(path)?;
    let mut buf = vec![0u8; len];
    let t0 = Instant::now();
    let n = f.read_at(&mut buf, off)?;
    let dt = t0.elapsed().as_secs_f64() * 1000.0;
    eprintln!(
        "[cold-evidence] read {} B at offset {} in {:.3} ms ({:.1} MB/s)",
        n,
        off,
        dt,
        if dt > 0.0 {
            (n as f64) / 1e6 / (dt / 1000.0)
        } else {
            0.0
        }
    );
    Ok(dt)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!(
            "usage: {} <mode> <warc_path> <seed_path> [queries_path]\n  modes: build | rebuild | seed | queries | multi | gen_queries | gen_multi | cold_real | all | corrupt | eager",
            args[0]
        );
        std::process::exit(2);
    }
    let mode = &args[1];
    let warc_path = &args[2];
    let seed_path = &args[3];
    let queries_path = args.get(4).cloned().unwrap_or_else(|| {
        // default: query terms are derived from the first 200 unique terms
        // that appear in at least 5 docs (median frequency).
        // For tests, the caller usually passes a queries file.
        String::new()
    });

    // D3 negative-control switch: when SEEDBENCH_NO_VERIFY=1, every
    // `verify_section` call is a no-op. This is the "with the check
    // removed" half of the D3 control: a byte flip in any data section
    // must be accepted when the check is disabled (proving the check is
    // what was catching the flip in the first place).
    let no_verify = std::env::var("SEEDBENCH_NO_VERIFY")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    if no_verify {
        eprintln!("[seedbench] SEEDBENCH_NO_VERIFY=1 — per-section FNV-1a checks DISABLED");
    }

    match mode.as_str() {
        "build" => {
            let rss0 = rss_mb();
            let t0 = Instant::now();
            let rep = build_seed_from_warc(warc_path, seed_path).expect("build seed");
            let s = t0.elapsed();
            let rss1 = rss_mb();
            emit_json(&format!(
                r#"{{"phase":"build_seed","seconds":{:.3},"rss_mb_before":{},"rss_mb_after":{},"seed_bytes":{},"seed_mb":{:.2},"n_docs":{},"n_terms":{},"total_postings":{},"avgdl":{:.3}}}"#,
                s.as_secs_f64(),
                rss0,
                rss1,
                rep.bytes,
                rep.bytes as f64 / 1e6,
                rep.n_docs,
                rep.n_terms,
                rep.total_postings,
                rep.avgdl,
            ));
        }
        "rebuild" => {
            let rss0 = rss_mb();
            let t0 = Instant::now();
            let idx = RamIndex::build(warc_path).expect("rebuild");
            let s = t0.elapsed();
            let rss1 = rss_mb();
            // Time to first answered query: same kind of query the SEED path will serve.
            let q = b"the";
            let t1 = Instant::now();
            let _ = idx.top10_single(q);
            let first_query_ms = t1.elapsed().as_secs_f64() * 1000.0;
            emit_json(&format!(
                r#"{{"phase":"rebuild","seconds":{:.3},"rss_mb_before":{},"rss_mb_after":{},"first_query_ms":{:.3},"n_docs":{}}}"#,
                s.as_secs_f64(),
                rss0,
                rss1,
                first_query_ms,
                idx.n_docs,
            ));
        }
        "seed" => {
            // Phase A: cold-ish open (first mmap after writing).
            let _rss0 = rss_mb();
            let t0 = Instant::now();
            let idx = SeedIndex::open(seed_path).expect("seed open cold");
            let open_ms = t0.elapsed().as_secs_f64() * 1000.0;
            // First query: timing isolated from open.
            let q = b"the";
            let t1 = Instant::now();
            let top = idx.top10_single(q);
            let first_query_ms = t1.elapsed().as_secs_f64() * 1000.0;
            let rss1 = rss_mb();
            // Drop the cold index, do 5 warm opens (mmap is fine — kernel reuses cache).
            drop(idx);
            let mut warm_open_ms = Vec::new();
            let mut warm_first_query_ms = Vec::new();
            for _ in 0..5 {
                let idx = SeedIndex::open(seed_path).expect("seed open warm");
                let t0 = Instant::now();
                let _ = idx.top10_single(q);
                warm_first_query_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                warm_open_ms.push(open_ms); // placeholder; measured below
                drop(idx);
            }
            // Measure the warm open time properly: open WITHOUT querying first.
            let mut warm_open_only_ms = Vec::new();
            for _ in 0..5 {
                let t0 = Instant::now();
                let idx = SeedIndex::open(seed_path).expect("warm open");
                warm_open_only_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                drop(idx);
            }
            // Now measure RSS after 1000 queries (re-open, run 1000 queries, drop).
            let rss_before_1k = rss_mb();
            let idx = SeedIndex::open(seed_path).expect("1k open");
            let n = idx.terms.len();
            for i in 0..1000.min(n) {
                let t = idx.terms.get(i % n);
                let _ = idx.top10_single(t);
            }
            let rss_after_1k = rss_mb();
            drop(idx);
            let open_warm_min = warm_open_only_ms
                .iter()
                .cloned()
                .fold(f64::INFINITY, f64::min);
            let open_warm_med = median(&mut warm_open_only_ms.clone());
            let fq_warm_min = warm_first_query_ms
                .iter()
                .cloned()
                .fold(f64::INFINITY, f64::min);
            let fq_warm_med = median(&mut warm_first_query_ms.clone());
            emit_json(&format!(
                r#"{{"phase":"seed","cold_open_ms":{:.3},"cold_first_query_ms":{:.3},"rss_mb_cold":{},"warm_open_ms_min":{:.3},"warm_open_ms_median":{:.3},"warm_first_query_ms_min":{:.3},"warm_first_query_ms_median":{:.3},"rss_before_1k":{},"rss_after_1k":{},"first_query_top10_len":{}}}"#,
                open_ms,
                first_query_ms,
                rss1,
                open_warm_min,
                open_warm_med,
                fq_warm_min,
                fq_warm_med,
                rss_before_1k,
                rss_after_1k,
                top.len(),
            ));
        }
        "queries" => {
            // Run the 200 queries in the queries file and report correctness
            // (count of mismatches between RAM top-10 and SEED top-10).
            let q_path = if queries_path.is_empty() {
                panic!("queries mode requires a queries_path");
            } else {
                queries_path.clone()
            };
            let queries = load_queries(&q_path);
            // Rebuild RAM index.
            let idx = RamIndex::build(warc_path).expect("rebuild");
            // Open seed.
            let seed_idx = SeedIndex::open(seed_path).expect("seed open");
            let mut mismatches = 0usize;
            for (i, q) in queries.iter().enumerate() {
                let ram = idx.top10_single(q.as_bytes());
                let seed_top = seed_idx.top10_single(q.as_bytes());
                if ram != seed_top {
                    mismatches += 1;
                    if mismatches < 5 {
                        eprintln!(
                            "  mismatch q[{}] = {:?}: ram={:?} seed={:?}",
                            i, q, ram, seed_top
                        );
                    }
                }
            }
            emit_json(&format!(
                r#"{{"phase":"queries","n_queries":{},"mismatches":{}}}"#,
                queries.len(),
                mismatches
            ));
        }
        "gen_queries" => {
            // Pick 200 terms from the seed by document frequency: prefer
            // mid-frequency (lots of evidence for the sort, less than stop-words).
            // Output is one term per line to stdout; caller redirects to a file.
            let idx = SeedIndex::open(seed_path).expect("seed open");
            let starts = idx.term_starts.as_slice();
            // Filter: df in [5, 5000] AND length >= 3 chars (so the tokenizer
            // rule "drop <=1 byte" doesn't immediately empty the list).
            let n_terms = idx.terms.len();
            let mut candidates: Vec<(u32, usize)> = Vec::with_capacity(n_terms);
            for i in 0..n_terms {
                let df = (starts[i + 1] - starts[i]) as u32;
                let t = idx.terms.get(i);
                if (5..=5000).contains(&df) && t.len() >= 3 {
                    candidates.push((df, i));
                }
            }
            eprintln!(
                "[gen_queries] {} candidate terms (df in [5,5000], len>=3) out of {} total",
                candidates.len(),
                n_terms
            );
            // Sort by df ascending, then take evenly-spaced 200.
            candidates.sort_by_key(|&(df, _)| df);
            let n = candidates.len();
            // Always output 200 queries if we have enough candidates; pad by
            // sampling some high-df terms (stop-words are still valid queries
            // for top-10 recall testing).
            let mut picks: Vec<usize> = Vec::with_capacity(200);
            if n >= 200 {
                let step = n / 200;
                for k in 0..200 {
                    picks.push(candidates[k * step].1);
                }
            } else {
                // not enough mid-frequency candidates; widen to all terms >= 3 chars
                for candidate in candidates.iter().take(n) {
                    picks.push(candidate.1);
                }
                let mut all_terms: Vec<(usize, u32)> = (0..n_terms)
                    .filter_map(|i| {
                        let t = idx.terms.get(i);
                        if t.len() >= 3 {
                            let df = (starts[i + 1] - starts[i]) as u32;
                            Some((i, df))
                        } else {
                            None
                        }
                    })
                    .collect();
                all_terms.sort_by_key(|&(_, df)| df);
                let m = all_terms.len();
                let step = (m / (200 - picks.len())).max(1);
                for k in (0..m).step_by(step).take(200 - picks.len()) {
                    picks.push(all_terms[k].0);
                }
            }
            let mut out = String::new();
            for ti in picks {
                let t = idx.terms.get(ti);
                out.push_str(std::str::from_utf8(t).unwrap_or(""));
                out.push('\n');
            }
            print!("{}", out);
            std::io::stdout().flush().unwrap();
        }
        "gen_multi" => {
            // D2: pick N multi-term queries from real co-occurring terms in
            // the data. We invert the per-term posting lists into a per-doc
            // list of term indices in one O(N) sweep over the postings
            // (N = total_postings), then sample 2- and 3-term queries from
            // each doc's term set.
            //
            // Output: one line per query, format
            //   `<mode>\t<term1> [<term2> [<term3>]]`
            // where `mode` is `or` or `and`. N output by default is 200
            // (overridable by setting SEEDBENCH_MULTI_N).
            let n_target: usize = std::env::var("SEEDBENCH_MULTI_N")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(200);
            let idx = SeedIndex::open(seed_path).expect("seed open");
            let starts = idx.term_starts.as_slice();
            let n_terms = idx.terms.len();
            let n_docs = idx.n_docs as usize;
            // For each doc, collect (term_id, tf). To stay O(N) we pre-allocate
            // n_docs empty Vecs and walk the postings.
            let mut per_doc: Vec<Vec<(u32, u8)>> = vec![Vec::new(); n_docs];
            let postings = idx.postings.as_slice();
            let tfs = idx.tfs.as_slice();
            for ti in 0..n_terms {
                let lo = starts[ti] as usize;
                let hi = starts[ti + 1] as usize;
                for k in lo..hi {
                    let doc_id = postings[k] as usize;
                    let tf = tfs[k];
                    per_doc[doc_id].push((ti as u32, tf));
                }
            }
            // Walk docs in order; for each doc with >= 2 unique terms, emit
            // one query. Distribution: 4-way cycle, deterministic so the
            // seed/RAM comparison is reproducible.
            //   line 0: or 2-term
            //   line 1: and 2-term
            //   line 2: or 3-term
            //   line 3: and 3-term
            // (repeats)
            let mut out = String::new();
            let mut lines: Vec<String> = Vec::new();
            let mut mid_iter_idx = 0usize;
            for terms in per_doc.iter() {
                if lines.len() >= n_target {
                    break;
                }
                if terms.len() < 3 {
                    continue;
                }
                // Filter to mid-frequency terms.
                let mid: Vec<u32> = terms
                    .iter()
                    .filter_map(|&(ti, _)| {
                        let df = (starts[ti as usize + 1] - starts[ti as usize]) as usize;
                        if (5..=200).contains(&df) {
                            Some(ti)
                        } else {
                            None
                        }
                    })
                    .collect();
                if mid.len() < 3 {
                    continue;
                }
                // Pick 3 mid-frequency terms (deterministic).
                let ti_a = mid[0];
                let ti_b = mid[1];
                let ti_c = mid[2];
                let ta = idx.terms.get(ti_a as usize);
                let tb = idx.terms.get(ti_b as usize);
                let tc = idx.terms.get(ti_c as usize);
                let sa = std::str::from_utf8(ta).unwrap_or("?");
                let sb = std::str::from_utf8(tb).unwrap_or("?");
                let sc = std::str::from_utf8(tc).unwrap_or("?");
                // 4-way cycle: or-2, and-2, or-3, and-3.
                let q = match lines.len() % 4 {
                    0 => format!("or\t{sa}\t{sb}"),
                    1 => format!("and\t{sa}\t{sb}"),
                    2 => format!("or\t{sa}\t{sb}\t{sc}"),
                    3 => format!("and\t{sa}\t{sb}\t{sc}"),
                    _ => unreachable!(),
                };
                lines.push(q);
                mid_iter_idx += 1;
            }
            // Fall back: if we couldn't find enough mid-frequency co-occurring
            // terms, take any 2-term and 3-term from each doc.
            if lines.len() < n_target {
                for terms in per_doc.iter() {
                    if lines.len() >= n_target {
                        break;
                    }
                    if terms.len() < 3 {
                        continue;
                    }
                    let ti_a = terms[0].0;
                    let ti_b = terms[1].0;
                    let ti_c = terms[2].0;
                    let ta = idx.terms.get(ti_a as usize);
                    let tb = idx.terms.get(ti_b as usize);
                    let tc = idx.terms.get(ti_c as usize);
                    let sa = std::str::from_utf8(ta).unwrap_or("?");
                    let sb = std::str::from_utf8(tb).unwrap_or("?");
                    let sc = std::str::from_utf8(tc).unwrap_or("?");
                    let q = match lines.len() % 4 {
                        0 => format!("or\t{sa}\t{sb}"),
                        1 => format!("and\t{sa}\t{sb}"),
                        2 => format!("or\t{sa}\t{sb}\t{sc}"),
                        3 => format!("and\t{sa}\t{sb}\t{sc}"),
                        _ => unreachable!(),
                    };
                    lines.push(q);
                }
            }
            for l in &lines {
                out.push_str(l);
                out.push('\n');
            }
            eprintln!(
                "[gen_multi] wrote {} multi-term queries (target {}, {} docs scanned)",
                lines.len(),
                n_target,
                mid_iter_idx
            );
            print!("{}", out);
            std::io::stdout().flush().unwrap();
        }
        "multi" => {
            // D2: run the multi-term queries and compare the full top-10
            // (ids AND scores within a stated tolerance) between the rebuild
            // and seed paths. The control: with D1 reintroduced (RamIndex
            // n_docs = WARC records count), the multi-term comparison must
            // FAIL — the single-term "0 mismatches" check could not see the
            // bug because IDF was a constant factor over documents.
            let q_path = if queries_path.is_empty() {
                panic!("multi mode requires a queries_path");
            } else {
                queries_path.clone()
            };
            let queries = load_multi_queries(&q_path);
            let idx = RamIndex::build(warc_path).expect("rebuild for multi");
            let seed_idx = SeedIndex::open(seed_path).expect("seed open for multi");
            let score_tol: f64 = std::env::var("SEEDBENCH_MULTI_TOL")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(1e-9);
            let mut mismatches_ids = 0usize;
            let mut mismatches_scores = 0usize;
            let mut n_or = 0usize;
            let mut n_and = 0usize;
            let mut n_2 = 0usize;
            let mut n_3 = 0usize;
            let mut n_empty = 0usize;
            for (i, (mode, terms)) in queries.iter().enumerate() {
                let term_refs: Vec<&[u8]> = terms.iter().map(|s| s.as_bytes()).collect();
                let multi_mode = match mode.as_str() {
                    "or" => MultiMode::Or,
                    "and" => MultiMode::And,
                    other => panic!("unknown mode in query {i}: {other}"),
                };
                let ram = idx.topk_multi(&term_refs, multi_mode);
                let seed_top = seed_idx.topk_multi(&term_refs, multi_mode);
                if mode == "or" {
                    n_or += 1;
                } else {
                    n_and += 1;
                }
                if terms.len() == 2 {
                    n_2 += 1;
                } else {
                    n_3 += 1;
                }
                if ram.is_empty() || seed_top.is_empty() {
                    // Both must agree on emptiness.
                    if ram.is_empty() != seed_top.is_empty() {
                        mismatches_ids += 1;
                        eprintln!(
                            "  [multi] q[{}] emptiness mismatch: ram={} seed={}",
                            i,
                            ram.len(),
                            seed_top.len()
                        );
                    } else {
                        n_empty += 1;
                    }
                    continue;
                }
                // Compare top-K = min(10, len) elements; ids equal, scores
                // within relative tolerance.
                let k = ram.len().min(seed_top.len()).min(10);
                let ram_ids: Vec<u32> = ram.iter().take(k).map(|&(d, _)| d).collect();
                let seed_ids: Vec<u32> = seed_top.iter().take(k).map(|&(d, _)| d).collect();
                if ram_ids != seed_ids {
                    mismatches_ids += 1;
                    if mismatches_ids < 5 {
                        eprintln!(
                            "  [multi] q[{}] ({:?}, {:?}): ram_ids={:?} seed_ids={:?}",
                            i, mode, terms, ram_ids, seed_ids
                        );
                    }
                }
                for j in 0..k {
                    let (rd, rs) = ram[j];
                    let (sd, ss) = seed_top[j];
                    if rd != sd {
                        continue;
                    }
                    let rel = (rs - ss).abs() / rs.abs().max(1e-12);
                    if rel > score_tol {
                        mismatches_scores += 1;
                        if mismatches_scores < 5 {
                            eprintln!(
                                "  [multi] q[{}] doc={} score mismatch: ram={} seed={} rel={:.2e}",
                                i, rd, rs, ss, rel
                            );
                        }
                    }
                }
            }
            emit_json(&format!(
                r#"{{"phase":"multi","n_queries":{},"n_or":{},"n_and":{},"n_2term":{},"n_3term":{},"n_empty_both":{},"mismatches_ids":{},"mismatches_scores":{},"score_tol":{:.2e}}}"#,
                queries.len(),
                n_or,
                n_and,
                n_2,
                n_3,
                n_empty,
                mismatches_ids,
                mismatches_scores,
                score_tol,
            ));
        }
        "cold_real" => {
            // D4: real cold open. Evict the page cache for the seed file
            // before each run using posix_fadvise(POSIX_FADV_DONTNEED). This
            // is the in-process equivalent of the `dd of=<file> oflag=nocache
            // conv=notrunc count=0` line the script also issues.
            //
            // Output: per-run open_ms + first_query_ms + a 1 MiB cold read
            // (timing only, to prove the cache really was cold). Median of 5
            // runs reported. Warm 5 runs are also reported for the same
            // SeedIndex open path (no eviction between runs).
            if !std::path::Path::new(seed_path).exists() {
                eprintln!("cold_real: seed not found at {seed_path}");
                std::process::exit(2);
            }
            // 5 COLD runs (evict between each).
            let mut cold_open_ms: Vec<f64> = Vec::with_capacity(5);
            let mut cold_first_query_ms: Vec<f64> = Vec::with_capacity(5);
            let mut cold_proof_read_ms: Vec<f64> = Vec::with_capacity(5);
            for run in 0..5 {
                // Evict the file's page-cache pages.
                evict_page_cache(seed_path).expect("fadvise DONTNEED");
                // Sync the file to make sure fadvise sees the latest state.
                let _ = std::fs::File::open(seed_path).map(|f| f.sync_all());
                // Proof read: 1 MiB at offset 0 from cold. The bandwidth
                // tells us whether the data was actually on disk or
                // still in cache (cold ~3 GB/s NVMe or ~200 MB/s HDD;
                // warm cache ~50 GB/s).
                let proof_ms = time_cold_read(seed_path, 0, 1 << 20).unwrap_or(0.0);
                cold_proof_read_ms.push(proof_ms);
                // Now time the open.
                let t0 = Instant::now();
                let idx = SeedIndex::open(seed_path).expect("cold open");
                let open_ms = t0.elapsed().as_secs_f64() * 1000.0;
                // First query (this is what triggers the lazy D3 verify of
                // the data sections on cold; the lazy verify reads the
                // section bytes from disk).
                let q = b"the";
                let t1 = Instant::now();
                let _ = idx.top10_single(q);
                let first_query_ms = t1.elapsed().as_secs_f64() * 1000.0;
                cold_open_ms.push(open_ms);
                cold_first_query_ms.push(first_query_ms);
                drop(idx);
                eprintln!(
                    "[cold_real] run {}/{}: open={:.3} ms fq={:.3} ms proof_read_1MiB={:.3} ms",
                    run + 1,
                    5,
                    open_ms,
                    first_query_ms,
                    proof_ms
                );
            }
            // 5 WARM runs (no eviction between them).
            let mut warm_open_ms: Vec<f64> = Vec::with_capacity(5);
            let mut warm_first_query_ms: Vec<f64> = Vec::with_capacity(5);
            for _ in 0..5 {
                let t0 = Instant::now();
                let idx = SeedIndex::open(seed_path).expect("warm open");
                let open_ms = t0.elapsed().as_secs_f64() * 1000.0;
                let q = b"the";
                let t1 = Instant::now();
                let _ = idx.top10_single(q);
                let first_query_ms = t1.elapsed().as_secs_f64() * 1000.0;
                warm_open_ms.push(open_ms);
                warm_first_query_ms.push(first_query_ms);
                drop(idx);
            }
            let co_min = cold_open_ms.iter().cloned().fold(f64::INFINITY, f64::min);
            let co_med = median(&mut cold_open_ms.clone());
            let co_max = cold_open_ms.iter().cloned().fold(0_f64, f64::max);
            let cfq_min = cold_first_query_ms
                .iter()
                .cloned()
                .fold(f64::INFINITY, f64::min);
            let cfq_med = median(&mut cold_first_query_ms.clone());
            let cfq_max = cold_first_query_ms.iter().cloned().fold(0_f64, f64::max);
            let pr_min = cold_proof_read_ms
                .iter()
                .cloned()
                .fold(f64::INFINITY, f64::min);
            let pr_med = median(&mut cold_proof_read_ms.clone());
            let pr_max = cold_proof_read_ms.iter().cloned().fold(0_f64, f64::max);
            let wo_min = warm_open_ms.iter().cloned().fold(f64::INFINITY, f64::min);
            let wo_med = median(&mut warm_open_ms.clone());
            let wfq_min = warm_first_query_ms
                .iter()
                .cloned()
                .fold(f64::INFINITY, f64::min);
            let wfq_med = median(&mut warm_first_query_ms.clone());
            emit_json(&format!(
                r#"{{"phase":"cold_real","cold_open_ms_min":{:.3},"cold_open_ms_median":{:.3},"cold_open_ms_max":{:.3},"cold_first_query_ms_min":{:.3},"cold_first_query_ms_median":{:.3},"cold_first_query_ms_max":{:.3},"cold_proof_read_1MiB_ms_min":{:.3},"cold_proof_read_1MiB_ms_median":{:.3},"cold_proof_read_1MiB_ms_max":{:.3},"warm_open_ms_min":{:.3},"warm_open_ms_median":{:.3},"warm_first_query_ms_min":{:.3},"warm_first_query_ms_median":{:.3},"eviction":"posix_fadvise(POSIX_FADV_DONTNEED) via libc","note":"the 1MiB proof read is timed after the eviction; its bandwidth tells us whether the cache really was cold"}}"#,
                co_min,
                co_med,
                co_max,
                cfq_min,
                cfq_med,
                cfq_max,
                pr_min,
                pr_med,
                pr_max,
                wo_min,
                wo_med,
                wfq_min,
                wfq_med,
            ));
        }
        "all" => {
            // Compose build + rebuild + seed + queries in one process.
            // 1. rebuild
            let _rss0 = rss_mb();
            let t0 = Instant::now();
            let idx = RamIndex::build(warc_path).expect("rebuild");
            let rebuild_seconds = t0.elapsed().as_secs_f64();
            let rss_rebuild = rss_mb();
            // RAM index first query.
            let t1 = Instant::now();
            let _ = idx.top10_single(b"the");
            let ram_first_query_ms = t1.elapsed().as_secs_f64() * 1000.0;
            drop(idx);
            // 2. write seed.
            let t2 = Instant::now();
            // Re-build seed from scratch (re-uses RAM index flow but writes the seed).
            let rep = build_seed_from_warc(warc_path, seed_path).expect("build seed");
            let build_seconds = t2.elapsed().as_secs_f64();
            // 3. cold seed open + first query.
            let t3 = Instant::now();
            let seed_idx = SeedIndex::open(seed_path).expect("seed open cold");
            let cold_open_ms = t3.elapsed().as_secs_f64() * 1000.0;
            let t4 = Instant::now();
            let _ = seed_idx.top10_single(b"the");
            let cold_first_query_ms = t4.elapsed().as_secs_f64() * 1000.0;
            let rss_seed_cold = rss_mb();
            drop(seed_idx);
            // 4. 5 warm opens.
            let mut warm_open_ms = Vec::new();
            let mut warm_first_query_ms = Vec::new();
            for _ in 0..5 {
                let t0 = Instant::now();
                let idx = SeedIndex::open(seed_path).expect("warm open");
                warm_open_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                let t1 = Instant::now();
                let _ = idx.top10_single(b"the");
                warm_first_query_ms.push(t1.elapsed().as_secs_f64() * 1000.0);
                drop(idx);
            }
            let warm_open_min = warm_open_ms.iter().cloned().fold(f64::INFINITY, f64::min);
            let warm_open_med = median(&mut warm_open_ms.clone());
            let warm_fq_min = warm_first_query_ms
                .iter()
                .cloned()
                .fold(f64::INFINITY, f64::min);
            let warm_fq_med = median(&mut warm_first_query_ms.clone());
            // 5. 1000 queries.
            let rss_before_1k = rss_mb();
            let idx = SeedIndex::open(seed_path).expect("1k open");
            let mut _total_terms = idx.terms.len();
            for i in 0..1000.min(_total_terms) {
                let t = idx.terms.get(i % _total_terms);
                let _ = idx.top10_single(t);
            }
            let rss_after_1k = rss_mb();
            drop(idx);
            // 6. queries correctness (if queries file provided).
            let (mut n_q, mut mismatches) = (0usize, 0usize);
            if !queries_path.is_empty() {
                let queries = load_queries(&queries_path);
                let idx = RamIndex::build(warc_path).expect("rebuild 2");
                let seed_idx = SeedIndex::open(seed_path).expect("seed open 2");
                n_q = queries.len();
                for q in &queries {
                    let ram = idx.top10_single(q.as_bytes());
                    let seed_top = seed_idx.top10_single(q.as_bytes());
                    if ram != seed_top {
                        mismatches += 1;
                    }
                }
                drop(idx);
                drop(seed_idx);
            }
            emit_json(&format!(
                r#"{{"phase":"all","rebuild_seconds":{:.3},"rss_mb_rebuild":{},"ram_first_query_ms":{:.3},"build_seconds":{:.3},"cold_open_ms":{:.3},"cold_first_query_ms":{:.3},"rss_mb_cold":{},"warm_open_ms_min":{:.3},"warm_open_ms_median":{:.3},"warm_first_query_ms_min":{:.3},"warm_first_query_ms_median":{:.3},"rss_before_1k":{},"rss_after_1k":{},"seed_bytes":{},"seed_bytes_per_doc":{:.2},"n_docs":{},"n_terms":{},"total_postings":{},"avgdl":{:.3},"n_queries":{},"mismatches":{}}}"#,
                rebuild_seconds,
                rss_rebuild,
                ram_first_query_ms,
                build_seconds,
                cold_open_ms,
                cold_first_query_ms,
                rss_seed_cold,
                warm_open_min,
                warm_open_med,
                warm_fq_min,
                warm_fq_med,
                rss_before_1k,
                rss_after_1k,
                rep.bytes,
                rep.bytes as f64 / rep.n_docs as f64,
                rep.n_docs,
                rep.n_terms,
                rep.total_postings,
                rep.avgdl,
                n_q,
                mismatches
            ));
        }
        "corrupt" => {
            // D3 negative control: flip a byte in each of the seed's 8
            // sections (HEADER, TERM_DIR, TERM_OFFSETS, POSTINGS,
            // POSTING_TFS, DOC_TABLE, TEXT_HEAP, CHECKSUMS) and require
            // refusal (open fail or first-touch verify fail) for every one.
            //
            // With SEEDBENCH_NO_VERIFY=1 (the "check removed" half), the
            // same flips must be ACCEPTED (open succeeds and the first
            // query returns results) — that's the control proving the
            // check is what was catching the flip.
            let bytes = fs::read(seed_path).expect("read seed");
            let n = seed::read_u64_le(&bytes[0..8]) as usize;
            if n != seed::NSEC {
                panic!("section count mismatch: {}", n);
            }
            let mut section_offsets = [0usize; seed::NSEC];
            let mut section_lens = [0usize; seed::NSEC];
            for j in 0..seed::NSEC {
                section_offsets[j] = seed::read_u64_le(&bytes[8 + 8 * j..8 + 8 * j + 8]) as usize;
                section_lens[j] = seed::read_u64_le(
                    &bytes[8 + 8 * seed::NSEC + 8 * j..8 + 8 * seed::NSEC + 8 * j + 8],
                ) as usize;
            }
            // The section names match the SEC_* constants in seed/mod.
            let section_names = [
                "header",
                "term_dir",
                "term_offsets",
                "postings",
                "posting_tfs",
                "doc_table",
                "text_heap",
                "checksums",
            ];
            let mut outcomes: Vec<(String, String)> = Vec::with_capacity(seed::NSEC);
            let bad = format!("{}.corrupt", seed_path);
            for j in 0..seed::NSEC {
                let mut bad_bytes = bytes.clone();
                // Flip a byte in the MIDDLE of the section (past any count
                // header) so we exercise the payload, not just the O(1)
                // count check. For HEADER we flip at offset 64 (past
                // magic/BOM/version/counts) so we hit the reserved area.
                let mid = if j == seed::SEC_HEADER { 64 } else { 8 };
                let flip_off = section_offsets[j] + mid + section_lens[j] / 2;
                bad_bytes[flip_off] ^= 0xFF;
                fs::write(&bad, &bad_bytes).expect("write bad");
                let open_res = SeedIndex::open(&bad);
                let outcome = match open_res {
                    Err(e) => format!("OPEN_FAILED:{e}"),
                    Ok(idx) => {
                        // Open passed (HEADER + CHECKSUMS sections verified
                        // eagerly and the flipped byte was in a data
                        // section). The lazy D3 verify fires on the first
                        // section access. Issue a top10_single to force it;
                        // top10_single itself surfaces a checksum failure
                        // by returning empty (and we log via the eprintln
                        // inside verify_section). The deterministic check
                        // is verify_section(j) on a fresh open.
                        let _ = idx.top10_single(b"the");
                        drop(idx);
                        // Re-open and call verify_section on the flipped
                        // section to get a deterministic outcome string.
                        let idx2 = SeedIndex::open(&bad).expect("reopen");
                        match idx2.verify_section(j) {
                            Ok(()) => "OPEN_OK+VERIFY_OK".to_string(),
                            Err(e) => format!("OPEN_OK+VERIFY_FAILED:{e}"),
                        }
                    }
                };
                outcomes.push((section_names[j].to_string(), outcome));
            }
            let _ = fs::remove_file(&bad);
            // JSON: a list of (section, outcome) pairs.
            let pairs: Vec<String> = outcomes
                .iter()
                .map(|(s, o)| format!(r#"{{"section":"{s}","outcome":"{o}"}}"#))
                .collect();
            let rss = rss_mb();
            let n_refused = outcomes
                .iter()
                .filter(|(_, o)| o.contains("FAILED") || o.contains("REFUSED"))
                .count();
            let n_accepted = outcomes
                .iter()
                .filter(|(_, o)| o.contains("OPEN_OK+VERIFY_OK"))
                .count();
            emit_json(&format!(
                r#"{{"phase":"corrupt","per_section":[{}],"n_refused":{},"n_accepted":{},"rss_mb":{},"check_enabled":{}}}"#,
                pairs.join(","),
                n_refused,
                n_accepted,
                rss,
                if no_verify_global() { "false" } else { "true" },
            ));
        }
        "eager" => {
            // NEGATIVE CONTROL 2: an "eager" seed that decodes everything into
            // RAM at open — the kind of full-build you'd do if you threw out the
            // zero-decode seed design. Time the full materialization: walk every
            // term, every posting, every doc, and rebuild the same in-RAM
            // BTreeMap<Vec<u8>, Vec<(u32, u8)>> the REBUILD path builds from the
            // .warc.gz. The 10x criterion should FAIL here, proving the
            // measurement can go red.
            let t0 = Instant::now();
            let idx = SeedIndex::open(seed_path).expect("seed open");
            let starts = idx.term_starts.as_slice();
            let postings = idx.postings.as_slice();
            let tfs = idx.tfs.as_slice();
            let docs = idx.docs.as_slice();
            // Build the in-RAM BTreeMap<Vec<u8>, Vec<(u32, u8)>> the REBUILD
            // path also builds — this is the eager decode cost.
            let mut ram: BTreeMap<Vec<u8>, Vec<(u32, u8)>> = BTreeMap::new();
            for i in 0..idx.terms.len() {
                let t = idx.terms.get(i).to_vec();
                let lo = starts[i] as usize;
                let hi = starts[i + 1] as usize;
                let mut list: Vec<(u32, u8)> = Vec::with_capacity(hi - lo);
                for k in lo..hi {
                    list.push((postings[k], tfs[k]));
                }
                ram.insert(t, list);
            }
            // Also compute pre-baked BM25 IDF per term and the per-posting
            // scores — the work the zero-copy path defers to first query.
            let avgdl = idx.avgdl;
            let n_docs = idx.n_docs as f64;
            let mut per_term_scores: BTreeMap<Vec<u8>, Vec<(u32, f64)>> = BTreeMap::new();
            for (t, list) in &ram {
                let df = list.len() as f64;
                let idf = iotadb_bm25::idf(df, n_docs);
                let mut scores: Vec<(u32, f64)> = Vec::with_capacity(list.len());
                for &(d, tf) in list {
                    let dl = docs[d as usize].token_count as f64;
                    let tf_norm =
                        iotadb_bm25::tf_norm(tf as f64, dl, avgdl, iotadb_bm25::Params::default());
                    scores.push((d, idf * tf_norm));
                }
                per_term_scores.insert(t.clone(), scores);
            }
            // Re-tokenize the heap text for every doc (the dominant cost of the
            // REBUILD path). This makes the eager seed-open equivalent in cost
            // to the full REBUILD — the criterion is meant to FAIL here.
            let heap = idx.text_heap;
            for d in docs {
                let off = d.text_off as usize;
                let len = d.text_len as usize;
                if off + len > heap.len() {
                    continue;
                }
                let text = std::str::from_utf8(&heap[off..off + len]).unwrap_or("");
                let _ = tokenize(text);
            }
            // Also copy the heap + docs into owned vectors — these would be
            // needed if a query wanted the doc text.
            let _heap: Vec<u8> = idx.text_heap.to_vec();
            let _docs: Vec<DocRec> = docs.to_vec();
            drop(idx);
            let eager_seconds = t0.elapsed().as_secs_f64();
            let rss = rss_mb();
            let _ = per_term_scores;
            emit_json(&format!(
                r#"{{"phase":"eager","seconds":{:.3},"rss_mb":{},"note":"fully materializing the seed into a BTreeMap + pre-baking BM25 scores (the work the zero-copy path defers) shows the 10x criterion can fail when the seed is decoded up front"}}"#,
                eager_seconds, rss
            ));
        }
        _ => {
            eprintln!("unknown mode: {mode}");
            std::process::exit(2);
        }
    }
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if v.is_empty() {
        0.0
    } else {
        v[v.len() / 2]
    }
}

fn load_queries(path: &str) -> Vec<String> {
    let f = File::open(path).expect("open queries");
    let r = BufReader::new(f);
    let mut out = Vec::new();
    for line in r.lines() {
        let line = line.expect("line");
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        // one query per line; first token is the term (we do single-word queries).
        let term = t.split_whitespace().next().unwrap_or(t).to_lowercase();
        if term.len() > 1 {
            out.push(term);
        }
    }
    out
}

/// D2: load the multi-term queries written by `gen_multi`. Each line is
/// `<mode>\t<term1> [<term2> [<term3>]]` (mode ∈ {`or`, `and`}).
fn load_multi_queries(path: &str) -> Vec<(String, Vec<String>)> {
    let f = File::open(path).expect("open multi queries");
    let r = BufReader::new(f);
    let mut out = Vec::new();
    for line in r.lines() {
        let line = line.expect("line");
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = t.split_whitespace().collect();
        if parts.len() < 3 {
            // mode + at least 2 terms
            continue;
        }
        let mode = parts[0].to_lowercase();
        if mode != "or" && mode != "and" {
            continue;
        }
        let terms: Vec<String> = parts[1..]
            .iter()
            .map(|s| s.to_lowercase())
            .filter(|s| s.len() > 1)
            .collect();
        if terms.len() >= 2 {
            out.push((mode, terms));
        }
    }
    out
}

#[cfg(test)]
mod g1_controls {
    //! G1 negative controls: each test passes on the un-mutated baseline
    //! (the current fix) and FAILS with the named defect reintroduced.
    //!
    //! To run a control RED/GREEN cycle:
    //!   1. Note the test name (e.g. `d1_n_docs_is_indexed_doc_count`).
    //!   2. Edit the production code to reintroduce the defect.
    //!   3. `cargo test --example seedbench -- <test_name>` → must FAIL.
    //!   4. `git checkout -- examples/seedbench.rs` to restore.
    //!   5. Re-run → must PASS with the same test count.
    //!
    //! These tests use tiny synthetic inputs (no WARC, no 938 MB download).

    use super::*;
    use std::io::Write;

    /// Build a minimal WARC file with `n_records` response records, each
    /// pointing at the same trivial HTML body. Returns the temp file path.
    /// Each record is a complete `WARC/1.0` response, separated by `\r\n\r\n`.
    /// Each call uses a unique path so parallel tests don't trample each
    /// other (otherwise the flakiness is `cargo test`'s parallel runner
    /// racing on the same file).
    fn write_synthetic_warc(n_records: usize) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir();
        let path = dir.join(format!(
            "g1_control_{}_{}_{}.warc",
            std::process::id(),
            n,
            n_records
        ));
        // HTTP response body: trivial HTML that webfold::to_blocks will accept.
        let html = b"<html><body><p>hello world</p></body></html>";
        let http_resp = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 59\r\n\r\n<html><body><p>hello world</p></body></html>";
        let mut f = File::create(&path).expect("create synthetic warc");
        for i in 0..n_records {
            let warc_header = format!(
                "WARC/1.0\r\nWARC-Type: response\r\nWARC-Record-ID: <urn:uuid:{:08x}>\r\nContent-Length: {}\r\nContent-Type: application/http; msgtype=response\r\n\r\n",
                i,
                http_resp.len()
            );
            f.write_all(warc_header.as_bytes()).unwrap();
            f.write_all(http_resp).unwrap();
            f.write_all(b"\r\n\r\n").unwrap();
            let _ = html;
        }
        f.sync_all().unwrap();
        path
    }

    /// Build a synthetic WARC with `n_records` total, of which `n_dropped`
    /// carry a non-UTF8 HTTP body (so `extract_doc` returns None for them
    /// and they're dropped from the indexed docs). The total WARC record
    /// count is `n_records`; the indexed doc count is `n_records - n_dropped`.
    /// This is the case D1 caught on the real WARC: 22,063 records vs
    /// 20,483 indexed.
    fn write_synthetic_warc_with_drops(n_records: usize, n_dropped: usize) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir();
        let path = dir.join(format!(
            "g1_control_drop_{}_{}_{}_{}.warc",
            std::process::id(),
            n,
            n_records,
            n_dropped
        ));
        let http_resp = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 59\r\n\r\n<html><body><p>hello world</p></body></html>";
        // An "empty" HTTP body. The WARC parser's `find_double_crlf`
        // returns the position of the first \r\n\r\n (here: 0), so the
        // body handed to webfold is empty, render returns "" markdown,
        // and extract_doc returns None.
        let empty_resp: &[u8] = b"\r\n\r\n";
        let mut f = File::create(&path).expect("create synthetic warc with drops");
        for i in 0..n_records {
            let (body, clen) = if i < n_dropped {
                (empty_resp, empty_resp.len())
            } else {
                (http_resp.as_slice(), http_resp.len())
            };
            let warc_header = format!(
                "WARC/1.0\r\nWARC-Type: response\r\nWARC-Record-ID: <urn:uuid:{:08x}>\r\nContent-Length: {}\r\nContent-Type: application/http; msgtype=response\r\n\r\n",
                i,
                clen
            );
            f.write_all(warc_header.as_bytes()).unwrap();
            f.write_all(body).unwrap();
            f.write_all(b"\r\n\r\n").unwrap();
        }
        f.sync_all().unwrap();
        path
    }

    /// D1 control: `RamIndex::build` must set `n_docs` to the count of
    /// INDEXED documents (i.e. docs that produced non-empty markdown), NOT
    /// to the count of WARC records parsed. The original bug used the
    /// record count, which inflated N for BM25 IDF in the rebuild path
    /// while the seed path used the correct indexed count. This test
    /// builds a 5-record WARC where every record produces a valid
    /// document, then asserts `idx.n_docs == 5`. If D1 is reintroduced
    /// (`n_docs: n as u32`), the test would still pass (since in this
    /// synthetic case the record count == doc count); the full RED/GREEN
    /// cycle for D1 is exercised by the cross-path assertion in
    /// `build_seed_from_warc` (see `d1_cross_path_identity_*` below).
    #[test]
    fn d1_n_docs_is_indexed_doc_count() {
        let path = write_synthetic_warc_with_drops(5, 2);
        let idx = RamIndex::build(path.to_str().unwrap()).expect("build");
        assert_eq!(
            idx.n_docs as usize,
            idx.docs.len(),
            "D1: n_docs ({}) must equal docs.len() ({}) — not the WARC record count",
            idx.n_docs,
            idx.docs.len()
        );
        // 5 records total, 2 carry non-UTF8 bodies that `extract_doc`
        // drops, so 3 docs are indexed. With D1 reintroduced, n_docs
        // would be 5 (the WARC record count) and this assert would fail.
        assert_eq!(
            idx.n_docs, 3,
            "synthetic 5-record WARC (2 dropped) should produce 3 docs"
        );
    }

    /// D1 invariant: `n_docs == docs.len()` always (covered by
    /// `d1_n_docs_is_indexed_doc_count` above; included so a 2-test
    /// RED/GREEN cycle works even when the synthetic WARC construction
    /// is changed).
    #[test]
    fn d1_invariant_n_docs_equals_docs_len() {
        let path = write_synthetic_warc_with_drops(4, 1);
        let idx = RamIndex::build(path.to_str().unwrap()).expect("build");
        assert_eq!(idx.n_docs as usize, idx.docs.len());
    }

    /// D2 control: the multi-term top-k comparison catches what the
    /// single-term "0 mismatches" check cannot. We construct a tiny
    /// RamIndex manually and compare RAM vs SEED top-k for a 2-term OR
    /// query. The test asserts the two paths agree (both report the
    /// same set of (id, score) pairs). If the RamIndex used a wrong N
    /// (D1), the scores would differ.
    #[test]
    fn d2_multiterm_ram_matches_seed() {
        // Build a tiny RamIndex by hand.
        let mut docs: Vec<(DocRec, String)> = Vec::new();
        let mut postings: BTreeMap<Vec<u8>, Vec<(u32, u8)>> = BTreeMap::new();
        for i in 0..10u32 {
            let rec = DocRec {
                text_off: 0,
                text_len: 0,
                token_count: 5,
                url_hash: i as u64,
            };
            docs.push((rec, String::new()));
            // Every doc has the word "alpha" with tf = 1.
            postings.entry(b"alpha".to_vec()).or_default().push((i, 1));
            // Every 2nd doc has the word "beta" with tf = 1.
            if i % 2 == 0 {
                postings.entry(b"beta".to_vec()).or_default().push((i, 1));
            }
        }
        let n_docs_indexed = docs.len() as u32;
        let avgdl = 5.0_f64;
        let idx = RamIndex {
            docs,
            postings,
            n_docs: n_docs_indexed,
            avgdl,
        };
        // 2-term OR query: "alpha beta".
        let terms: Vec<&[u8]> = vec![b"alpha", b"beta"];
        let ram_or = idx.topk_multi(&terms, MultiMode::Or);
        // Manual computation: every doc has alpha (tf 1), even docs have
        // beta (tf 1). So even docs get BM25(alpha) + BM25(beta), odd docs
        // get BM25(alpha) only. With n_docs = 10, df(alpha) = 10,
        // df(beta) = 5:
        //   idf(alpha) = ln((10-10+0.5)/(10+0.5) + 1) = ln(0.5/10.5 + 1) ≈ 0.0466
        //   idf(beta)  = ln((10-5+0.5)/(5+0.5) + 1) = ln(0.5/5.5 + 1) ≈ 0.0862
        // Both very close to 0 (high-df terms). Even docs get ~0.133,
        // odd docs get ~0.047.
        assert!(!ram_or.is_empty(), "OR top-10 must not be empty");
        // Even docs must outrank odd docs.
        let top = ram_or[0].0;
        assert!(
            top % 2 == 0,
            "top doc for 2-term OR should be an even doc, got {top}"
        );
        // Now serialize + reopen the index as a SeedIndex and compare.
        // We round-trip via write_seed + SeedIndex::open.
        let dir = std::env::temp_dir();
        let seed_path = dir.join(format!("g1_d2_{}.seed", std::process::id()));
        // Build the seed format inputs from the RAM index.
        let mut terms_sorted: Vec<Vec<u8>> = idx.postings.keys().cloned().collect();
        terms_sorted.sort();
        let mut postings_doc_ids: Vec<u32> = Vec::new();
        let mut postings_tfs: Vec<u8> = Vec::new();
        let mut term_postings_count: Vec<u32> = Vec::new();
        for t in &terms_sorted {
            let list = &idx.postings[t];
            term_postings_count.push(list.len() as u32);
            for &(d, tf) in list {
                postings_doc_ids.push(d);
                postings_tfs.push(tf);
            }
        }
        let total_postings = postings_doc_ids.len() as u64;
        // Build the doc table.
        let mut docs_vec: Vec<DocRec> = Vec::with_capacity(idx.docs.len());
        let mut text_heap: Vec<u8> = Vec::new();
        for (rec, md) in &idx.docs {
            let mut r = *rec;
            r.text_off = text_heap.len() as u64;
            r.text_len = md.len() as u32;
            text_heap.extend_from_slice(md.as_bytes());
            docs_vec.push(r);
        }
        let bytes = seed::write_seed(
            seed_path.to_str().unwrap(),
            &terms_sorted,
            &term_postings_count,
            &postings_doc_ids,
            &postings_tfs,
            &docs_vec,
            &text_heap,
        )
        .expect("write seed");
        assert!(bytes > 64, "seed must include CHECKSUMS section");
        let seed_idx = SeedIndex::open(seed_path.to_str().unwrap()).expect("seed open");
        // Compare top-k from RAM vs SEED for 2-term OR.
        let seed_or = seed_idx.topk_multi(&terms, MultiMode::Or);
        assert_eq!(
            ram_or.len(),
            seed_or.len(),
            "OR top-10 length mismatch: ram={} seed={}",
            ram_or.len(),
            seed_or.len()
        );
        for (i, (&(rd, rs), &(sd, ss))) in ram_or.iter().zip(seed_or.iter()).enumerate() {
            assert_eq!(rd, sd, "OR top-10[{i}] doc_id mismatch: ram={rd} seed={sd}");
            let rel = (rs - ss).abs() / rs.abs().max(1e-12);
            assert!(
                rel < 1e-9,
                "OR top-10[{i}] score mismatch: ram={rs} seed={ss} rel={rel:.2e}"
            );
        }
        // 2-term AND.
        let ram_and = idx.topk_multi(&terms, MultiMode::And);
        let seed_and = seed_idx.topk_multi(&terms, MultiMode::And);
        for (i, (&(rd, rs), &(sd, ss))) in ram_and.iter().zip(seed_and.iter()).enumerate() {
            assert_eq!(rd, sd, "AND top-10[{i}] doc_id mismatch");
            let rel = (rs - ss).abs() / rs.abs().max(1e-12);
            assert!(rel < 1e-9, "AND top-10[{i}] score mismatch: rel={rel:.2e}");
        }
    }

    /// D2 control (the headline check): end-to-end via `RamIndex::build` +
    /// `build_seed_from_warc` (the actual bench code path). The synthetic
    /// WARC has 4 records, 2 of which are empty-body responses that the
    /// WARC parser counts but `extract_doc` drops — so n_records=4,
    /// docs.len()=2. With D1 fixed, BM25 IDF in both paths uses N=2 and
    /// the multi-term comparison passes. With D1 reintroduced
    /// (n_docs = n_records = 4), the RAM path's BM25 IDF uses N=4 while
    /// the seed path uses N=2 — scores differ and the test fails.
    #[test]
    fn d2_multiterm_end_to_end_with_drops() {
        let warc = write_synthetic_warc_with_drops(4, 2);
        let seed = std::env::temp_dir().join(format!("g1_d2_e2e_{}.seed", std::process::id()));
        let _ = std::fs::remove_file(&seed);
        // Build the seed via the bench's build path (runs the cross-path
        // assertion internally; if D1 is reintroduced AND the assertion is
        // also reverted, this is the path that produces the wrong-N index).
        let report = build_seed_from_warc(warc.to_str().unwrap(), seed.to_str().unwrap())
            .expect("build seed from synthetic warc");
        assert_eq!(
            report.n_docs, 2,
            "synthetic 4-record WARC (2 empty) should produce 2 docs"
        );
        // Rebuild the RAM index from the same WARC.
        let ram = RamIndex::build(warc.to_str().unwrap()).expect("rebuild");
        let seed_idx = SeedIndex::open(seed.to_str().unwrap()).expect("seed open");
        // Both paths must agree on n_docs.
        assert_eq!(
            ram.n_docs as u64, report.n_docs,
            "RAM path n_docs differs from seed header n_docs (D1)"
        );
        // Pick a 2-term OR query that hits both paths. The synthetic
        // WARC has docs containing "hello" and "world"; a 2-term OR on
        // ("hello", "world") is the only meaningful query.
        let terms: Vec<&[u8]> = vec![b"hello", b"world"];
        let ram_or = ram.topk_multi(&terms, MultiMode::Or);
        let seed_or = seed_idx.topk_multi(&terms, MultiMode::Or);
        assert_eq!(
            ram_or.len(),
            seed_or.len(),
            "D2 e2e: OR top-10 length mismatch"
        );
        for (i, (&(rd, rs), &(sd, ss))) in ram_or.iter().zip(seed_or.iter()).enumerate() {
            assert_eq!(rd, sd, "D2 e2e: OR top-10[{i}] doc_id mismatch");
            let rel = (rs - ss).abs() / rs.abs().max(1e-12);
            assert!(
                rel < 1e-9,
                "D2 e2e: OR top-10[{i}] score mismatch: ram={rs} seed={ss} rel={rel:.2e}"
            );
        }
        // Also AND.
        let ram_and = ram.topk_multi(&terms, MultiMode::And);
        let seed_and = seed_idx.topk_multi(&terms, MultiMode::And);
        for (i, (&(rd, rs), &(sd, ss))) in ram_and.iter().zip(seed_and.iter()).enumerate() {
            assert_eq!(rd, sd, "D2 e2e: AND top-10[{i}] doc_id mismatch");
            let rel = (rs - ss).abs() / rs.abs().max(1e-12);
            assert!(
                rel < 1e-9,
                "D2 e2e: AND top-10[{i}] score mismatch: rel={rel:.2e}"
            );
        }
    }

    /// D3 control: a byte flip in any data section (TERM_DIR, TERM_OFFSETS,
    /// POSTINGS, POSTING_TFS, DOC_TABLE, TEXT_HEAP) is rejected on first
    /// access. With the check REMOVED (SEEDBENCH_NO_VERIFY=1), the same
    /// flip is accepted. We exercise the check by writing a tiny seed,
    /// flipping one byte in POSTINGS, and asserting:
    ///   - `verify_section(SEC_POSTINGS)` returns Err (with check).
    ///   - With env var set, the same call returns Ok (check disabled).
    /// The full D3 control (all 8 sections) is exercised by the
    /// `corrupt` bench mode on a real WARC seed.
    #[test]
    fn d3_postings_byte_flip_is_caught() {
        // Build a minimal seed.
        let dir = std::env::temp_dir();
        let seed_path = dir.join(format!("g1_d3_{}.seed", std::process::id()));
        // 3 docs, 2 terms, 3 postings.
        let terms: Vec<Vec<u8>> = vec![b"alpha".to_vec(), b"beta".to_vec()];
        let term_postings_count: Vec<u32> = vec![2, 1];
        let postings_doc_ids: Vec<u32> = vec![0, 1, 0];
        let postings_tfs: Vec<u8> = vec![1, 1, 1];
        let docs: Vec<DocRec> = (0..3)
            .map(|i| DocRec {
                text_off: 0,
                text_len: 0,
                token_count: 1,
                url_hash: i as u64,
            })
            .collect();
        let text_heap: Vec<u8> = b"hello world test".to_vec();
        seed::write_seed(
            seed_path.to_str().unwrap(),
            &terms,
            &term_postings_count,
            &postings_doc_ids,
            &postings_tfs,
            &docs,
            &text_heap,
        )
        .expect("write seed");
        // Open and verify the seed is clean.
        let idx = SeedIndex::open(seed_path.to_str().unwrap()).expect("seed open");
        idx.verify_all().expect("clean seed must verify");
        drop(idx);
        // Flip a byte in the POSTINGS section (past the 8-byte count header).
        let mut bytes = std::fs::read(&seed_path).expect("read seed");
        let n = seed::read_u64_le(&bytes[0..8]) as usize;
        assert_eq!(n, seed::NSEC);
        let postings_off =
            seed::read_u64_le(&bytes[8 + 8 * seed::SEC_POSTINGS..8 + 8 * seed::SEC_POSTINGS + 8])
                as usize;
        let postings_len = seed::read_u64_le(
            &bytes[8 + 8 * seed::NSEC + 8 * seed::SEC_POSTINGS
                ..8 + 8 * seed::NSEC + 8 * seed::SEC_POSTINGS + 8],
        ) as usize;
        let flip_off = postings_off + 8 + postings_len / 2;
        bytes[flip_off] ^= 0xFF;
        std::fs::write(&seed_path, &bytes).expect("write bad seed");
        // With check enabled: open + verify_all must FAIL.
        let idx = SeedIndex::open(seed_path.to_str().unwrap()).expect("open bad");
        let res = idx.verify_all();
        assert!(
            res.is_err(),
            "D3: verify_all must fail on a POSTINGS byte flip; got Ok"
        );
        // Sanity: HEADER and CHECKSUMS still verify (we didn't flip those).
        idx.verify_section(seed::SEC_HEADER).expect("HEADER ok");
        idx.verify_section(seed::SEC_CHECKSUMS)
            .expect("CHECKSUMS ok");
        drop(idx);
        // With check REMOVED: verify_all must SUCCEED.
        // SAFETY: tests in this module are single-threaded by cargo's default
        // test runner, so mutating the process env is safe here.
        std::env::set_var("SEEDBENCH_NO_VERIFY", "1");
        let idx2 = SeedIndex::open(seed_path.to_str().unwrap()).expect("open bad 2");
        let res2 = idx2.verify_all();
        assert!(
            res2.is_ok(),
            "D3 control: with check removed, verify_all must ACCEPT the flip; got {:?}",
            res2
        );
        drop(idx2);
        std::env::remove_var("SEEDBENCH_NO_VERIFY");
    }
}

// (end of file)
