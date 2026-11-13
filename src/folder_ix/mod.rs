//! The saved folder index: a binary file that is memory-mapped and read in place.
//!
//! [`crate::folder`] used to keep its index as JSON: every `folder-search` process parsed all of it, rebuilt the
//! inverted index in a hash map, and only then looked at the query, so a lookup cost about half a second on a
//! 480-file folder, more than re-reading the files. This index is laid out for being read without being loaded:
//! a sorted term dictionary (binary search), delta-varint postings per term, positions per posting, and fixed-width
//! passage and file tables. A query touches the pages of the terms it names and nothing else.
//!
//! Layout (little endian), see [`Reader::new`] for the checks applied on open:
//!
//! ```text
//! header  96 B   magic "WFIX", version, counts, total passage length, section offsets
//! files   40 B   path, size, mtime, first passage, passage count          (per file)
//! chunks  24 B   first/last line, token length, snippet, file              (per passage)
//! dict    32 B   term, document frequency, offsets into docs and pos       (per term, sorted)
//! docs           per term: (doc delta, tf) varints
//! pos            per term, per posting: tf position deltas (varints)
//! strings        paths, snippets, terms
//! ```
//!
//! A file is written beside its destination and renamed into place, so a reader that has the old one mapped keeps a
//! consistent view and a half-written index is never opened.

mod build;
mod rank;
#[cfg(feature = "native")]
pub mod serve;

use crate::folder::Hit;
use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub(crate) use build::{walk, Walked};

const MAGIC: &[u8; 4] = b"WFIX";
const VERSION: u32 = 4;
const HEADER: usize = 96;
const FILE_REC: usize = 40;
const CHUNK_REC: usize = 24;
const DICT_REC: usize = 32;

/// What a refresh did: files reused as they were, files (re)read, and files that disappeared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RefreshStats {
    pub reused: usize,
    pub read: usize,
    pub removed: usize,
}

/// Indexes up to this size are prefetched when mapped.
#[cfg(unix)]
const PREFETCH_MAX: usize = 64 << 20;

/// The bytes of an index: a read-only memory map of the saved file, or a buffer (nothing saved, or the map failed).
pub(crate) enum Data {
    Mapped(memmap2::Mmap),
    Owned(Vec<u8>),
}

impl Deref for Data {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Data::Mapped(m) => m,
            Data::Owned(v) => v,
        }
    }
}

