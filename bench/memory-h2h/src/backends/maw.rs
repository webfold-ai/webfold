//! maw (npm @memvid/maw, MIT) as a process: crawl the frozen snapshot over localhost into one .mv2, then
//! `maw find --json` per query. maw does not expose the source URL on a hit (uri is `mv2://frames/N`), so hits are
//! attributed back to corpus pages by 6-word shingle overlap of the hit text; the attribution rate is reported.
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

use crate::backend::{Backend, BuildReport, Hit, Scope};
use crate::corpus::Doc;
use crate::proc;

pub struct Maw {
    pub bin: PathBuf,
    /// Directory served as the site root over localhost (so maw's root-relative link resolution works).
    pub site_root: PathBuf,
    pub port: u16,
    pub scope: Scope,
    pub max_pages: usize,
    pub depth: usize,
    mv2: Option<PathBuf>,
    shingles: HashMap<u64, Vec<u32>>,
    ids: Vec<String>,
    pub unattributed: usize,
    pub hits_seen: usize,
    pub crawl_rss_kb: u64,
    pub find_rss_kb_max: u64,
    pub attempts: usize,
    pub successes: usize,
    pub pages_archived: Vec<String>,
}

fn h(words: &[&str]) -> u64 {
    let mut x: u64 = 0xcbf29ce484222325;
    for w in words {
        for b in w.to_lowercase().bytes() {
            x ^= b as u64;
            x = x.wrapping_mul(0x100000001b3);
        }
        x ^= 0x20;
        x = x.wrapping_mul(0x100000001b3);
    }
    x
}

impl Maw {
    pub fn new(bin: PathBuf, site_root: PathBuf, port: u16, scope: Scope) -> Self {
        Maw { bin, site_root, port, scope, max_pages: 400, depth: 3, mv2: None, shingles: HashMap::new(), ids: vec![], unattributed: 0, hits_seen: 0, crawl_rss_kb: 0, find_rss_kb_max: 0, attempts: 0, successes: 0, pages_archived: vec![] }
    }

    fn attribute(&self, text: &str) -> Option<usize> {
        let w: Vec<&str> = text.split_whitespace().collect();
        if w.len() < 6 {
            return None;
        }
        let mut votes: HashMap<u32, u32> = HashMap::new();
        for win in w.windows(6) {
            if let Some(ds) = self.shingles.get(&h(win)) {
                // a shingle shared by many pages is boilerplate (nav); it only votes when nearly unique
                if ds.len() <= 3 {
                    for d in ds {
                        *votes.entry(*d).or_default() += 1;
                    }
                }
            }
        }
        votes.into_iter().max_by_key(|(d, v)| (*v, std::cmp::Reverse(*d))).map(|(d, _)| d as usize)
    }
}

impl Backend for Maw {
    fn extra_notes(&self) -> Vec<String> {
        self.summary()
    }

    fn name(&self) -> String {
        "maw 1.0.5 (crawl->.mv2, BM25 find)".into()
    }

    /// maw is a single-tenant file artifact: the scope is RECORDED, NOT ENFORCED by the upstream product.
    fn scope(&self) -> &Scope {
        &self.scope
    }

    fn index(&mut self, docs: &[Doc], workdir: &PathBuf) -> Result<BuildReport, String> {
        self.ids = docs.iter().map(|d| d.id.clone()).collect();
        self.shingles.clear();
        for (i, d) in docs.iter().enumerate() {
            let w: Vec<&str> = d.text.split_whitespace().collect();
            for win in w.windows(6) {
                let e = self.shingles.entry(h(win)).or_default();
                if e.last() != Some(&(i as u32)) {
                    e.push(i as u32);
                }
            }
        }
        let mv2 = workdir.join("maw.mv2");
        let _ = std::fs::remove_file(&mv2);
        let url = format!("http://127.0.0.1:{}/index.html", self.port);
        let mut c = Command::new(&self.bin);
        c.arg(&url)
            .args(["-d", &self.depth.to_string(), "-m", &self.max_pages.to_string(), "--no-robots", "--no-sitemap", "-o"])
            .arg(&mv2);
        let r = proc::run(&mut c)?;
        self.crawl_rss_kb = r.max_rss_kb;
        let disk = std::fs::metadata(&mv2).map(|m| m.len()).unwrap_or(0);
        let mut notes = vec![format!("maw exit={} stderr={}", r.status, r.stderr.lines().next().unwrap_or(""))];
        if r.status != 0 || disk == 0 {
            notes.push("CRAWL FAILED".into());
        }
        self.attempts += 1;
        let ok = r.status == 0 && disk > 0 && !notes.iter().any(|n| n == "CRAWL FAILED");
        let plain = r.stdout.replace(|c: char| c == '\u{1b}', " ");
        if let Some(p) = plain.split("Pages").nth(1).and_then(|s| s.split_whitespace().next()) {
            self.pages_archived.push(format!("{p}"));
        }
        if ok {
            self.successes += 1;
            // the runner wipes the work dir before the next attempt, so keep the best archive beside it
            let best = workdir.with_file_name(format!("{}.best.mv2", workdir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
            let _ = std::fs::copy(&mv2, &best);
            self.mv2 = Some(best);
        } else if self.mv2.is_none() {
            self.mv2 = Some(mv2.clone());
        }
        Ok(BuildReport { build_ms: r.wall_ms, boot_ms: 0.0, disk_bytes: disk, docs_indexed: 0, notes })
    }

    fn open(&mut self, _w: &PathBuf) -> Result<f64, String> {
        // The CLI re-opens the file on every `find`; boot cost is part of each query's wall time and is reported
        // as such (see report). Nothing to hold open here.
        Ok(0.0)
    }

    fn query(&mut self, q: &str, k: usize) -> Result<Vec<Hit>, String> {
        let mv2 = self.mv2.clone().ok_or("index first")?;
        let mut c = Command::new(&self.bin);
        c.arg("find").arg(&mv2).arg(q).args(["--json", "-k", &(k * 3).to_string()]);
        let r = proc::run(&mut c)?;
        self.find_rss_kb_max = self.find_rss_kb_max.max(r.max_rss_kb);
        if r.status != 0 {
            return Err(format!("maw find exit {}: {}", r.status, r.stderr.lines().next().unwrap_or("")));
        }
        let v: serde_json::Value = serde_json::from_str(&r.stdout).map_err(|e| format!("json: {e}"))?;
        let mut out: Vec<Hit> = Vec::new();
        for hit in v.get("hits").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            self.hits_seen += 1;
            let text = hit.get("text").and_then(|x| x.as_str()).unwrap_or("");
            match self.attribute(text) {
                Some(i) => {
                    let id = self.ids[i].clone();
                    if !out.iter().any(|h| h.doc_id == id) {
                        out.push(Hit { doc_id: id, score: hit.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0), path: None });
                    }
                }
                None => self.unattributed += 1,
            }
            if out.len() >= k {
                break;
            }
        }
        Ok(out)
    }
}

impl Maw {
    pub fn summary(&self) -> Vec<String> {
        vec![
            format!("crawl attempts={} successes={} pages_archived_per_attempt={:?}", self.attempts, self.successes, self.pages_archived),
            format!("hits_seen={} unattributed_hits={} ({:.1}% could not be mapped back to a corpus page)", self.hits_seen, self.unattributed, 100.0 * self.unattributed as f64 / self.hits_seen.max(1) as f64),
            format!("crawl peak RSS {} MB, find peak RSS {} MB (child processes, wait4 rusage)", self.crawl_rss_kb / 1024, self.find_rss_kb_max / 1024),
        ]
    }
}
