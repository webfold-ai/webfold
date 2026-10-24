//! Ranked passage search over a local folder: walk, split into line windows, BM25.
//!
//! The local-folder counterpart of [`crate::crawl_index`]: nothing is fetched, nothing leaves the machine, and the
//! walk never follows a symlink. Files are split into [`WINDOW`]-line passages and scored with
//! [`crate::postings`]' BM25, so a hit is a `path:first-last` range, not a whole file.
//!
//! Bounds (each is a refusal to read more, not an error): [`MAX_FILE_BYTES`] per file, [`MAX_FILES`] files, and
//! directories named in [`SKIP_DIRS`] are not entered. Non-UTF-8 files are skipped.

use crate::postings::{bm25_term, Bm25Params, Postings};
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

/// Search `root` for `query` and return the best `n` passages, best first. An empty query, or one with no
/// searchable term, is an error rather than an empty success.
pub fn search_folder(root: &Path, query: &str, n: usize) -> Result<Vec<Hit>, String> {
    let q: Vec<String> = tokens(query).collect();
    if q.is_empty() {
        return Err("query has no searchable term (need 2+ alphanumeric characters)".into());
    }
    if !root.is_dir() {
        return Err(format!("{} is not a directory", root.display()));
    }
    let mut files = Vec::new();
    collect_files(root, &mut files);

    let mut passages: Vec<Passage> = Vec::new();
    let mut postings = Postings::new();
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
                postings.insert(&t, id, f);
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
    if passages.is_empty() {
        return Ok(Vec::new());
    }
    let n_docs = passages.len() as u32;
    let avgdl = passages.iter().map(|p| p.len as f32).sum::<f32>() / passages.len() as f32;
    let mut scores: HashMap<u64, f32> = HashMap::new();
    for term in &q {
        let list = postings.get(term);
        let df = list.len() as f32;
        for p in list {
            let s = bm25_term(
                p.term_freq as f32,
                df,
                n_docs,
                passages[p.doc_id as usize].len,
                avgdl,
                Bm25Params::default(),
            );
            *scores.entry(p.doc_id).or_insert(0.0) += s;
        }
    }
    let mut ranked: Vec<(u64, f32)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(ranked
        .into_iter()
        .take(n)
        .map(|(id, score)| {
            let p = &passages[id as usize];
            Hit {
                path: files[p.path].clone(),
                first_line: p.first_line,
                last_line: p.last_line,
                score,
                snippet: p.snippet.clone(),
            }
        })
        .collect())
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
}
