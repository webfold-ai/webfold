//! Negative CONTROLS only (never a baseline). A metric that a broken ranker still passes is not measuring anything.
use std::path::PathBuf;

use crate::backend::{Backend, BuildReport, Hit, Scope};
use crate::corpus::Doc;

/// A fixed pseudo-random ranking regardless of the query. Must score about k/N recall.
#[derive(Default)]
pub struct RandomRanker {
    ids: Vec<String>,
    state: u64,
    pub scope: Scope,
}

impl RandomRanker {
    /// The control ignores the corpus except for its size; the scope is recorded, not enforced (there is no store).
    pub fn new(scope: Scope) -> Self {
        RandomRanker { scope, ..Default::default() }
    }
}

impl Backend for RandomRanker {
    fn name(&self) -> String {
        "control: random ranker".into()
    }
    fn scope(&self) -> &Scope {
        &self.scope
    }
    fn index(&mut self, docs: &[Doc], _w: &PathBuf) -> Result<BuildReport, String> {
        self.ids = docs.iter().map(|d| d.id.clone()).collect();
        self.state = 0x9E3779B97F4A7C15;
        Ok(BuildReport { docs_indexed: docs.len(), ..Default::default() })
    }
    fn open(&mut self, _w: &PathBuf) -> Result<f64, String> {
        Ok(0.0)
    }
    fn query(&mut self, _q: &str, k: usize) -> Result<Vec<Hit>, String> {
        let n = self.ids.len().max(1);
        let mut out: Vec<Hit> = Vec::new();
        while out.len() < k.min(n) {
            self.state ^= self.state << 13;
            self.state ^= self.state >> 7;
            self.state ^= self.state << 17;
            let id = self.ids[(self.state as usize) % n].clone();
            if !out.iter().any(|h| h.doc_id == id) {
                out.push(Hit { doc_id: id, score: 0.0, path: None });
            }
        }
        Ok(out)
    }
}

/// Wraps a real backend and reverses its top-1000 ranking. Must score far below the wrapped backend.
pub struct Reversed<B: Backend>(pub B);

impl<B: Backend> Backend for Reversed<B> {
    fn name(&self) -> String {
        format!("control: reversed {}", self.0.name())
    }
    fn scope(&self) -> &Scope {
        self.0.scope()
    }
    fn index(&mut self, d: &[Doc], w: &PathBuf) -> Result<BuildReport, String> {
        self.0.index(d, w)
    }
    fn open(&mut self, w: &PathBuf) -> Result<f64, String> {
        self.0.open(w)
    }
    fn query(&mut self, q: &str, k: usize) -> Result<Vec<Hit>, String> {
        let mut h = self.0.query(q, 1000)?;
        h.reverse();
        h.truncate(k);
        Ok(h)
    }
}
