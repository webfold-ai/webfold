//! iotaDB posting face (BM25) through a real `iotadb-server` process (webfold-ai/iotadb, built from a pinned sha).
//! Every run starts its own server on a fresh IOTADB_DATA_DIR inside the run's work dir, so no state is shared between
//! systems or runs. Build = ingest over `POST /<t>/posting/ingest` (NDJSON). Boot = kill -9, restart on the same data
//! dir and wait until the first query answers (the durable posting log is replayed), so boot latency includes replay.
//! Query = `GET /<t>/bm25?q=..&k=..&mode=or|and`. The doc id is carried in `payload`.
//!
//! The table is the WORKSPACE's table (`Scope::table`), so two workspaces are two tables in one server and neither
//! can read the other. The isolation command proves it on the server, not in a comment.
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::backend::{Backend, BuildReport, Hit, Scope};
use crate::corpus::Doc;

/// The base name of the posting table. The workspace suffix is added by [`Scope::table`].
pub const TABLE_BASE: &str = "corpus";

/// A `iotadb-server` process and the HTTP face it serves.
pub struct Iotadb {
    pub bin: PathBuf,
    pub http_port: u16,
    child: Option<Child>,
    data: Option<PathBuf>,
}

impl Iotadb {
    pub fn new(bin: PathBuf, http_port: u16) -> Self {
        Iotadb { bin, http_port, child: None, data: None }
    }

    pub fn start(&mut self, data: &PathBuf) -> Result<(), String> {
        self.stop();
        std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
        self.data = Some(data.clone());
        let log = std::fs::File::create(data.with_extension("server.log")).map_err(|e| e.to_string())?;
        let c = Command::new(&self.bin)
            .args([self.http_port.to_string(), (self.http_port + 1).to_string(), (self.http_port + 2).to_string()])
            .env("IOTADB_DATA_DIR", data)
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(|e| e.to_string())?)
            .stderr(log)
            .spawn()
            .map_err(|e| format!("spawn iotadb-server: {e}"))?;
        self.child = Some(c);
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(60) {
            if TcpStream::connect(("127.0.0.1", self.http_port)).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err("iotadb-server did not open its HTTP port within 60 s".into())
    }

    pub fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill(); // SIGKILL: the restart must survive an unclean stop
            let _ = c.wait();
        }
    }

    pub fn http(&self, method: &str, path: &str, body: &[u8]) -> Result<(u16, String), String> {
        let mut s = TcpStream::connect(("127.0.0.1", self.http_port)).map_err(|e| format!("connect: {e}"))?;
        s.set_read_timeout(Some(Duration::from_secs(300))).ok();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        s.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
        s.write_all(body).map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).map_err(|e| format!("read: {e}"))?;
        let txt = String::from_utf8_lossy(&buf).into_owned();
        let (h, b) = txt.split_once("\r\n\r\n").ok_or("bad http response")?;
        let code: u16 = h.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let body = if h.to_ascii_lowercase().contains("transfer-encoding: chunked") { dechunk(b) } else { b.to_string() };
        Ok((code, body))
    }

    /// Ingest NDJSON documents into `table`.
    pub fn ingest(&self, table: &str, docs: &[Doc]) -> Result<String, String> {
        let mut body = String::new();
        for (i, d) in docs.iter().enumerate() {
            body.push_str(&serde_json::json!({"id": i as u64 + 1, "text": format!("{} {}", d.title, d.text), "payload": d.id}).to_string());
            body.push('\n');
        }
        let (code, resp) = self.http("POST", &format!("/{table}/posting/ingest"), body.as_bytes())?;
        if code != 200 {
            return Err(format!("ingest HTTP {code}: {}", resp.chars().take(200).collect::<String>()));
        }
        Ok(resp)
    }

    /// BM25 over `table`.
    pub fn bm25(&self, table: &str, q: &str, k: usize, mode: &str) -> Result<Vec<Hit>, String> {
        let (code, body) = self.http("GET", &format!("/{table}/bm25?q={}&k={k}&mode={mode}", enc(q)), b"")?;
        if code != 200 {
            return Err(format!("bm25 HTTP {code}: {}", body.chars().take(160).collect::<String>()));
        }
        let mut out = Vec::new();
        for line in body.lines().filter(|l| !l.trim().is_empty()) {
            let v: serde_json::Value = serde_json::from_str(line).map_err(|e| format!("json: {e}: {line}"))?;
            out.push(Hit {
                doc_id: v.get("payload").and_then(|p| p.as_str()).unwrap_or("").to_string(),
                score: v.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0),
                path: None,
            });
        }
        Ok(out)
    }
}

