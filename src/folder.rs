//! Ranked passage search over a local folder: walk, split into line windows, BM25.
//!
//! The local-folder counterpart of [`crate::crawl_index`]: nothing is fetched, nothing leaves the machine, and the
//! walk never follows a symlink. Files are split into [`WINDOW`]-line passages and scored with
//! `iotadb_bm25` (the one BM25, owned by iotaDB), so a hit is a `path:first-last` range, not a whole file.
//!
//! [`Index`] is built once and can be saved under the user cache directory (never inside the searched folder). On the
//! next use only files whose size or mtime changed are re-read; unchanged files, and their passages, are reused. [`grep_folder`] is the exact arm: apeiron's `tregex`
//! over each line, for patterns BM25 cannot express.
//!
//! Bounds (each is a refusal to read more, not an error): [`MAX_FILE_BYTES`] per file, [`MAX_FILES`] files, and
//! directories named in [`SKIP_DIRS`] are not entered. Non-UTF-8 files are skipped.

#[cfg(feature = "native")]
use crate::embed::{cosine, Embedder};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Lines per passage.
pub const WINDOW: usize = 25;
/// Largest file read, in bytes.
pub const MAX_FILE_BYTES: u64 = 1 << 20;
/// Most files indexed in one search.
pub const MAX_FILES: usize = 50_000;
/// Directory names never entered.
pub const SKIP_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "target",
    "node_modules",
    ".venv",
    "__pycache__",
    "dist",
    "build",
];

/// One ranked passage.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    /// 1-based, inclusive.
    pub first_line: usize,
    pub last_line: usize,
    pub score: f32,
    /// The first non-blank line of the passage, trimmed to 160 characters.
    pub snippet: String,
}

fn collect_files(root: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(found) = crate::folder_ix::walk(root) {
        out.extend(found.into_iter().map(|w| w.path));
    }
}

/// (size, mtime in nanoseconds since the epoch) of a file, the stamp that decides whether a saved index is still valid.
#[cfg(feature = "native")]
fn stamp(path: &Path) -> (u64, u128) {
    let Ok(meta) = fs::metadata(path) else {
        return (0, 0);
    };
    let nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    (meta.len(), nanos)
}

fn listing(root: &Path) -> Result<Vec<PathBuf>, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a directory", root.display()));
    }
    let mut files = Vec::new();
    collect_files(root, &mut files);
    Ok(files)
}

/// A searchable index of one folder: every passage and an inverted index over them.

/// One passage of a file, with the term frequencies the ranking needs, so a file's passages can be reused without
/// re-reading it.
#[derive(Debug, Clone, PartialEq)]
struct Chunk {
    first_line: usize,
    last_line: usize,
    len: u32,
    snippet: String,
    terms: Vec<(String, u32)>,
    /// Embedding of the passage text, when the index was built with an embedder.
    #[cfg(feature = "native")]
    vec: Option<Vec<f32>>,
}

/// One indexed file: its path, the (size, mtime) stamp it was read at, and its passages.
#[derive(Debug, Clone, PartialEq)]
struct FileEntry {
    path: PathBuf,
    #[cfg(feature = "native")]
    stamp: (u64, u128),
    chunks: Vec<Chunk>,
}

/// Characters of a passage sent to the embedder.
#[cfg(feature = "native")]
const EMBED_CHARS: usize = 2000;

fn read_entry_lexical(
    path: &Path,
    #[cfg(feature = "native")] stamp: (u64, u128),
) -> (FileEntry, Vec<String>) {
    let mut chunks = Vec::new();
    #[allow(unused_mut)]
    let mut texts: Vec<String> = Vec::new();
    if let Ok(text) = fs::read_to_string(path) {
        let lines: Vec<&str> = text.lines().collect();
        for (w, chunk) in lines.chunks(WINDOW).enumerate() {
            let mut tf: HashMap<String, u32> = HashMap::new();
            let mut len = 0u32;
            for line in chunk {
                for t in crate::lexical::tokenize(line) {
                    *tf.entry(t).or_insert(0) += 1;
                    len += 1;
                }
            }
            if len == 0 {
                continue;
            }
            let snippet = chunk
                .iter()
                .find(|l| !l.trim().is_empty())
                .map(|l| l.trim().chars().take(160).collect())
                .unwrap_or_default();
            let mut terms: Vec<(String, u32)> = tf.into_iter().collect();
            terms.sort();
            #[cfg(feature = "native")]
            texts.push(chunk.join("\n").chars().take(EMBED_CHARS).collect());
            chunks.push(Chunk {
                first_line: w * WINDOW + 1,
                last_line: w * WINDOW + chunk.len(),
                len,
                snippet,
                terms,
                #[cfg(feature = "native")]
                vec: None,
            });
        }
    }
    (
        FileEntry {
            path: path.to_path_buf(),
            #[cfg(feature = "native")]
            stamp,
            chunks,
        },
        texts,
    )
}