impl Data {
    fn map(path: &Path) -> Option<Data> {
        let f = fs::File::open(path).ok()?;
        // SAFETY: the file is only ever replaced by rename (see `save`), never written in place, so the mapped bytes
        // do not change under us; a truncation by an outside process would fault, as for any mapped file.
        let m = unsafe { memmap2::Mmap::map(&f) }.ok()?;
        // A small index is read ahead in one sequential request instead of one page fault per touched page (a cold
        // start); a large one is left to fault in what the query needs. Pages already cached cost a lookup.
        #[cfg(unix)]
        if m.len() <= PREFETCH_MAX {
            let _ = m.advise(memmap2::Advice::WillNeed);
        }
        Some(Data::Mapped(m))
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct FileRec {
    pub path_off: u32,
    pub path_len: u32,
    pub size: u64,
    pub mtime: u128,
    pub first_chunk: u32,
    pub n_chunks: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ChunkRec {
    pub first_line: u32,
    pub last_line: u32,
    pub len: u32,
    pub snip_off: u32,
    pub snip_len: u32,
    pub file: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TermRec {
    pub df: u32,
    pub docs_off: u64,
    pub pos_off: u64,
}

/// A validated view of an index's bytes.
pub(crate) struct Reader<'a> {
    b: &'a [u8],
    pub n_files: usize,
    pub n_chunks: usize,
    pub n_terms: usize,
    pub total_len: u64,
    files: usize,
    chunks: usize,
    dict: usize,
    docs: usize,
    pos: usize,
    strings: usize,
}

pub(crate) fn read_varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let (mut v, mut shift) = (0u64, 0u32);
    loop {
        let byte = *b.get(*i)?;
        *i += 1;
        v |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Advance `i` past `count` varints without decoding them.
pub(crate) fn skip_varints(b: &[u8], i: &mut usize, count: u32) {
    let mut left = count;
    while left > 0 {
        match b.get(*i) {
            Some(byte) => {
                *i += 1;
                if byte & 0x80 == 0 {
                    left -= 1;
                }
            }
            None => return,
        }
    }
}

impl<'a> Reader<'a> {
    /// `None` when `b` is not a complete index of this version: wrong magic or version, or a section that does not
    /// fit inside the file.
    pub fn new(b: &'a [u8]) -> Option<Self> {
        if b.len() < HEADER || &b[0..4] != MAGIC {
            return None;
        }
        let u32h = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap_or([0; 4]));
        let u64h = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap_or([0; 8]));
        if u32h(4) != VERSION {
            return None;
        }
        let (n_files, n_chunks, n_terms) = (u32h(8) as usize, u32h(12) as usize, u32h(16) as usize);
        let off = |o: usize| usize::try_from(u64h(o)).unwrap_or(usize::MAX);
        let (files, chunks, dict, docs, pos, strings, end) = (
            off(32),
            off(40),
            off(48),
            off(56),
            off(64),
            off(72),
            off(80),
        );
        let ok = end == b.len()
            && HEADER <= files
            && files.checked_add(n_files.checked_mul(FILE_REC)?)? <= chunks
            && chunks.checked_add(n_chunks.checked_mul(CHUNK_REC)?)? <= dict
            && dict.checked_add(n_terms.checked_mul(DICT_REC)?)? <= docs
            && docs <= pos
            && pos <= strings
            && strings <= end;
        ok.then(|| Reader {
            b,
            n_files,
            n_chunks,
            n_terms,
            total_len: u64h(24),
            files,
            chunks,
            dict,
            docs,
            pos,
            strings,
        })
    }

    fn u32_at(&self, o: usize) -> u32 {
        self.b
            .get(o..o + 4)
            .map_or(0, |s| u32::from_le_bytes(s.try_into().unwrap_or([0; 4])))
    }

    fn u64_at(&self, o: usize) -> u64 {
        self.b
            .get(o..o + 8)
            .map_or(0, |s| u64::from_le_bytes(s.try_into().unwrap_or([0; 8])))
    }

    /// A string of the string table; empty if the range is not valid UTF-8 inside the table.
    pub fn str_at(&self, off: u32, len: u32) -> &'a str {
        let start = self.strings.saturating_add(off as usize);
        self.b
            .get(start..start.saturating_add(len as usize))
            .and_then(|s| std::str::from_utf8(s).ok())
            .unwrap_or("")
    }

    pub fn file(&self, i: usize) -> FileRec {
        let o = self.files + i * FILE_REC;
        FileRec {
            path_off: self.u32_at(o),
            path_len: self.u32_at(o + 4),
            size: self.u64_at(o + 8),
            mtime: u128::from(self.u64_at(o + 16)) | (u128::from(self.u64_at(o + 24)) << 64),
            first_chunk: self.u32_at(o + 32),
            n_chunks: self.u32_at(o + 36),
        }
    }

    pub fn chunk(&self, i: usize) -> ChunkRec {
        let o = self.chunks + i * CHUNK_REC;
        ChunkRec {
            first_line: self.u32_at(o),
            last_line: self.u32_at(o + 4),
            len: self.u32_at(o + 8),
            snip_off: self.u32_at(o + 12),
            snip_len: self.u32_at(o + 16),
            file: self.u32_at(o + 20),
        }
    }

    /// Token length of passage `i`.
    pub fn chunk_len(&self, i: usize) -> u32 {
        self.u32_at(self.chunks + i * CHUNK_REC + 8)
    }

    /// Term `i` of the dictionary (sorted by bytes) and its record.
    pub fn term_at(&self, i: usize) -> (&'a str, TermRec) {
        let o = self.dict + i * DICT_REC;
        (
            self.str_at(self.u32_at(o), self.u32_at(o + 4)),
            TermRec {
                df: self.u32_at(o + 8),
                docs_off: self.u64_at(o + 16),
                pos_off: self.u64_at(o + 24),
            },
        )
    }

    /// Binary search of the dictionary.
    pub fn term(&self, term: &str) -> Option<TermRec> {
        let (mut lo, mut hi) = (0usize, self.n_terms);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let (t, rec) = self.term_at(mid);
            match t.as_bytes().cmp(term.as_bytes()) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(rec),
            }
        }
        None
    }

    /// `(passage, term frequency)` of every passage holding the term, ascending.
    pub fn docs(&self, t: &TermRec) -> Result<Vec<(u32, u32)>, String> {
        let region = self.b.get(self.docs..self.pos).ok_or("corrupt index")?;
        let mut i = usize::try_from(t.docs_off).map_err(|_| "corrupt index")?;
        let mut out = Vec::with_capacity(t.df as usize);
        let mut doc = 0u64;
        for _ in 0..t.df {
            doc += read_varint(region, &mut i).ok_or("corrupt index")?;
            let tf = read_varint(region, &mut i).ok_or("corrupt index")?;
            if doc as usize >= self.n_chunks {
                return Err("corrupt index".into());
            }
            out.push((doc as u32, tf as u32));
        }
        Ok(out)
    }

    /// The positions region from `t`'s first posting on.
    pub fn positions_from(&self, t: &TermRec) -> Result<(&'a [u8], usize), String> {
        let region = self.b.get(self.pos..self.strings).ok_or("corrupt index")?;
        let i = usize::try_from(t.pos_off).map_err(|_| "corrupt index")?;
        (i <= region.len())
            .then_some((region, i))
            .ok_or_else(|| "corrupt index".to_string())
    }

    /// Every posting of a term with its positions: `(passage, positions)`.
    pub fn postings(&self, t: &TermRec) -> Result<Vec<(u32, Vec<u32>)>, String> {
        let docs = self.docs(t)?;
        let (region, mut i) = self.positions_from(t)?;
        let mut out = Vec::with_capacity(docs.len());
        for (doc, tf) in docs {
            out.push((doc, read_positions(region, &mut i, tf)?));
        }
        Ok(out)
    }
}

