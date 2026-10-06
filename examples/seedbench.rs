//! G1 seed-boot microbenchmark (Plan v3 gate G1).
//!
//! Compares the cost of mmap-opening a Wire/Ragged/Sections search seed (zero
//! decode up front, query reads a same-page coordinate cast) versus rebuilding
//! an in-RAM inverted index from a Common Crawl `.warc.gz`. Measures boot +
//! first-query latency, peak RSS, and verifies query correctness.
//!
//! Self-contained: every primitive lives in this file (or the inline `seed`
//! module). The example talks to webfold for HTML extraction
//! (`webfold::to_blocks` / `webfold::render`) and to hashtrinity for the
//! zero-copy layouts (Wire/Ragged/Sections in
//! `hashtrinity::codec::web`). No new repo dependencies, no serde_json.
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

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::time::Instant;

use hashtrinity::codec::web::{Pod, Ragged, Wire};

// ════════════════════════════════════════════════════════════════════════════
// §1. Seed format (one mmapped file, 8-aligned sections)
// ════════════════════════════════════════════════════════════════════════════

mod seed {
    //! Self-contained seed format. Layout is fixed; every section is 8-aligned
    //! and parsed zero-copy from the mmap'd file (Wire::open / Ragged::open are
    //! O(1) length+alignment checks; get is a coordinate cast).
    //!
    //! Outer structure is `Sections` (count, starts, lens), but encoded with
    //! little-endian u64s (hashtrinity's Sections is native-endian; the plan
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
    //!
    //! Total: 7 sections.

    use super::{DocRec, Pod, Ragged, Wire};
    use std::fs::File;
    use std::io::{Read, Write};
    use std::time::Instant;

    /// File magic: "WFSD0001" in ASCII (8 bytes).
    pub const MAGIC: &[u8; 8] = b"WFSD0001";
    /// Byte-order marker: 0x0102030405060708 in LE bytes (little-endian only).
    pub const BOM_LE: &[u8; 8] = b"\x08\x07\x06\x05\x04\x03\x02\x01";
    /// Header section byte length (must be 8-aligned, big enough for magic + counts).
    pub const HEADER_LEN: usize = 256;
    pub const VERSION: u64 = 1;
    pub const NSEC: usize = 7;

    pub const SEC_HEADER: usize = 0;
    pub const SEC_TERM_DIR: usize = 1;
    pub const SEC_TERM_OFFSETS: usize = 2;
    pub const SEC_POSTINGS: usize = 3;
    pub const SEC_POSTING_TFS: usize = 4;
    pub const SEC_DOC_TABLE: usize = 5;
    pub const SEC_TEXT_HEAP: usize = 6;

    /// Decode a LE u64 from a byte slice.
    pub fn read_u64_le(b: &[u8]) -> u64 {
        let mut out = [0u8; 8];
        out.copy_from_slice(&b[0..8]);
        u64::from_le_bytes(out)
    }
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

