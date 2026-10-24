//! Ranked passage search over a local folder: walk, split into line windows, BM25.
//!
//! The local-folder counterpart of [`crate::crawl_index`]: nothing is fetched, nothing leaves the machine, and the
//! walk never follows a symlink. Files are split into [`WINDOW`]-line passages and scored with
//! [`crate::postings`]' BM25, so a hit is a `path:first-last` range, not a whole file.
//!
//! [`Index`] is built once and can be saved under the user cache directory (never inside the searched folder). On the
//! next use only files whose size or mtime changed are re-read; unchanged files, and their passages, are reused. [`grep_folder`] is the exact arm: hashtrinity's `tregex`
//! over each line, for patterns BM25 cannot express.
//!
//! Bounds (each is a refusal to read more, not an error): [`MAX_FILE_BYTES`] per file, [`MAX_FILES`] files, and
//! directories named in [`SKIP_DIRS`] are not entered. Non-UTF-8 files are skipped.

use crate::postings::{bm25_term, Bm25Params};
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

fn tokens(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.chars().count() >= 2)
        .map(str::to_lowercase)
}

fn collect_files(root: &Path, out: &mut Vec<PathBuf>) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                let name = entry.file_name();
                if !SKIP_DIRS.iter().any(|s| name == *s) {
                    stack.push(entry.path());
                }
            } else if ft.is_file() && meta.len() <= MAX_FILE_BYTES {
                if out.len() >= MAX_FILES {
                    return;
                }
                out.push(entry.path());
            }
        }
    }
}

/// (size, mtime in nanoseconds since the epoch) of a file, the stamp that decides whether a saved index is still valid.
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
}

/// One indexed file: its path, the (size, mtime) stamp it was read at, and its passages.
#[derive(Debug, Clone, PartialEq)]
struct FileEntry {
    path: PathBuf,
    stamp: (u64, u128),
    chunks: Vec<Chunk>,
}

