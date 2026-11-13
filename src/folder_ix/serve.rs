//! `webfold folder-search serve <dir>`: one long-lived process that keeps the folder's index mapped and answers
//! queries, so a lookup costs the search and not the process start, the directory walk and the index open.
//!
//! The protocol is one JSON object per line, in and out, over standard input/output or (Unix, `--socket PATH`) a
//! local socket that accepts any number of connections:
//!
//! ```text
//! -> {"q": "rotate wal segment", "n": 10}          (n optional, default 10; a line not starting with { is the query)
//! <- {"hits": [{"path": "...", "first_line": 1, "last_line": 25, "score": 12.3, "snippet": "..."}], "us": 812}
//! <- {"error": "..."}
//! ```
//!
//! The folder is re-walked at most once per `--refresh-ms` (default 1000, 0 = before every query); when a file
//! changed, only changed files are re-read and the new index replaces the old one between queries.

use super::Engine;
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

/// Default passages per answer.
const DEFAULT_N: usize = 10;
/// Longest request line served, in bytes: a longer line is rejected rather than buffered without bound.
const MAX_LINE: usize = 64 * 1024;

/// What `serve` was asked to do.
pub struct ServeOptions {
    /// Listen on this Unix socket instead of standard input/output.
    pub socket: Option<PathBuf>,
    /// Minimum time between two walks of the folder.
    pub refresh: Duration,
}

/// The engine and the bookkeeping of when it was last brought up to date.
pub struct Shared {
    engine: RwLock<Engine>,
    checked: Mutex<Instant>,
    refresh: Duration,
}

impl Shared {
    pub fn new(engine: Engine, refresh: Duration) -> Self {
        Self {
            engine: RwLock::new(engine),
            checked: Mutex::new(Instant::now()),
            refresh,
        }
    }

    fn maybe_refresh(&self) {
        let due = {
            let mut last = self.checked.lock().unwrap_or_else(PoisonError::into_inner);
            let due = last.elapsed() >= self.refresh;
            if due {
                *last = Instant::now();
            }
            due
        };
        if due {
            let mut e = self.engine.write().unwrap_or_else(PoisonError::into_inner);
            if let Err(err) = e.refresh() {
                eprintln!("folder-search serve: refresh failed, keeping the previous index: {err}");
            }
        }
    }

    /// The JSON answer to one request line.
    pub fn answer(&self, line: &str) -> Value {
        let line = line.trim();
        let (q, n) = if line.starts_with('{') {
            match serde_json::from_str::<Value>(line) {
                Ok(v) => match v.get("q").and_then(Value::as_str) {
                    Some(q) => (
                        q.to_string(),
                        v.get("n")
                            .and_then(Value::as_u64)
                            .map_or(DEFAULT_N, |n| n as usize),
                    ),
                    None => return json!({"error": "request needs a string field \"q\""}),
                },
                Err(e) => return json!({"error": format!("bad request: {e}")}),
            }
        } else {
            (line.to_string(), DEFAULT_N)
        };
        self.maybe_refresh();
        let t = Instant::now();
        let e = self.engine.read().unwrap_or_else(PoisonError::into_inner);
        match e.query(&q, n) {
            Ok(hits) => json!({
                "hits": hits.iter().map(|h| json!({
                    "path": h.path.display().to_string(),
                    "first_line": h.first_line,
                    "last_line": h.last_line,
                    "score": h.score,
                    "snippet": h.snippet,
                })).collect::<Vec<_>>(),
                "us": t.elapsed().as_micros() as u64,
            }),
            Err(err) => json!({"error": err}),
        }
    }
}

/// Read one request line into `buf` (without its newline). `Ok(None)` at end of input; `Ok(Some(false))` for a request;
/// `Ok(Some(true))` for a line longer than [`MAX_LINE`], of which the rest up to the next newline is discarded
/// without being buffered.
fn read_request<R: BufRead>(input: &mut R, buf: &mut Vec<u8>) -> std::io::Result<Option<bool>> {
    buf.clear();
    let n = (&mut *input)
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.ends_with(b"\n") || buf.len() <= MAX_LINE {
        return Ok(Some(false));
    }
    let mut sink = Vec::new();
    loop {
        sink.clear();
        let n = (&mut *input)
            .take(MAX_LINE as u64)
            .read_until(b'\n', &mut sink)?;
        if n == 0 || sink.ends_with(b"\n") {
            return Ok(Some(true));
        }
    }
}

/// Answer every line of `input` on `output` until `input` ends. A blank line is skipped.
pub fn serve_stream<R: BufRead, W: Write>(
    shared: &Shared,
    mut input: R,
    mut output: W,
) -> std::io::Result<()> {
    let mut buf = Vec::new();
    while let Some(too_long) = read_request(&mut input, &mut buf)? {
        let line = String::from_utf8_lossy(&buf);
        let answer = if too_long {
            json!({"error": format!("request longer than {MAX_LINE} bytes")})
        } else if line.trim().is_empty() {
            continue;
        } else {
            shared.answer(&line)
        };
        writeln!(output, "{answer}")?;
        output.flush()?;
    }
    Ok(())
}

/// Open the index of `root` and serve it as `opts` says. Returns when standard input ends (or never, for a socket).
pub fn run(root: &Path, opts: &ServeOptions) -> Result<(), String> {
    let t = Instant::now();
    let engine = Engine::open(root, true)?;
    eprintln!(
        "folder-search serve: {} passages, index {} KB, ready in {} ms",
        engine.passages(),
        engine.bytes() / 1024,
        t.elapsed().as_millis()
    );
    let shared = Shared::new(engine, opts.refresh);
    match &opts.socket {
        None => serve_stream(&shared, std::io::stdin().lock(), std::io::stdout().lock())
            .map_err(|e| e.to_string()),
        #[cfg(unix)]
        Some(path) => serve_socket(&shared, path),
        #[cfg(not(unix))]
        Some(_) => Err("--socket needs a Unix platform; use standard input".into()),
    }
}

#[cfg(unix)]
fn serve_socket(shared: &Shared, path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    // A socket file left by a previous run is replaced; anything else at the path is not touched.
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        use std::os::unix::fs::FileTypeExt;
        if !meta.file_type().is_socket() {
            return Err(format!("{} exists and is not a socket", path.display()));
        }
        let _ = std::fs::remove_file(path);
    }
    let listener = UnixListener::bind(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // The folder's contents are readable through this socket: owner only.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    eprintln!("folder-search serve: listening on {}", path.display());
    std::thread::scope(|s| {
        for conn in listener.incoming() {
            let Ok(conn) = conn else {
                continue;
            };
            s.spawn(move || {
                let Ok(write) = conn.try_clone() else {
                    return;
                };
                let _ = serve_stream(shared, std::io::BufReader::new(conn), write);
            });
        }
    });
    Ok(())
}