#[cfg(feature = "native")]
fn read_entry(
    path: &Path,
    stamp: (u64, u128),
    emb: Option<&dyn Embedder>,
) -> Result<FileEntry, String> {
    let (mut entry, texts) = read_entry_lexical(path, stamp);
    if let Some(e) = emb {
        if !texts.is_empty() {
            let vecs = e.embed(&texts)?;
            if vecs.len() != entry.chunks.len() {
                return Err(format!(
                    "embedder returned {} vectors for {} passages",
                    vecs.len(),
                    entry.chunks.len()
                ));
            }
            for (c, v) in entry.chunks.iter_mut().zip(vecs) {
                c.vec = Some(v);
            }
        }
    }
    Ok(entry)
}

pub use crate::folder_ix::RefreshStats;

/// A searchable index of one folder: per-file passages plus an inverted index assembled from them.
#[derive(Debug, Clone, PartialEq)]
pub struct Index {
    entries: Vec<FileEntry>,
    /// Identity of the embedding model the vectors came from, if any.
    #[cfg(feature = "native")]
    model: Option<String>,
    /// (entry index, chunk index) per passage id.
    passages: Vec<(usize, usize)>,
    postings: HashMap<String, Vec<(u64, u32)>>,
}

impl Index {
    fn assemble(entries: Vec<FileEntry>, #[cfg(feature = "native")] model: Option<String>) -> Self {
        let mut passages = Vec::new();
        let mut postings: HashMap<String, Vec<(u64, u32)>> = HashMap::new();
        for (ei, e) in entries.iter().enumerate() {
            for (ci, c) in e.chunks.iter().enumerate() {
                let id = passages.len() as u64;
                passages.push((ei, ci));
                for (t, f) in &c.terms {
                    postings.entry(t.clone()).or_default().push((id, *f));
                }
            }
        }
        Self {
            entries,
            #[cfg(feature = "native")]
            model,
            passages,
            postings,
        }
    }

    /// Walk `root` and index every readable text file.
    pub fn build(root: &Path) -> Result<Self, String> {
        #[cfg(feature = "native")]
        {
            Ok(Self::refresh(None, root, None)?.0)
        }
        #[cfg(not(feature = "native"))]
        {
            let files = listing(root)?;
            let entries = files
                .into_iter()
                .map(|path| read_entry_lexical(&path).0)
                .collect();
            Ok(Self::assemble(entries))
        }
    }

    /// Bring `previous` (or nothing) up to date with `root`: files whose size and mtime are unchanged keep their
    /// passages; new and changed files are read; vanished files are dropped.
    #[cfg(feature = "native")]
    pub fn refresh(
        previous: Option<Index>,
        root: &Path,
        emb: Option<&dyn Embedder>,
    ) -> Result<(Self, RefreshStats), String> {
        let files = listing(root)?;
        let want_model = emb.map(|e| e.id());
        // Vectors from a different model are not comparable with this embedder's: start over.
        let previous = previous.filter(|p| want_model.is_none() || p.model == want_model);
        let model = want_model.or_else(|| previous.as_ref().and_then(|p| p.model.clone()));
        let mut old: HashMap<PathBuf, FileEntry> = previous
            .map(|p| p.entries.into_iter().map(|e| (e.path.clone(), e)).collect())
            .unwrap_or_default();
        let mut stats = RefreshStats::default();
        let mut entries = Vec::with_capacity(files.len());
        for path in files {
            let st = stamp(&path);
            match old.remove(&path) {
                Some(e)
                    if e.stamp == st
                        && (emb.is_none() || e.chunks.iter().all(|c| c.vec.is_some())) =>
                {
                    stats.reused += 1;
                    entries.push(e);
                }
                _ => {
                    stats.read += 1;
                    entries.push(read_entry(&path, st, emb)?);
                }
            }
        }
        stats.removed = old.len();
        Ok((Self::assemble(entries, model), stats))
    }

