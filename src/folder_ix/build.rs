//! Building the saved folder index: the walk, tokenising with positions, reading files in parallel, and decoding the
//! files an older index already holds so a refresh re-reads only what changed.

use super::{Reader, RefreshStats};
use crate::folder::{MAX_FILES, MAX_FILE_BYTES, SKIP_DIRS, WINDOW};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// One file found by the walk, with the stamp that decides whether a saved index still describes it.
#[derive(Debug, Clone)]
pub(crate) struct Walked {
    pub path: PathBuf,
    /// Path below the walked root, as UTF-8 (a file whose name is not UTF-8 is not indexed).
    pub rel: String,
    pub size: u64,
    pub mtime: u128,
}

/// Every regular file below `root` (never through a symlink, never into [`SKIP_DIRS`], at most [`MAX_FILES`] files
/// of at most [`MAX_FILE_BYTES`]), in a fixed order: each directory's entries sorted by name, depth first.
pub(crate) fn walk(root: &Path) -> Result<Vec<Walked>, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a directory", root.display()));
    }
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_cached_key(|e| e.file_name());
        for entry in entries {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                let name = entry.file_name();
                if !SKIP_DIRS.iter().any(|s| name == *s) {
                    stack.push(entry.path());
                }
            } else if ft.is_file() {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.len() > MAX_FILE_BYTES {
                    continue;
                }
                if out.len() >= MAX_FILES {
                    return Ok(out);
                }
                let path = entry.path();
                let Some(rel) = path.strip_prefix(root).ok().and_then(Path::to_str) else {
                    continue;
                };
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                out.push(Walked {
                    rel: rel.to_string(),
                    path,
                    size: meta.len(),
                    mtime,
                });
            }
        }
    }
    Ok(out)
}

/// Call `f(position, token)` for every searchable token of `text`: maximal runs of alphanumeric characters,
/// lower-cased, of two or more characters. Positions count every run, so a dropped one-character run still occupies
/// a position and an exact phrase is measured in the text's own words. `pos` carries on across calls (lines).
pub(crate) fn for_each_token(text: &str, pos: &mut u32, mut f: impl FnMut(u32, String)) {
    for run in text.split(|c: char| !c.is_alphanumeric()) {
        if run.is_empty() {
            continue;
        }
        let p = *pos;
        *pos += 1;
        if run.chars().nth(1).is_some() {
            f(p, run.to_lowercase());
        }
    }
}

/// One passage of one file: its line range, its length in searchable tokens, its snippet and, per term (sorted), the
/// positions the term occurs at.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChunkData {
    pub first_line: u32,
    pub last_line: u32,
    pub len: u32,
    pub snippet: String,
    pub terms: Vec<(String, Vec<u32>)>,
}

/// One indexed file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FileData {
    pub rel: String,
    pub size: u64,
    pub mtime: u128,
    pub chunks: Vec<ChunkData>,
}

/// Read and tokenise one file into [`WINDOW`]-line passages. A file that cannot be read as UTF-8 has no passages.
pub(crate) fn read_file(w: &Walked) -> FileData {
    let mut chunks = Vec::new();
    if let Ok(text) = fs::read_to_string(&w.path) {
        let lines: Vec<&str> = text.lines().collect();
        for (i, chunk) in lines.chunks(WINDOW).enumerate() {
            let mut terms: HashMap<String, Vec<u32>> = HashMap::new();
            let (mut pos, mut len) = (0u32, 0u32);
            for line in chunk {
                for_each_token(line, &mut pos, |p, t| {
                    len += 1;
                    terms.entry(t).or_default().push(p);
                });
            }
            if len == 0 {
                continue;
            }
            let snippet = chunk
                .iter()
                .find(|l| !l.trim().is_empty())
                .map(|l| l.trim().chars().take(160).collect())
                .unwrap_or_default();
            let mut terms: Vec<_> = terms.into_iter().collect();
            terms.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            chunks.push(ChunkData {
                first_line: (i * WINDOW + 1) as u32,
                last_line: (i * WINDOW + chunk.len()) as u32,
                len,
                snippet,
                terms,
            });
        }
    }
    FileData {
        rel: w.rel.clone(),
        size: w.size,
        mtime: w.mtime,
        chunks,
    }
}

