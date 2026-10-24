//! Ranked passage search over a local folder: walk, split into line windows, BM25.
//!
//! The local-folder counterpart of [`crate::crawl_index`]: nothing is fetched, nothing leaves the machine, and the
//! walk never follows a symlink. Files are split into [`WINDOW`]-line passages and scored with
//! [`crate::postings`]' BM25, so a hit is a `path:first-last` range, not a whole file.
//!
//! [`Index`] is built once and can be saved under the user cache directory (never inside the searched folder) and
//! reused while every file's size and mtime are unchanged. [`grep_folder`] is the exact arm: hashtrinity's `tregex`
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

#[derive(Debug, Clone, PartialEq)]
struct Passage {
    path: usize,
    first_line: usize,
    last_line: usize,
    len: u32,
    snippet: String,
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
#[derive(Debug, Clone, PartialEq)]
pub struct Index {
    files: Vec<PathBuf>,
    stamps: Vec<(u64, u128)>,
    passages: Vec<Passage>,
    postings: HashMap<String, Vec<(u64, u32)>>,
}

impl Index {
    /// Walk `root` and index every readable text file.
    pub fn build(root: &Path) -> Result<Self, String> {
        let files = listing(root)?;
        let stamps: Vec<_> = files.iter().map(|f| stamp(f)).collect();
        let mut passages: Vec<Passage> = Vec::new();
        let mut postings: HashMap<String, Vec<(u64, u32)>> = HashMap::new();
        for (fi, path) in files.iter().enumerate() {
            let Ok(text) = fs::read_to_string(path) else {
                continue;
            };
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
                let id = passages.len() as u64;
                for (t, f) in tf {
                    postings.entry(t).or_default().push((id, f));
                }
                let snippet = chunk
                    .iter()
                    .find(|l| !l.trim().is_empty())
                    .map(|l| l.trim().chars().take(160).collect())
                    .unwrap_or_default();
                passages.push(Passage {
                    path: fi,
                    first_line: w * WINDOW + 1,
                    last_line: w * WINDOW + chunk.len(),
                    len,
                    snippet,
                });
            }
        }
        Ok(Self {
            files,
            stamps,
            passages,
            postings,
        })
    }

    /// Number of indexed passages.
    pub fn len(&self) -> usize {
        self.passages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.passages.is_empty()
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
        let avgdl =
            self.passages.iter().map(|p| p.len as f32).sum::<f32>() / self.passages.len() as f32;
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
                    self.passages[doc as usize].len,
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
                let p = &self.passages[id as usize];
                Hit {
                    path: self.files[p.path].clone(),
                    first_line: p.first_line,
                    last_line: p.last_line,
                    score,
                    snippet: p.snippet.clone(),
                }
            })
            .collect())
    }

    /// True while every file in `root` still has the size and mtime this index recorded.
    fn is_current(&self, root: &Path) -> bool {
        match listing(root) {
            Ok(files) => {
                files == self.files && files.iter().zip(&self.stamps).all(|(f, s)| stamp(f) == *s)
            }
            Err(_) => false,
        }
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
        json!({
            "version": 1,
            "root": root.display().to_string(),
            "files": ix.files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
            "stamps": ix.stamps.iter().map(|(s, m)| json!([s, m.to_string()])).collect::<Vec<_>>(),
            "passages": ix.passages.iter().map(|p| json!([p.path, p.first_line, p.last_line, p.len, p.snippet])).collect::<Vec<_>>(),
            "postings": ix.postings,
        })
    }

    fn from_json(v: &Value, root: &Path) -> Option<Index> {
        if v.get("version")?.as_u64()? != 1
            || v.get("root")?.as_str()? != root.display().to_string()
        {
            return None;
        }
        let files = v
            .get("files")?
            .as_array()?
            .iter()
            .map(|f| f.as_str().map(PathBuf::from))
            .collect::<Option<Vec<_>>>()?;
        let stamps = v
            .get("stamps")?
            .as_array()?
            .iter()
            .map(|s| {
                let a = s.as_array()?;
                Some((
                    a.first()?.as_u64()?,
                    a.get(1)?.as_str()?.parse::<u128>().ok()?,
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        let passages = v
            .get("passages")?
            .as_array()?
            .iter()
            .map(|p| {
                let a = p.as_array()?;
                Some(Passage {
                    path: a.first()?.as_u64()? as usize,
                    first_line: a.get(1)?.as_u64()? as usize,
                    last_line: a.get(2)?.as_u64()? as usize,
                    len: a.get(3)?.as_u64()? as u32,
                    snippet: a.get(4)?.as_str()?.to_string(),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let postings: HashMap<String, Vec<(u64, u32)>> =
            serde_json::from_value(v.get("postings")?.clone()).ok()?;
        if files.len() != stamps.len() || passages.iter().any(|p| p.path >= files.len()) {
            return None;
        }
        let n = passages.len() as u64;
        if postings.values().flatten().any(|&(d, _)| d >= n) {
            return None;
        }
        Some(Index {
            files,
            stamps,
            passages,
            postings,
        })
    }

    /// The saved index for `root` if one exists and every file is unchanged; otherwise build, save (best effort)
    /// and return a fresh one. The second value is true when the saved index was reused.
    pub fn load_or_build(root: &Path) -> Result<(Index, bool), String> {
        let file = cache_file(root);
        if let Some(f) = &file {
            if let Some(ix) = fs::read_to_string(f)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| from_json(&v, root))
            {
                if ix.is_current(root) {
                    return Ok((ix, true));
                }
            }
        }
        let ix = Index::build(root)?;
        if let Some(f) = &file {
            if let Some(dir) = f.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let tmp = f.with_extension("tmp");
            if fs::write(&tmp, to_json(&ix, root).to_string()).is_ok() {
                let _ = fs::rename(&tmp, f);
            }
        }
        Ok((ix, false))
    }
}

/// Like [`search_folder`], but reuses a saved index (under `$WEBFOLD_CACHE_DIR`, `$XDG_CACHE_HOME/webfold` or
/// `~/.cache/webfold`) while the folder is unchanged. Returns the hits and whether the saved index was reused.
#[cfg(feature = "native")]
pub fn search_folder_cached(
    root: &Path,
    query: &str,
    n: usize,
) -> Result<(Vec<Hit>, bool), String> {
    if tokens(query).next().is_none() {
        return Err("query has no searchable term (need 2+ alphanumeric characters)".into());
    }
    let (ix, reused) = persist::load_or_build(root)?;
    Ok((ix.query(query, n)?, reused))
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
    fn a_saved_index_is_reused_until_a_file_changes() {
        let d = scratch("cache");
        let cache = scratch("cachedir");
        std::env::set_var("WEBFOLD_CACHE_DIR", &cache);
        fs::write(d.join("a.txt"), "alpha beta\n").unwrap();
        let (hits, reused) = search_folder_cached(&d, "alpha", 3).unwrap();
        assert_eq!((hits.len(), reused), (1, false));
        let (_, reused) = search_folder_cached(&d, "alpha", 3).unwrap();
        assert!(reused, "an unchanged folder reuses the saved index");
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(d.join("a.txt"), "gamma delta extra\n").unwrap();
        let (hits, reused) = search_folder_cached(&d, "gamma", 3).unwrap();
        assert_eq!((hits.len(), reused), (1, false));
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&cache);
    }
}