    /// Number of indexed passages.
    pub fn len(&self) -> usize {
        self.passages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.passages.is_empty()
    }

    fn chunk(&self, id: u64) -> (&FileEntry, &Chunk) {
        let (ei, ci) = self.passages[id as usize];
        (&self.entries[ei], &self.entries[ei].chunks[ci])
    }

    /// The best `n` passages for `query`, best first. A query with no searchable term is an error.
    pub fn query(&self, query: &str, n: usize) -> Result<Vec<Hit>, String> {
        let q: Vec<String> = crate::lexical::tokenize(query);
        if q.is_empty() {
            return Err("query has no searchable term (need 2+ alphanumeric characters)".into());
        }
        if self.passages.is_empty() {
            return Ok(Vec::new());
        }
        let n_docs = self.passages.len() as u32;
        let avgdl = (0..n_docs as u64)
            .map(|id| self.chunk(id).1.len as f32)
            .sum::<f32>()
            / self.passages.len() as f32;
        let mut scores: HashMap<u64, f32> = HashMap::new();
        for term in &q {
            let Some(list) = self.postings.get(term) else {
                continue;
            };
            let df = list.len() as f32;
            for &(doc, tf) in list {
                let s = iotadb_bm25::term(
                    tf as f32,
                    df,
                    n_docs as f32,
                    self.chunk(doc).1.len as f32,
                    avgdl,
                    iotadb_bm25::Params::default(),
                );
                *scores.entry(doc).or_insert(0.0) += s;
            }
        }
        let mut ranked: Vec<(u64, f32)> = scores.into_iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        Ok(ranked
            .into_iter()
            .take(n)
            .map(|(id, score)| {
                let (file, c) = self.chunk(id);
                Hit {
                    path: file.path.clone(),
                    first_line: c.first_line,
                    last_line: c.last_line,
                    score,
                    snippet: c.snippet.clone(),
                }
            })
            .collect())
    }

    /// Hybrid search: BM25 and embedding similarity (cosine) rankings fused with reciprocal rank fusion. Passages
    /// without a vector take part only in the BM25 arm. `score` is the fused RRF score.
    #[cfg(feature = "native")]
    pub fn query_hybrid(
        &self,
        query: &str,
        n: usize,
        emb: &dyn Embedder,
    ) -> Result<Vec<Hit>, String> {
        let lexical = self.query(query, self.passages.len().max(1))?;
        // Map lexical hits back to passage ids by (path, first_line).
        let mut by_key: HashMap<(&Path, usize), u64> = HashMap::new();
        for id in 0..self.passages.len() as u64 {
            let (f, c) = self.chunk(id);
            by_key.insert((f.path.as_path(), c.first_line), id);
        }
        let bm25_ids: Vec<u64> = lexical
            .iter()
            .filter_map(|h| by_key.get(&(h.path.as_path(), h.first_line)).copied())
            .collect();
        let qv = emb
            .embed(&[query.to_string()])?
            .into_iter()
            .next()
            .ok_or("embedder returned no vector for the query")?;
        let mut sims: Vec<(u64, f32)> = (0..self.passages.len() as u64)
            .filter_map(|id| self.chunk(id).1.vec.as_ref().map(|v| (id, cosine(&qv, v))))
            .filter(|(_, s)| *s > 0.0)
            .collect();
        sims.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let vec_ids: Vec<u64> = sims.iter().map(|(id, _)| *id).collect();
        let mut fused = crate::rrf::rrf_fuse(&[&bm25_ids, &vec_ids], crate::rrf::DEFAULT_K);
        fused.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        Ok(fused
            .into_iter()
            .take(n)
            .map(|(id, score)| {
                let (file, c) = self.chunk(id);
                Hit {
                    path: file.path.clone(),
                    first_line: c.first_line,
                    last_line: c.last_line,
                    score: score as f32,
                    snippet: c.snippet.clone(),
                }
            })
            .collect())
    }
}