/// Read every file in `todo` on all cores; results come back in `todo`'s order.
fn read_parallel(todo: &[&Walked]) -> Vec<FileData> {
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8)
        .min(todo.len().max(1));
    if threads <= 1 {
        return todo.iter().map(|w| read_file(w)).collect();
    }
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<FileData>>> = todo.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(w) = todo.get(i) else {
                    break;
                };
                let data = read_file(w);
                if let Ok(mut slot) = slots[i].lock() {
                    *slot = Some(data);
                }
            });
        }
    });
    todo.iter()
        .zip(slots)
        .map(|(w, slot)| {
            slot.into_inner()
                .ok()
                .flatten()
                .unwrap_or_else(|| read_file(w))
        })
        .collect()
}

/// Rebuild the per-file data of the files of `old` listed in `keep` (an index into `old`'s file table), from its
/// postings.
fn decode_files(old: &Reader<'_>, keep: &[usize]) -> Result<HashMap<usize, FileData>, String> {
    let mut want = vec![false; old.n_files];
    for &f in keep {
        want[f] = true;
    }
    let mut files: HashMap<usize, FileData> = HashMap::new();
    for &f in keep {
        let rec = old.file(f);
        let mut chunks = Vec::with_capacity(rec.n_chunks as usize);
        for c in rec.first_chunk..rec.first_chunk + rec.n_chunks {
            let rc = old.chunk(c as usize);
            chunks.push(ChunkData {
                first_line: rc.first_line,
                last_line: rc.last_line,
                len: rc.len,
                snippet: old.str_at(rc.snip_off, rc.snip_len).to_string(),
                terms: Vec::new(),
            });
        }
        files.insert(
            f,
            FileData {
                rel: old.str_at(rec.path_off, rec.path_len).to_string(),
                size: rec.size,
                mtime: rec.mtime,
                chunks,
            },
        );
    }
    for t in 0..old.n_terms {
        let (term, rec) = old.term_at(t);
        let postings = old.postings(&rec)?;
        for (doc, positions) in postings {
            let c = old.chunk(doc as usize);
            if !want.get(c.file as usize).copied().unwrap_or(false) {
                continue;
            }
            let file = files.get_mut(&(c.file as usize)).ok_or("corrupt index")?;
            let first = old.file(c.file as usize).first_chunk;
            let chunk = file
                .chunks
                .get_mut((doc - first) as usize)
                .ok_or("corrupt index")?;
            chunk.terms.push((term.to_string(), positions));
        }
    }
    Ok(files)
}

/// The per-file data for `walked`, taking unchanged files from `old` (same path, size and mtime) and reading the rest.
pub(crate) fn assemble(
    old: Option<&Reader<'_>>,
    walked: &[Walked],
) -> Result<(Vec<FileData>, RefreshStats), String> {
    let mut by_path: HashMap<&str, usize> = HashMap::new();
    if let Some(r) = old {
        for i in 0..r.n_files {
            let rec = r.file(i);
            by_path.insert(r.str_at(rec.path_off, rec.path_len), i);
        }
    }
    let mut stats = RefreshStats::default();
    let mut keep = Vec::new();
    // Per walked file: Some(old index) when reusable.
    let mut reuse: Vec<Option<usize>> = Vec::with_capacity(walked.len());
    let mut matched = 0usize;
    for w in walked {
        let hit = by_path.get(w.rel.as_str()).copied();
        if hit.is_some() {
            matched += 1;
        }
        let same = old.zip(hit).filter(|(r, i)| {
            let rec = r.file(*i);
            rec.size == w.size && rec.mtime == w.mtime
        });
        match same {
            Some((_, i)) => {
                keep.push(i);
                reuse.push(Some(i));
                stats.reused += 1;
            }
            None => {
                reuse.push(None);
                stats.read += 1;
            }
        }
    }
    stats.removed = by_path.len() - matched;
    let todo: Vec<&Walked> = walked
        .iter()
        .zip(&reuse)
        .filter(|(_, r)| r.is_none())
        .map(|(w, _)| w)
        .collect();
    let mut read = read_parallel(&todo).into_iter();
    let mut kept = match old {
        Some(r) if !keep.is_empty() => decode_files(r, &keep)?,
        _ => HashMap::new(),
    };
    let mut out = Vec::with_capacity(walked.len());
    for r in reuse {
        match r {
            Some(i) => out.push(kept.remove(&i).ok_or("corrupt index")?),
            None => out.push(read.next().ok_or("internal: missing file data")?),
        }
    }
    Ok((out, stats))
}
