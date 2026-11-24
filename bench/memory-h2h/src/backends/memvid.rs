//! memvid-core 2.0.140 (Apache-2.0) driven from Rust: BM25 over the `lex` (Tantivy) index in a single .mv2 file.
//! Frames are memvid's unit. `chunk` = 0 stores a whole document as one frame (the README example); `chunk` > 0 stores
//! word-boundary frames of about that many chars, uri `<doc id>#<n>`. Frame hits are folded to documents by best
//! frame (first occurrence in rank order = max score) before document-level metrics; the raw frame ranking is also
//! exposed through `query_frames`. `no_sketch` sets the documented per-query option that disables memvid's default
//! sketch pre-filter.
use std::path::PathBuf;
use std::time::Instant;

use memvid_core::{Memvid, PutOptions, SearchRequest};

use crate::backend::{Backend, BuildReport, Hit, Scope};
use crate::corpus::Doc;

#[derive(Default)]
pub struct MemvidLex {
    mem: Option<Memvid>,
    path: Option<PathBuf>,
    /// Strip boolean operators and quotes first (memvid's lexical parser rejects natural language like "a and b").
    pub clean: bool,
    pub chunk: usize,
    pub no_sketch: bool,
    /// Join the terms with OR (memvid's own operator) instead of its default all-terms-must-match behaviour.
    pub or_query: bool,
    /// The workspace this run indexes into. memvid-core is a single-tenant file: the scope is RECORDED, NOT ENFORCED.
    pub scope: Scope,
}

impl MemvidLex {
    /// The baseline in the given workspace. memvid-core is a single-tenant .mv2 file: the scope is RECORDED, NOT
    /// ENFORCED, and `extra_notes` says so.
    pub fn new(scope: Scope) -> Self {
        MemvidLex { scope, ..Default::default() }
    }

    fn raw(&mut self, q: &str, want_frames: usize) -> Result<Vec<Hit>, String> {
        let mem = self.mem.as_mut().ok_or("open first")?;
        let q = if self.clean {
            q.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty() && !matches!(t.to_lowercase().as_str(), "and" | "or" | "not")).collect::<Vec<_>>().join(if self.or_query { " OR " } else { " " })
        } else {
            q.to_string()
        };
        let req = serde_json::from_value::<SearchRequest>(serde_json::json!({"query": q, "top_k": want_frames, "snippet_chars": 0, "no_sketch": self.no_sketch}))
            .map_err(|e| format!("req: {e}"))?;
        let r = mem.search(req).map_err(|e| format!("search: {e}"))?;
        Ok(r.hits
            .into_iter()
            .map(|h| Hit { doc_id: h.uri.split('#').next().unwrap_or("").to_string(), score: h.score.unwrap_or(0.0) as f64, path: None })
            .collect())
    }
}

impl Backend for MemvidLex {
    fn name(&self) -> String {
        format!(
            "memvid-core 2.0.140 lex (BM25/Tantivy), {}, {}, {}, {}",
            if self.chunk > 0 { format!("{}-char frames", self.chunk) } else { "one frame per doc".into() },
            if self.clean { "sanitized query" } else { "raw query" },
            if self.no_sketch { "sketch pre-filter OFF" } else { "sketch pre-filter ON (default)" },
            if self.or_query { "terms joined with OR" } else { "default term matching" }
        )
    }

    /// memvid-core is a single-tenant .mv2 file: the scope is RECORDED, NOT ENFORCED by the upstream product.
    fn scope(&self) -> &Scope {
        &self.scope
    }

    fn index(&mut self, docs: &[Doc], workdir: &PathBuf) -> Result<BuildReport, String> {
        let path = workdir.join("corpus.mv2");
        let t0 = Instant::now();
        let mut mem = Memvid::create(&path).map_err(|e| format!("create: {e}"))?;
        mem.enable_lex().map_err(|e| format!("enable_lex: {e}"))?;
        let mut frames = 0usize;
        for d in docs {
            for (ci, piece) in pieces(&d.text, self.chunk).into_iter().enumerate() {
                let uri = if self.chunk == 0 { d.id.clone() } else { format!("{}#{ci}", d.id) };
                let opts = PutOptions::builder().title(d.title.clone()).uri(uri).build();
                mem.put_bytes_with_options(piece.as_bytes(), opts).map_err(|e| format!("put {}: {e}", d.id))?;
                frames += 1;
            }
        }
        mem.commit().map_err(|e| format!("commit: {e}"))?;
        drop(mem);
        let build_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let disk_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        self.path = Some(path);
        Ok(BuildReport { build_ms, boot_ms: 0.0, disk_bytes, docs_indexed: docs.len(), notes: vec![format!("{frames} frames")] })
    }

    fn open(&mut self, _w: &PathBuf) -> Result<f64, String> {
        let path = self.path.clone().ok_or("index first")?;
        self.mem = None;
        let t0 = Instant::now();
        let mut mem = Memvid::open_read_only(&path).map_err(|e| format!("open: {e}"))?;
        mem.enable_lex().map_err(|e| format!("enable_lex: {e}"))?;
        self.mem = Some(mem);
        Ok(t0.elapsed().as_secs_f64() * 1000.0)
    }

    fn query(&mut self, q: &str, k: usize) -> Result<Vec<Hit>, String> {
        let frames = self.raw(q, k * 5)?;
        let mut out: Vec<Hit> = Vec::new();
        for h in frames {
            if !out.iter().any(|x| x.doc_id == h.doc_id) {
                out.push(h);
            }
            if out.len() >= k {
                break;
            }
        }
        Ok(out)
    }

    fn query_frames(&mut self, q: &str, k: usize) -> Option<Result<Vec<Hit>, String>> {
        if self.chunk == 0 {
            return None;
        }
        Some(self.raw(q, k).map(|mut h| {
            h.truncate(k);
            h
        }))
    }
}

/// Split on word boundaries into pieces of about `size` chars (size 0 = the whole text).
fn pieces(text: &str, size: usize) -> Vec<String> {
    if size == 0 || text.len() <= size {
        return vec![text.to_string()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    for w in text.split_whitespace() {
        if !cur.is_empty() && cur.len() + w.len() + 1 > size {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(w);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}