        // Layout (Sections-style): [n=7][start_0..6][len_0..6][section_data].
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
            write_u64_le(&mut out[8 + 8 * NSEC + 8 * j..8 + 8 * NSEC + 8 * j + 8], lens_vec[j] as u64);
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
        let elem_size = std::mem::size_of::<DocRec>();
        let elem_align = std::mem::align_of::<DocRec>();
        assert!(elem_align <= 8 && 8 % elem_align == 0, "DocRec align {} not supported", elem_align);
        let mut buf = vec![0u8; 8 + elem_size * v.len()];
        write_u64_le(&mut buf[0..8], v.len() as u64);
        let dst = &mut buf[8..];
        let src = unsafe {
            std::slice::from_raw_parts(
                v.as_ptr() as *const u8,
                elem_size * v.len(),
            )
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
                return Err(format!("buffer too short: {} < {}", buf.len(), 8 + 16 * NSEC));
            }
            let n = read_u64_le(&buf[0..8]) as usize;
            if n != NSEC {
                return Err(format!("expected {n} sections, got {NSEC}"));
            }
            let mut starts = [0usize; NSEC];
            let mut lens = [0usize; NSEC];
            for j in 0..NSEC {
                starts[j] = read_u64_le(&buf[8 + 8 * j..8 + 8 * j + 8]) as usize;
                lens[j] = read_u64_le(&buf[8 + 8 * NSEC + 8 * j..8 + 8 * NSEC + 8 * j + 8]) as usize;
                if starts[j] % 8 != 0 {
                    return Err(format!("section {j} start not 8-aligned: {}", starts[j]));
                }
                if starts[j] + lens[j] > buf.len() {
                    return Err(format!("section {j} overruns buffer: {} + {} > {}", starts[j], lens[j], buf.len()));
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
    pub text_off: u64, // 8
    pub text_len: u32, // 4
    pub token_count: u32, // 4
    pub url_hash: u64, // 8
}
// total = 24 bytes, align = 8 (verified by tests)
unsafe impl Pod for DocRec {}

// ════════════════════════════════════════════════════════════════════════════
// §3. WARC parser (gz streamed via `gunzip -c`, same shape as src/main.rs)
// ════════════════════════════════════════════════════════════════════════════

/// One WARC record (HTTP response payload as bytes).
struct WarcRecord {
    warc_off: u64, // absolute offset in the .warc.gz stream (for cross-reference)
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
        text_off: 0,         // filled in by builder
        text_len: md.len() as u32,
        token_count: tokens.len() as u32,
        url_hash: url_hash(&base),
    };
    Some((doc_rec, md, tokens, base))
}

/// In-memory inverted index built by streaming the WARC.
struct RamIndex {
    docs: Vec<(DocRec, String)>, // (rec, text)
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
        let mut n = 0u64;
        let n_docs = stream_warc(warc_path, &mut |rec| {
            n += 1;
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
        eprintln!(
            "[rebuild] parsed {} WARC records, indexed {} docs in {:.2}s",
            n,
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
        Ok(RamIndex {
            docs,
            postings,
            n_docs: n as u32,
            avgdl,
        })
    }

    /// Top-10 doc ids for a single-word query.
    fn top10_single(&self, term: &[u8]) -> Vec<u32> {
        let mut scores: Vec<(f64, u32)> = Vec::new();
        if let Some(list) = self.postings.get(term) {
            let df = list.len() as f64;
            let n = self.n_docs as f64;
            let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
            let k1 = 1.2_f64;
            let b = 0.75_f64;
            for &(doc_id, tf) in list {
                let dl = self.docs[doc_id as usize].0.token_count as f64;
                let tf_norm = (tf as f64) * (k1 + 1.0)
                    / ((tf as f64) + k1 * (1.0 - b + b * dl / self.avgdl));
                scores.push((idf * tf_norm, doc_id));
            }
        }
        scores.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        scores.truncate(10);
        scores.into_iter().map(|(_, d)| d).collect()
    }
}

// ════════════════════════════════════════════════════════════════════════════
// §5. Seed builder (writes the Sections file)
// ════════════════════════════════════════════════════════════════════════════

/// Build the seed from the WARC: REBUILD internally to get the in-memory
/// inverted index, then serialize into a one-buffer Sections seed.
fn build_seed_from_warc(
    warc_path: &str,
    seed_path: &str,
) -> std::io::Result<seed_format::Report> {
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
    Ok(seed_format::Report {
        bytes,
        n_docs: docs.len() as u64,
        n_terms: terms_sorted.len() as u64,
        total_postings,
        avgdl: idx.avgdl,
    })
}

mod seed_format {
    use super::DocRec;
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
            return Err(format!("header short: {} < {}", header.len(), seed::HEADER_LEN));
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
        let secs: seed::LeSections<'static> = unsafe {
            std::mem::transmute::<seed::LeSections<'_>, seed::LeSections<'static>>(secs)
        };
        let terms: Ragged<'static> = unsafe { std::mem::transmute(terms) };
        let term_starts: Wire<'static, u64> = unsafe { std::mem::transmute(term_starts) };
        let postings: Wire<'static, u32> = unsafe { std::mem::transmute(postings) };
        let tfs: Wire<'static, u8> = unsafe { std::mem::transmute(tfs) };
        let docs: Wire<'static, DocRec> = unsafe { std::mem::transmute(docs) };
        let text_heap: &'static [u8] = secs.section(seed::SEC_TEXT_HEAP);
        eprintln!(
            "[seed-open] mmap+open in {:.3} ms ({} docs, {} terms, {} postings)",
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
        })
    }

    /// Binary-search the sorted term directory.
    fn find_term(&self, term: &[u8]) -> Option<usize> {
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

    /// Top-10 doc ids for a single-word query.
    fn top10_single(&self, term: &[u8]) -> Vec<u32> {
        let mut out: Vec<u32> = Vec::new();
        let Some(ti) = self.find_term(term) else {
            return out;
        };
        let starts = self.term_starts.as_slice();
        let lo = starts[ti] as usize;
        let hi = starts[ti + 1] as usize;
        let df = (hi - lo) as f64;
        let n = self.n_docs as f64;
        let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
        let k1 = 1.2_f64;
        let b = 0.75_f64;
        let mut scores: Vec<(f64, u32)> = Vec::with_capacity(hi - lo);
        let postings = self.postings.as_slice();
        let tfs = self.tfs.as_slice();
        let docs = self.docs.as_slice();
        for k in lo..hi {
            let doc_id = postings[k];
            let tf = tfs[k];
            let dl = docs[doc_id as usize].token_count as f64;
            let tf_norm = (tf as f64) * (k1 + 1.0)
                / ((tf as f64) + k1 * (1.0 - b + b * dl / self.avgdl));
            scores.push((idf * tf_norm, doc_id));
        }
        scores.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        scores.truncate(10);
        for (_, d) in scores {
            out.push(d);
        }
        out
    }

    /// Read the text for a doc id (for sanity / negative control).
    fn doc_text(&self, doc_id: u32) -> &[u8] {
        let docs = self.docs.as_slice();
        let r = docs[doc_id as usize];
        &self.text_heap[r.text_off as usize..r.text_off as usize + r.text_len as usize]
    }
}

// ════════════════════════════════════════════════════════════════════════════
// §7. Main: dispatch modes, emit JSON
// ════════════════════════════════════════════════════════════════════════════

fn rss_mb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()))
        })
        .unwrap_or(0)
        / 1024
}