/// Build an index of `root` in memory, search it, and return the best `n` passages. For repeated queries use
/// [`search_folder_cached`] or [`crate::folder_ix::Engine`].
pub fn search_folder(root: &Path, query: &str, n: usize) -> Result<Vec<Hit>, String> {
    // Reject an unusable query before walking anything.
    if crate::lexical::tokenize(query).is_empty() {
        return Err("query has no searchable term (need 2+ alphanumeric characters)".into());
    }
    crate::folder_ix::Engine::open(root, false)?.query(query, n)
}

/// The exact arm: every line of every file in `root` that matches the tregex `pattern`, as one-line hits in file
/// order, at most `n`. `score` is 0 (an exact match has no rank).
pub fn grep_folder(root: &Path, pattern: &str, n: usize) -> Result<Vec<Hit>, String> {
    let re = apeiron::map::hashtrinity::tregex::Regex::new(pattern)?;
    let mut hits = Vec::new();
    'files: for path in listing(root)? {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            if re.is_match(line.as_bytes()) {
                hits.push(Hit {
                    path: path.clone(),
                    first_line: i + 1,
                    last_line: i + 1,
                    score: 0.0,
                    snippet: line.trim().chars().take(160).collect(),
                });
                if hits.len() >= n {
                    break 'files;
                }
            }
        }
    }
    Ok(hits)
}