/// Decode `tf` delta-coded positions starting at `*i`.
pub(crate) fn read_positions(b: &[u8], i: &mut usize, tf: u32) -> Result<Vec<u32>, String> {
    let mut out = Vec::with_capacity(tf as usize);
    let mut p = 0u64;
    for _ in 0..tf {
        p += read_varint(b, i).ok_or("corrupt index")?;
        out.push(p as u32);
    }
    Ok(out)
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Serialise per-file data into the index format.
fn serialize(files: &[build::FileData]) -> Result<Vec<u8>, String> {
    let too_big = || "folder too large to index".to_string();
    let mut strings: Vec<u8> = Vec::new();
    let mut push_str = |s: &str| -> Result<(u32, u32), String> {
        let off = u32::try_from(strings.len()).map_err(|_| too_big())?;
        strings.extend_from_slice(s.as_bytes());
        Ok((off, u32::try_from(s.len()).map_err(|_| too_big())?))
    };
    let mut file_tab = Vec::with_capacity(files.len() * FILE_REC);
    let mut chunk_tab = Vec::new();
    // Term -> its postings, found through a hash map and sorted once at the end (a BTreeMap per occurrence is slower).
    let mut ids: build::TermMap<&str, usize> = build::TermMap::default();
    let mut postings: Vec<(&str, Vec<(u32, &[u32])>)> = Vec::new();
    let (mut n_chunks, mut total_len) = (0u32, 0u64);
    for (fi, f) in files.iter().enumerate() {
        let (po, pl) = push_str(&f.rel)?;
        put_u32(&mut file_tab, po);
        put_u32(&mut file_tab, pl);
        put_u64(&mut file_tab, f.size);
        put_u64(&mut file_tab, f.mtime as u64);
        put_u64(&mut file_tab, (f.mtime >> 64) as u64);
        put_u32(&mut file_tab, n_chunks);
        put_u32(
            &mut file_tab,
            u32::try_from(f.chunks.len()).map_err(|_| too_big())?,
        );
        // This file's words, as indexes into the folder-wide term list.
        let gid: Vec<usize> = f
            .words
            .iter()
            .map(|w| {
                *ids.entry(w.as_str()).or_insert_with(|| {
                    postings.push((w.as_str(), Vec::new()));
                    postings.len() - 1
                })
            })
            .collect();
        for c in &f.chunks {
            let (so, sl) = push_str(&c.snippet)?;
            for v in [c.first_line, c.last_line, c.len, so, sl, fi as u32] {
                put_u32(&mut chunk_tab, v);
            }
            for &(w, start, count) in &c.terms {
                let positions = c
                    .positions
                    .get(start as usize..(start + count) as usize)
                    .ok_or("internal: bad term range")?;
                postings[gid[w as usize]].1.push((n_chunks, positions));
            }
            total_len += u64::from(c.len);
            n_chunks = n_chunks.checked_add(1).ok_or_else(too_big)?;
        }
    }
    postings.sort_unstable_by(|a, b| a.0.cmp(b.0));
    let (mut dict, mut docs, mut pos) = (Vec::new(), Vec::new(), Vec::new());
    for (term, list) in &postings {
        let (to, tl) = push_str(term)?;
        put_u32(&mut dict, to);
        put_u32(&mut dict, tl);
        put_u32(&mut dict, list.len() as u32);
        put_u32(&mut dict, 0);
        put_u64(&mut dict, docs.len() as u64);
        put_u64(&mut dict, pos.len() as u64);
        let mut prev = 0u32;
        for (doc, positions) in list {
            put_varint(&mut docs, u64::from(doc - prev));
            put_varint(&mut docs, positions.len() as u64);
            prev = *doc;
            let mut p = 0u32;
            for &q in *positions {
                put_varint(&mut pos, u64::from(q - p));
                p = q;
            }
        }
    }
    let files_off = HEADER;
    let chunks_off = files_off + file_tab.len();
    let dict_off = chunks_off + chunk_tab.len();
    let docs_off = dict_off + dict.len();
    let pos_off = docs_off + docs.len();
    let strings_off = pos_off + pos.len();
    let end = strings_off + strings.len();
    let mut out = Vec::with_capacity(end);
    out.extend_from_slice(MAGIC);
    put_u32(&mut out, VERSION);
    put_u32(&mut out, files.len() as u32);
    put_u32(&mut out, n_chunks);
    put_u32(&mut out, postings.len() as u32);
    put_u32(&mut out, 0);
    put_u64(&mut out, total_len);
    for o in [
        files_off,
        chunks_off,
        dict_off,
        docs_off,
        pos_off,
        strings_off,
        end,
    ] {
        put_u64(&mut out, o as u64);
    }
    out.resize(HEADER, 0);
    for part in [&file_tab, &chunk_tab, &dict, &docs, &pos, &strings] {
        out.extend_from_slice(part);
    }
    Ok(out)
}

/// Where the time of the last (re)build went, in milliseconds. All zero when the saved index was still fresh.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BuildTimes {
    pub walk: f64,
    pub read: f64,
    pub serialize: f64,
    pub save: f64,
}

