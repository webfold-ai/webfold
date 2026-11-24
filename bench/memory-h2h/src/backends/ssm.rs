//! screenshot-memory (ssm, MIT, Bun/TS; OCR = tesseract.js) as a process, with HOME/XDG redirected into the run
//! directory so it never touches a real config or index. Docs are images: `Doc.url` is the image path and the
//! doc id is the file stem.
use std::path::PathBuf;
use std::process::Command;

use crate::backend::{Backend, BuildReport, Hit, Scope};
use crate::corpus::Doc;
use crate::proc;

pub struct Ssm {
    pub bin: PathBuf,
    pub mode: String,
    pub scope: Scope,
    home: PathBuf,
    pub index_rss_kb: u64,
    pub find_rss_kb_max: u64,
    pub raw_sample: Option<String>,
}

impl Ssm {
    pub fn new(bin: PathBuf, mode: &str, scope: Scope) -> Self {
        Ssm { bin, mode: mode.into(), scope, home: PathBuf::new(), index_rss_kb: 0, find_rss_kb_max: 0, raw_sample: None }
    }
    fn cmd(&self) -> Command {
        let mut c = Command::new(&self.bin);
        c.env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("XDG_DATA_HOME", self.home.join(".local/share"))
            .env("XDG_CACHE_HOME", self.home.join(".cache"));
        c
    }
}

fn dir_size(p: &std::path::Path) -> u64 {
    let mut t = 0;
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let m = e.metadata();
            if let Ok(m) = m {
                t += if m.is_dir() { dir_size(&e.path()) } else { m.len() };
            }
        }
    }
    t
}

fn stem(p: &str) -> String {
    std::path::Path::new(p).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

impl Backend for Ssm {
    fn name(&self) -> String {
        format!("screenshot-memory @eadac9c ({} mode, tesseract.js OCR)", self.mode)
    }

    /// screenshot-memory is a single-tenant local index: the scope is RECORDED, NOT ENFORCED by the upstream product.
    fn scope(&self) -> &Scope {
        &self.scope
    }

    fn index(&mut self, docs: &[Doc], workdir: &PathBuf) -> Result<BuildReport, String> {
        self.home = std::fs::canonicalize(workdir).map_err(|e| e.to_string())?.join("home");
        std::fs::create_dir_all(&self.home).map_err(|e| e.to_string())?;
        let dir = std::path::Path::new(&docs[0].url).parent().ok_or("no parent")?.to_path_buf();
        let mut c = self.cmd();
        c.arg("index").arg(&dir).args(["-w", "4", "-q", "--no-caption"]);
        let r = proc::run(&mut c)?;
        self.index_rss_kb = r.max_rss_kb;
        let mut notes = vec![format!("ssm index exit={} {}", r.status, r.stderr.lines().next().unwrap_or(""))];
        if r.status != 0 {
            notes.push("INDEX FAILED".into());
        }
        Ok(BuildReport { build_ms: r.wall_ms, boot_ms: 0.0, disk_bytes: dir_size(&self.home.join(".local")) + dir_size(&self.home.join(".config")), docs_indexed: docs.len(), notes })
    }

    fn open(&mut self, _w: &PathBuf) -> Result<f64, String> {
        Ok(0.0)
    }

    fn query(&mut self, q: &str, k: usize) -> Result<Vec<Hit>, String> {
        let mut c = self.cmd();
        c.arg("find").arg(q).args(["--json", "--no-preview", "-k", &k.to_string(), "-m", &self.mode]);
        let r = proc::run(&mut c)?;
        self.find_rss_kb_max = self.find_rss_kb_max.max(r.max_rss_kb);
        if self.raw_sample.is_none() {
            self.raw_sample = Some(r.stdout.chars().take(600).collect());
        }
        // exit 1 + no hits is "no results", not a failure
        let v: serde_json::Value = match serde_json::from_str(&r.stdout) {
            Ok(v) => v,
            Err(_) => return if r.status == 1 { Ok(vec![]) } else { Err(format!("ssm find exit {}: {}", r.status, r.stderr.lines().next().unwrap_or(""))) },
        };
        let arr = v.get("hits").or_else(|| v.get("results")).and_then(|x| x.as_array()).cloned().or_else(|| v.as_array().cloned()).unwrap_or_default();
        let mut out = Vec::new();
        for h in arr {
            let p = ["path", "file", "filePath", "filename", "uri", "source"].iter().find_map(|k| h.get(*k).and_then(|x| x.as_str())).unwrap_or("");
            out.push(Hit { doc_id: stem(p), score: h.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0), path: None });
        }
        Ok(out)
    }
}