/// Where `root`'s saved index lives: `$WEBFOLD_CACHE_DIR`, `$XDG_CACHE_HOME/webfold` or `~/.cache/webfold`, never inside the
/// searched folder. The name is a hash of the canonical path.
fn cache_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("WEBFOLD_CACHE_DIR") {
        return Some(PathBuf::from(d));
    }
    if let Some(d) = std::env::var_os("XDG_CACHE_HOME") {
        return Some(PathBuf::from(d).join("webfold"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache").join("webfold"))
}

pub(crate) fn cache_file(root: &Path) -> Option<PathBuf> {
    let canon = fs::canonicalize(root).ok()?;
    // FNV-1a of the canonical path: a stable file name, not a security boundary.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in canon.as_os_str().as_encoded_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    Some(cache_dir()?.join("folder").join(format!("{h:016x}.json")))
}

#[cfg(feature = "native")]
mod persist {
    use super::*;
    use serde_json::{json, Value};

    const VERSION: u64 = 3;

    fn to_json(ix: &Index, root: &Path) -> Value {
        let files: Vec<Value> = ix
            .entries
            .iter()
            .map(|e| {
                let chunks: Vec<Value> = e
                    .chunks
                    .iter()
                    .map(|c| json!([c.first_line, c.last_line, c.len, c.snippet, c.terms, c.vec]))
                    .collect();
                json!([
                    e.path.display().to_string(),
                    e.stamp.0,
                    e.stamp.1.to_string(),
                    chunks
                ])
            })
            .collect();
        json!({ "version": VERSION, "root": root.display().to_string(), "model": ix.model, "files": files })
    }

    fn from_json(v: &Value, root: &Path) -> Option<Index> {
        if v.get("version")?.as_u64()? != VERSION
            || v.get("root")?.as_str()? != root.display().to_string()
        {
            return None;
        }
        let entries = v
            .get("files")?
            .as_array()?
            .iter()
            .map(|f| {
                let a = f.as_array()?;
                let chunks = a
                    .get(3)?
                    .as_array()?
                    .iter()
                    .map(|c| {
                        let c = c.as_array()?;
                        Some(Chunk {
                            first_line: c.first()?.as_u64()? as usize,
                            last_line: c.get(1)?.as_u64()? as usize,
                            len: c.get(2)?.as_u64()? as u32,
                            snippet: c.get(3)?.as_str()?.to_string(),
                            terms: serde_json::from_value(c.get(4)?.clone()).ok()?,
                            vec: match c.get(5)? {
                                Value::Null => None,
                                v => Some(serde_json::from_value(v.clone()).ok()?),
                            },
                        })
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(FileEntry {
                    path: PathBuf::from(a.first()?.as_str()?),
                    stamp: (a.get(1)?.as_u64()?, a.get(2)?.as_str()?.parse().ok()?),
                    chunks,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let model = v.get("model").and_then(|m| m.as_str()).map(str::to_string);
        Some(Index::assemble(entries, model))
    }

    /// Refresh the saved index for `root` (or build one), save it if anything changed (best effort), and return it
    /// with what the refresh did.
    pub fn load_or_build(
        root: &Path,
        emb: Option<&dyn Embedder>,
    ) -> Result<(Index, RefreshStats), String> {
        let file = cache_file(root);
        let previous = file.as_ref().and_then(|f| {
            fs::read_to_string(f)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| from_json(&v, root))
        });
        let had_previous = previous.is_some();
        let (ix, stats) = Index::refresh(previous, root, emb)?;
        if let Some(f) = &file {
            if !had_previous || stats.read > 0 || stats.removed > 0 {
                if let Some(dir) = f.parent() {
                    let _ = fs::create_dir_all(dir);
                }
                let tmp = f.with_extension("tmp");
                if fs::write(&tmp, to_json(&ix, root).to_string()).is_ok() {
                    let _ = fs::rename(&tmp, f);
                }
            }
        }
        Ok((ix, stats))
    }
}

/// Hybrid (BM25 + embedding) search over a saved index. New and changed passages are embedded with `emb`; unchanged
/// files keep their saved vectors. The index is rebuilt from scratch when `emb` identifies a different model than
/// the one the saved vectors came from. Embedding failures are errors, not a silent fall-back to BM25.
#[cfg(feature = "native")]
pub fn search_folder_hybrid_cached(
    root: &Path,
    query: &str,
    n: usize,
    emb: &dyn Embedder,
) -> Result<(Vec<Hit>, RefreshStats), String> {
    if crate::lexical::tokenize(query).is_empty() {
        return Err("query has no searchable term (need 2+ alphanumeric characters)".into());
    }
    let (ix, stats) = persist::load_or_build(root, Some(emb))?;
    Ok((ix.query_hybrid(query, n, emb)?, stats))
}

/// Like [`search_folder`], but keeps a saved index (under `$WEBFOLD_CACHE_DIR`, `$XDG_CACHE_HOME/webfold` or
/// `~/.cache/webfold`), memory-maps it, and re-reads only the files that changed since it was saved. Returns the hits and
/// what the refresh did.
pub fn search_folder_cached(
    root: &Path,
    query: &str,
    n: usize,
) -> Result<(Vec<Hit>, RefreshStats), String> {
    if crate::lexical::tokenize(query).is_empty() {
        return Err("query has no searchable term (need 2+ alphanumeric characters)".into());
    }
    let engine = crate::folder_ix::Engine::open(root, true)?;
    Ok((engine.query(query, n)?, engine.stats()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("webfold-folder-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// One cache directory for every test in the process (the environment is process-global); each test's root
    /// has its own cache file, so sharing it is safe.
    fn use_test_cache() {
        static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        let d = DIR.get_or_init(|| scratch("sharedcache"));
        std::env::set_var("WEBFOLD_CACHE_DIR", d);
    }

    #[test]
    fn ranks_the_passage_that_holds_the_rarer_terms() {
        let d = scratch("rank");
        fs::write(
            d.join("a.rs"),
            "fn rotate_wal_segment() {\n  // rotate the segment\n}\n",
        )
        .unwrap();
        fs::write(d.join("b.rs"), "fn unrelated() {}\nfn other() {}\n").unwrap();
        let hits = search_folder(&d, "rotate wal segment", 5).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].path.ends_with("a.rs"));
        assert_eq!((hits[0].first_line, hits[0].last_line), (1, 3));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn skips_ignored_directories_and_symlinks() {
        let d = scratch("skip");
        fs::create_dir_all(d.join("target")).unwrap();
        fs::write(d.join("target/x.txt"), "needle needle").unwrap();
        fs::write(d.join("real.txt"), "haystack only").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(d.join("target/x.txt"), d.join("link.txt")).unwrap();
        assert!(search_folder(&d, "needle", 5).unwrap().is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn long_files_are_split_into_line_ranges() {
        let d = scratch("split");
        let mut body = String::new();
        for i in 0..60 {
            body.push_str(&format!("filler line {i}\n"));
        }
        body.push_str("zebra quagga\n");
        fs::write(d.join("big.txt"), body).unwrap();
        let hits = search_folder(&d, "quagga", 3).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].first_line, 51);
        assert_eq!(hits[0].last_line, 61);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_query_without_terms_is_an_error() {
        assert!(search_folder(Path::new("."), "a", 3).is_err());
        assert!(search_folder(Path::new("/definitely/not/here"), "needle", 3).is_err());
    }

    #[test]
    fn grep_finds_exact_lines_with_a_regex() {
        let d = scratch("grep");
        fs::write(d.join("a.txt"), "id=42\nname=x\nid=7\n").unwrap();
        let hits = grep_folder(&d, "id=\\d+", 10).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!((hits[0].first_line, hits[1].first_line), (1, 3));
        assert!(
            grep_folder(&d, "\\", 10).is_err(),
            "a dangling escape is an error"
        );
        let _ = fs::remove_dir_all(&d);
    }

    #[cfg(feature = "native")]
    #[test]
    fn a_saved_index_rereads_only_the_files_that_changed() {
        let d = scratch("cache");
        use_test_cache();
        fs::write(d.join("a.txt"), "alpha beta\n").unwrap();
        fs::write(d.join("b.txt"), "omega\n").unwrap();
        let (hits, st) = search_folder_cached(&d, "alpha", 3).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!((st.reused, st.read, st.removed), (0, 2, 0));
        let (_, st) = search_folder_cached(&d, "alpha", 3).unwrap();
        assert_eq!((st.reused, st.read, st.removed), (2, 0, 0));
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(d.join("a.txt"), "gamma delta extra\n").unwrap();
        fs::write(d.join("c.txt"), "sigma\n").unwrap();
        fs::remove_file(d.join("b.txt")).unwrap();
        let (hits, st) = search_folder_cached(&d, "gamma", 3).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].path.ends_with("a.txt"));
        assert_eq!((st.reused, st.read, st.removed), (0, 2, 1));
        assert!(search_folder_cached(&d, "alpha", 3).unwrap().0.is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    /// Embeds text as counts of two marker words, so "semantic" similarity is predictable.
    #[cfg(feature = "native")]
    struct Fake;
    #[cfg(feature = "native")]
    impl crate::embed::Embedder for Fake {
        fn id(&self) -> String {
            "fake".into()
        }
        fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
            Ok(texts
                .iter()
                .map(|t| {
                    let t = t.to_lowercase();
                    let cats = t.matches("cat").count() + t.matches("feline").count();
                    let cars = t.matches("car").count() + t.matches("vehicle").count();
                    vec![cats as f32, cars as f32 + 0.001]
                })
                .collect())
        }
    }

    #[cfg(feature = "native")]
    #[test]
    fn hybrid_search_finds_a_passage_that_shares_no_query_word() {
        let d = scratch("hybrid");
        use_test_cache();
        fs::write(d.join("a.txt"), "the feline sat quietly\n").unwrap();
        fs::write(d.join("b.txt"), "a vehicle drove past\n").unwrap();
        // BM25 alone finds nothing for "cat": no passage contains the word.
        assert!(search_folder_cached(&d, "cat", 3).unwrap().0.is_empty());
        let (hits, st) = search_folder_hybrid_cached(&d, "cat", 3, &Fake).unwrap();
        assert!(hits[0].path.ends_with("a.txt"), "{hits:?}");
        assert_eq!((st.reused, st.read), (0, 2));
        // The plain BM25 call above saved vector-less entries; the hybrid call re-read them to embed.
        let (_, st) = search_folder_hybrid_cached(&d, "cat", 3, &Fake).unwrap();
        assert_eq!((st.reused, st.read), (2, 0));
        let _ = fs::remove_dir_all(&d);
    }
}