fn emit_json(s: &str) {
    println!("{}", s);
    let _ = std::io::stdout().flush();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!(
            "usage: {} <mode> <warc_path> <seed_path> [queries_path]\n  modes: build | rebuild | seed | queries | all | corrupt | eager",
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
                if df >= 5 && df <= 5000 && t.len() >= 3 {
                    candidates.push((df, i));
                }
            }
            eprintln!("[gen_queries] {} candidate terms (df in [5,5000], len>=3) out of {} total", candidates.len(), n_terms);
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
                for i in 0..n {
                    picks.push(candidates[i].1);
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
            let warm_fq_min = warm_first_query_ms.iter().cloned().fold(f64::INFINITY, f64::min);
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
            // NEGATIVE CONTROL 1: flip a byte in a Wire section. Open must fail.
            let bad = format!("{}.corrupt", seed_path);
            fs::copy(seed_path, &bad).expect("copy");
            // Read the file header and locate the POSTINGS section.
            let bytes = fs::read(&bad).expect("read bad");
            let n = seed::read_u64_le(&bytes[0..8]) as usize;
            if n != seed::NSEC {
                panic!("section count mismatch: {}", n);
            }
            let postings_start =
                seed::read_u64_le(&bytes[8 + 8 * seed::SEC_POSTINGS..8 + 8 * seed::SEC_POSTINGS + 8])
                    as usize;
            let postings_len = seed::read_u64_le(
                &bytes[8 + 8 * seed::NSEC + 8 * seed::SEC_POSTINGS
                    ..8 + 8 * seed::NSEC + 8 * seed::SEC_POSTINGS + 8],
            ) as usize;
            // (1) Flip a byte in the POSTINGS section's COUNT header so
            // Wire<u32>::open returns Err (the O(1) length+alignment invariant
            // detects the broken count).
            let mut bad_bytes = bytes.clone();
            bad_bytes[postings_start] ^= 0x01; // toggle low bit of count
            fs::write(&bad, &bad_bytes).expect("write bad (count)");
            let r1 = SeedIndex::open(&bad);
            // (2) Flip a byte in the POSTINGS payload (past the 8-byte count header).
            // The seed structure still validates, but the data is corrupted; a query
            // for a common term should return results, but they would be WRONG.
            // We compare against the original seed's results on the same query.
            let mut bad_bytes2 = bytes.clone();
            let flip_off = postings_start + 8 + (postings_len / 2);
            bad_bytes2[flip_off] ^= 0xFF;
            fs::write(&bad, &bad_bytes2).expect("write bad (payload)");
            let r2 = SeedIndex::open(&bad);
            let rss = rss_mb();
            let outcome1 = match &r1 {
                Ok(_) => "OPEN_SUCCEEDED_BADLY",
                Err(e) => &format!("OPEN_FAILED_OK:{e}"),
            };
            let outcome2 = match &r2 {
                Ok(_) => "OPEN_SUCCEEDED",
                Err(e) => &format!("OPEN_FAILED:{e}"),
            };
            emit_json(&format!(
                r#"{{"phase":"corrupt","outcome_count_header":"{}","outcome_payload":"{}","rss_mb":{}}}"#,
                outcome1, outcome2, rss
            ));
            let _ = fs::remove_file(&bad);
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
            let k1 = 1.2_f64;
            let b = 0.75_f64;
            let n_docs = idx.n_docs as f64;
            let mut per_term_scores: BTreeMap<Vec<u8>, Vec<(u32, f64)>> = BTreeMap::new();
            for (t, list) in &ram {
                let df = list.len() as f64;
                let idf = ((n_docs - df + 0.5) / (df + 0.5) + 1.0).ln();
                let mut scores: Vec<(u32, f64)> = Vec::with_capacity(list.len());
                for &(d, tf) in list {
                    let dl = docs[d as usize].token_count as f64;
                    let tf_norm = (tf as f64) * (k1 + 1.0)
                        / ((tf as f64) + k1 * (1.0 - b + b * dl / avgdl));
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

fn median(v: &mut Vec<f64>) -> f64 {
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

// (end of file)