fn read_entry(path: &Path, stamp: (u64, u128)) -> FileEntry {
    let mut chunks = Vec::new();
    if let Ok(text) = fs::read_to_string(path) {
        let lines: Vec<&str> = text.lines().collect();
        for (w, chunk) in lines.chunks(WINDOW).enumerate() {
            let mut tf: HashMap<String, u32> = HashMap::new();
            let mut len = 0u32;
            for line in chunk {
                for t in tokens(line) {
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
            chunks.push(Chunk {
                first_line: w * WINDOW + 1,
                last_line: w * WINDOW + chunk.len(),
                len,
                snippet,
                terms,
            });
        }
    }
    FileEntry {
        path: path.to_path_buf(),
        stamp,
        chunks,
    }
}

/// What a refresh did: files reused as they were, files (re)read, and files that disappeared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RefreshStats {
    pub reused: usize,
    pub read: usize,
    pub removed: usize,
}

/// A searchable index of one folder: per-file passages plus an inverted index assembled from them.
#[derive(Debug, Clone, PartialEq)]
pub struct Index {
    entries: Vec<FileEntry>,
    /// (entry index, chunk index) per passage id.
    passages: Vec<(usize, usize)>,
    postings: HashMap<String, Vec<(u64, u32)>>,
}

impl Index {
    fn assemble(entries: Vec<FileEntry>) -> Self {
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
            passages,
            postings,
        }
    }

    /// Walk `root` and index every readable text file.
    pub fn build(root: &Path) -> Result<Self, String> {
        Ok(Self::refresh(None, root)?.0)
    }

    /// Bring `previous` (or nothing) up to date with `root`: files whose size and mtime are unchanged keep their
    /// passages; new and changed files are read; vanished files are dropped.
    pub fn refresh(previous: Option<Index>, root: &Path) -> Result<(Self, RefreshStats), String> {
        let files = listing(root)?;
        let mut old: HashMap<PathBuf, FileEntry> = previous
            .map(|p| p.entries.into_iter().map(|e| (e.path.clone(), e)).collect())
            .unwrap_or_default();
        let mut stats = RefreshStats::default();
        let mut entries = Vec::with_capacity(files.len());
        for path in files {
            let st = stamp(&path);
            match old.remove(&path) {
                Some(e) if e.stamp == st => {
                    stats.reused += 1;
                    entries.push(e);
                }
                _ => {
                    stats.read += 1;
                    entries.push(read_entry(&path, st));
                }
            }
        }
        stats.removed = old.len();
        Ok((Self::assemble(entries), stats))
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
        let q: Vec<String> = tokens(query).collect();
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
                let s = bm25_term(
                    tf as f32,
                    df,
                    n_docs,
                    self.chunk(doc).1.len,
                    avgdl,
                    Bm25Params::default(),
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
}

/// Build an index of `root`, search it, and return the best `n` passages. For repeated queries use
/// [`Index::build`] once, or [`search_folder_cached`].
pub fn search_folder(root: &Path, query: &str, n: usize) -> Result<Vec<Hit>, String> {
    // Reject an unusable query before walking anything.
    if tokens(query).next().is_none() {
        return Err("query has no searchable term (need 2+ alphanumeric characters)".into());
    }
    Index::build(root)?.query(query, n)
}

/// The exact arm: every line of every file in `root` that matches the tregex `pattern`, as one-line hits in file
/// order, at most `n`. `score` is 0 (an exact match has no rank).
pub fn grep_folder(root: &Path, pattern: &str, n: usize) -> Result<Vec<Hit>, String> {
    let re = hashtrinity::tregex::Regex::new(pattern)?;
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

#[cfg(feature = "native")]
mod persist {
    use super::*;
    use serde_json::{json, Value};

    const VERSION: u64 = 2;

    fn cache_dir() -> Option<PathBuf> {
        if let Some(d) = std::env::var_os("WEBFOLD_CACHE_DIR") {
            return Some(PathBuf::from(d));
        }
        if let Some(d) = std::env::var_os("XDG_CACHE_HOME") {
            return Some(PathBuf::from(d).join("webfold"));
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache").join("webfold"))
    }

    fn cache_file(root: &Path) -> Option<PathBuf> {
        let canon = fs::canonicalize(root).ok()?;
        // FNV-1a of the canonical path: a stable file name, not a security boundary.
        let mut h: u64 = 0xcbf29ce484222325;
        for b in canon.as_os_str().as_encoded_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x100000001b3);
        }
        Some(cache_dir()?.join("folder").join(format!("{h:016x}.json")))
    }

    fn to_json(ix: &Index, root: &Path) -> Value {
        let files: Vec<Value> = ix
            .entries
            .iter()
            .map(|e| {
                let chunks: Vec<Value> = e
                    .chunks
                    .iter()
                    .map(|c| json!([c.first_line, c.last_line, c.len, c.snippet, c.terms]))
                    .collect();
                json!([
                    e.path.display().to_string(),
                    e.stamp.0,
                    e.stamp.1.to_string(),
                    chunks
                ])
            })
            .collect();
        json!({ "version": VERSION, "root": root.display().to_string(), "files": files })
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
        Some(Index::assemble(entries))
    }

    /// Refresh the saved index for `root` (or build one), save it if anything changed (best effort), and return it
    /// with what the refresh did.
    pub fn load_or_build(root: &Path) -> Result<(Index, RefreshStats), String> {
        let file = cache_file(root);
        let previous = file.as_ref().and_then(|f| {
            fs::read_to_string(f)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| from_json(&v, root))
        });
        let had_previous = previous.is_some();
        let (ix, stats) = Index::refresh(previous, root)?;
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

/// Like [`search_folder`], but keeps a saved index (under `$WEBFOLD_CACHE_DIR`, `$XDG_CACHE_HOME/webfold` or
/// `~/.cache/webfold`) and re-reads only the files that changed since it was saved. Returns the hits and what the
/// refresh did.
#[cfg(feature = "native")]
pub fn search_folder_cached(
    root: &Path,
    query: &str,
    n: usize,
) -> Result<(Vec<Hit>, RefreshStats), String> {
    if tokens(query).next().is_none() {
        return Err("query has no searchable term (need 2+ alphanumeric characters)".into());
    }
    let (ix, stats) = persist::load_or_build(root)?;
    Ok((ix.query(query, n)?, stats))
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
        let cache = scratch("cachedir");
        std::env::set_var("WEBFOLD_CACHE_DIR", &cache);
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
        let _ = fs::remove_dir_all(&cache);
    }
}