impl Drop for Iotadb {
    fn drop(&mut self) {
        self.stop();
    }
}

fn dechunk(b: &str) -> String {
    let mut out = String::new();
    let mut rest = b;
    loop {
        let Some((size, after)) = rest.split_once("\r\n") else { break };
        let n = usize::from_str_radix(size.trim(), 16).unwrap_or(0);
        if n == 0 || after.len() < n {
            break;
        }
        out.push_str(&after[..n]);
        rest = after[n..].trim_start_matches("\r\n");
    }
    out
}

fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn dir_size(p: &std::path::Path) -> u64 {
    std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| e.metadata().map(|m| if m.is_dir() { dir_size(&e.path()) } else { m.len() }).unwrap_or(0)).sum()).unwrap_or(0)
}

pub struct IotadbPosting {
    pub sg: Iotadb,
    pub mode: String,
    pub scope: Scope,
}

impl IotadbPosting {
    pub fn new(bin: PathBuf, http_port: u16, mode: &str, scope: Scope) -> Self {
        IotadbPosting { sg: Iotadb::new(bin, http_port), mode: mode.into(), scope }
    }

    /// The table this workspace indexes into.
    pub fn table(&self) -> String {
        self.scope.table(TABLE_BASE)
    }
}

impl Backend for IotadbPosting {
    fn name(&self) -> String {
        format!("iotaDB posting (BM25, mode={}) via iotadb-server", self.mode)
    }

    fn scope(&self) -> &Scope {
        &self.scope
    }

    fn index(&mut self, docs: &[Doc], workdir: &PathBuf) -> Result<BuildReport, String> {
        let data = std::fs::canonicalize(workdir).map_err(|e| e.to_string())?.join("iotadb-data");
        let _ = std::fs::remove_dir_all(&data);
        self.sg.start(&data)?;
        let t0 = Instant::now();
        let table = self.table();
        let resp = self.sg.ingest(&table, docs)?;
        let build_ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok(BuildReport {
            build_ms,
            boot_ms: 0.0,
            disk_bytes: dir_size(&data),
            docs_indexed: docs.len(),
            notes: vec![
                format!("ingest response: {}", resp.trim().chars().take(120).collect::<String>()),
                self.scope.describe(TABLE_BASE),
            ],
        })
    }

    fn open(&mut self, _w: &PathBuf) -> Result<f64, String> {
        // kill -9 and restart on the same data dir; boot ends when a query answers 200 (posting log replayed)
        let data = self.sg.data.clone().ok_or("no data dir")?;
        let t0 = Instant::now();
        self.sg.start(&data)?;
        let table = self.table();
        loop {
            if let Ok((200, _)) = self.sg.http("GET", &format!("/{table}/bm25?q=a&k=1&mode=or"), b"") {
                break;
            }
            if t0.elapsed() > Duration::from_secs(120) {
                return Err("posting table not queryable 120 s after restart".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(t0.elapsed().as_secs_f64() * 1000.0)
    }

    fn query(&mut self, q: &str, k: usize) -> Result<Vec<Hit>, String> {
        self.sg.bm25(&self.table(), q, k, &self.mode)
    }
}