/// A saved index of one folder, ready to answer queries.
pub struct Engine {
    root: PathBuf,
    cache: Option<PathBuf>,
    data: Data,
    stats: RefreshStats,
    times: BuildTimes,
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

/// Where the saved index of `root` lives (`$WEBFOLD_CACHE_DIR`, `$XDG_CACHE_HOME/webfold`, `~/.cache/webfold`).
fn cache_path(root: &Path) -> Option<PathBuf> {
    crate::folder::cache_file(root).map(|p| p.with_extension("wfx"))
}

/// Write `bytes` to `path` through a temporary name and a rename (best effort: failing to save is not an error).
fn save(path: &Path, bytes: &[u8]) -> bool {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    fs::write(&tmp, bytes).is_ok() && fs::rename(&tmp, path).is_ok()
}

/// True when `r` describes exactly `walked`: same files in the same order with the same size and mtime.
fn is_fresh(r: &Reader<'_>, walked: &[Walked]) -> bool {
    r.n_files == walked.len()
        && walked.iter().enumerate().all(|(i, w)| {
            let f = r.file(i);
            f.size == w.size && f.mtime == w.mtime && r.str_at(f.path_off, f.path_len) == w.rel
        })
}

impl Engine {
    /// Open the index of `root`: map the saved one when it still describes the folder, otherwise bring it up to date
    /// (re-reading only changed files) and save it. With `use_cache` false nothing is read from or written to disk.
    pub fn open(root: &Path, use_cache: bool) -> Result<Engine, String> {
        let t0 = Instant::now();
        let walked = build::walk(root)?;
        let cache = if use_cache { cache_path(root) } else { None };
        let data = cache
            .as_deref()
            .and_then(Data::map)
            .unwrap_or(Data::Owned(Vec::new()));
        let mut e = Engine {
            root: root.to_path_buf(),
            cache,
            data,
            stats: RefreshStats::default(),
            times: BuildTimes::default(),
        };
        e.times.walk = ms(t0);
        e.update(&walked)?;
        Ok(e)
    }

    /// Re-walk the folder and bring the index up to date; returns what changed. If the walk fails the previous index
    /// stays in place.
    pub fn refresh(&mut self) -> Result<RefreshStats, String> {
        let walked = build::walk(&self.root)?;
        self.update(&walked)?;
        Ok(self.stats)
    }

    fn update(&mut self, walked: &[Walked]) -> Result<(), String> {
        let walk = self.times.walk;
        self.times = BuildTimes {
            walk,
            ..BuildTimes::default()
        };
        let reader = Reader::new(&self.data);
        if reader.as_ref().is_some_and(|r| is_fresh(r, walked)) {
            self.stats = RefreshStats {
                reused: walked.len(),
                ..RefreshStats::default()
            };
            return Ok(());
        }
        // An old index that cannot be decoded is not an error: start from nothing.
        let t = Instant::now();
        let (files, stats) =
            build::assemble(reader.as_ref(), walked).or_else(|_| build::assemble(None, walked))?;
        self.times.read = ms(t);
        let t = Instant::now();
        let bytes = serialize(&files)?;
        drop(files);
        self.times.serialize = ms(t);
        let t = Instant::now();
        self.data = Data::Owned(Vec::new());
        self.data = match self.cache.as_deref() {
            Some(p) if save(p, &bytes) => Data::map(p).unwrap_or(Data::Owned(bytes)),
            _ => Data::Owned(bytes),
        };
        self.times.save = ms(t);
        self.stats = stats;
        Ok(())
    }

    /// Where the time of the last (re)build went.
    pub fn times(&self) -> BuildTimes {
        self.times
    }

    /// What the last open or refresh did.
    pub fn stats(&self) -> RefreshStats {
        self.stats
    }

    /// Number of indexed passages.
    pub fn passages(&self) -> usize {
        Reader::new(&self.data).map_or(0, |r| r.n_chunks)
    }

    /// Size of the index in bytes.
    pub fn bytes(&self) -> usize {
        self.data.len()
    }

    /// The best `n` passages for `query`, best first. A query with no searchable term is an error.
    pub fn query(&self, query: &str, n: usize) -> Result<Vec<Hit>, String> {
        let r = Reader::new(&self.data).ok_or("corrupt index (retry with --no-cache)")?;
        Ok(rank::search(&r, query, n)?
            .into_iter()
            .map(|(doc, score)| {
                let c = r.chunk(doc as usize);
                let f = r.file(c.file as usize);
                Hit {
                    path: self.root.join(r.str_at(f.path_off, f.path_len)),
                    first_line: c.first_line as usize,
                    last_line: c.last_line as usize,
                    score,
                    snippet: r.str_at(c.snip_off, c.snip_len).to_string(),
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests;
