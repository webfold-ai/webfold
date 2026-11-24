//! Local folder search head-to-head: webfold `folder-search` (one process per query, and `serve`) against xerj
//! (`autoindex` + `search`, and its node queried directly).
//!
//!   WEBFOLD_BIN=… XERJ_BIN=… XERJ_API_KEY=… cargo run --release -- <corpus-dir> [options]
//!
//! Options: `--n 60` queries per kind, `--k 10` hits asked for, `--seed 7`, `--sampler v1|v2`, `--arms a,b,c`
//! (`wf-oneshot`, `wf-serve`, `wf-old`, `xerj-cli`, `xerj-http`), `--index` (run `xerj autoindex`), `--xerj-pid P`,
//! `--xerj-data D`, `--xerj-url http://127.0.0.1:9200`, `--cold N`, `--json out.json`. `WEBFOLD_OLD_BIN` names the
//! baseline binary for `wf-old`. See README.md for what is measured and what is not.
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_alphanumeric() || c == '_' {
            cur.push(c.to_ascii_lowercase());
        } else {
            if cur.len() >= 3 && !cur.chars().next().unwrap().is_ascii_digit() {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
        }
    }
    out
}

struct Query {
    kind: &'static str,
    style: &'static str,
    text: String,
    right: HashSet<String>,
}

/// The sampler of the 2026-11-04 run: lines of 50-200 characters, a phrase of six consecutive words from a random
/// start, keywords = the three rarest words of the line.
fn sample_v1(files: &BTreeMap<String, String>, df: &HashMap<String, usize>, n: usize, seed: u64) -> Vec<Query> {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut queries = Vec::new();
    for (kind, ext) in [("prose", ".md"), ("code", ".rs")] {
        let mut lines: Vec<&str> = Vec::new();
        for (_, text) in files.iter().filter(|(r, _)| r.ends_with(ext)) {
            for ln in text.lines() {
                let s = ln.trim();
                let w = s.split_whitespace().count();
                if (50..=200).contains(&s.len()) && w >= 7 && s.chars().filter(|c| c.is_alphabetic()).count() * 10 > s.len() * 6 {
                    lines.push(s);
                }
            }
        }
        eprintln!("sampler v1: {} qualifying {kind} lines", lines.len());
        for i in (1..lines.len()).rev() {
            lines.swap(i, rng.below(i + 1));
        }
        for s in lines.into_iter().take(n) {
            let w: Vec<&str> = s.split_whitespace().collect();
            let i = rng.below(w.len() - 5);
            let right: HashSet<String> = files.iter().filter(|(_, t)| t.contains(s)).map(|(r, _)| r.clone()).collect();
            queries.push(Query { kind, style: "phrase", text: w[i..i + 6].join(" "), right: right.clone() });
            let mut rare: Vec<String> = tokens(s).into_iter().collect::<HashSet<_>>().into_iter().collect();
            rare.sort_by_key(|t| (df.get(t).copied().unwrap_or(0), t.clone()));
            if rare.len() >= 3 {
                queries.push(Query { kind, style: "keywords", text: rare[..3].join(" "), right });
            }
        }
    }
    queries
}

/// The held-out sampler (different construction, not just a different seed): lines of 40-300 characters of any
/// alphabetic density above one half, a phrase of FOUR consecutive words from anywhere in the line, keywords = three
/// words drawn at random from those of the line that occur in at most 40 files (not the rarest three).
fn sample_v2(files: &BTreeMap<String, String>, df: &HashMap<String, usize>, n: usize, seed: u64) -> Vec<Query> {
    let mut rng = Rng(seed.wrapping_mul(0xD6E8_FEB8_6659_FD93) | 1);
    let mut queries = Vec::new();
    for (kind, ext) in [("prose", ".md"), ("code", ".rs")] {
        let mut lines: Vec<&str> = Vec::new();
        for (_, text) in files.iter().filter(|(r, _)| r.ends_with(ext)) {
            for ln in text.lines() {
                let s = ln.trim();
                let w = s.split_whitespace().count();
                if (40..=300).contains(&s.len()) && w >= 8 && s.chars().filter(|c| c.is_alphabetic()).count() * 2 > s.len() {
                    lines.push(s);
                }
            }
        }
        eprintln!("sampler v2: {} qualifying {kind} lines", lines.len());
        for i in (1..lines.len()).rev() {
            lines.swap(i, rng.below(i + 1));
        }
        for s in lines.into_iter().take(n) {
            let w: Vec<&str> = s.split_whitespace().collect();
            let i = rng.below(w.len() - 3);
            let right: HashSet<String> = files.iter().filter(|(_, t)| t.contains(s)).map(|(r, _)| r.clone()).collect();
            queries.push(Query { kind, style: "phrase", text: w[i..i + 4].join(" "), right: right.clone() });
            let mut pool: Vec<String> = tokens(s)
                .into_iter()
                .collect::<HashSet<_>>()
                .into_iter()
                .filter(|t| df.get(t).copied().unwrap_or(0) <= 40)
                .collect();
            pool.sort();
            if pool.len() >= 3 {
                let mut pick = Vec::new();
                while pick.len() < 3 {
                    pick.push(pool.swap_remove(rng.below(pool.len())));
                }
                queries.push(Query { kind, style: "keywords", text: pick.join(" "), right });
            }
        }
    }
    queries
}

/// One finished child process: output, wall time, CPU time (user+system) and peak resident set.
struct Ran {
    out: String,
    wall: f64,
    cpu: f64,
    maxrss_kb: u64,
}

fn run(cmd: &mut Command) -> Ran {
    let t = Instant::now();
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("spawn");
    let mut stderr = child.stderr.take().unwrap();
    let h = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let mut out = String::new();
    let _ = child.stdout.take().unwrap().read_to_string(&mut out);
    let _ = h.join();
    let pid = child.id() as libc::pid_t;
    let mut status = 0;
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::wait4(pid, &mut status, 0, &mut ru) };
    let wall = t.elapsed().as_secs_f64();
    let tv = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    Ran { out, wall, cpu: tv(ru.ru_utime) + tv(ru.ru_stime), maxrss_kb: ru.ru_maxrss as u64 }
}

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}
fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}
fn pct(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    s[((s.len() - 1) as f64 * p).round() as usize]
}

/// Per-sample record of one query: rank of the first right file, wall seconds, CPU seconds, peak RSS (KB, 0 if the
/// arm has no process per query).
#[derive(Clone, Copy)]
struct Row {
    rank: Option<usize>,
    wall: f64,
    cpu: f64,
    maxrss_kb: u64,
}

fn summarize(rows: &[Row]) -> Value {
    let n = rows.len() as f64;
    let hit = |k: usize| rows.iter().filter(|r| r.rank.is_some_and(|r| r <= k)).count() as f64 / n;
    let mrr = rows.iter().filter_map(|r| r.rank.map(|r| 1.0 / r as f64)).sum::<f64>() / n;
    let ms: Vec<f64> = rows.iter().map(|r| r.wall * 1000.0).collect();
    let cpu: Vec<f64> = rows.iter().map(|r| r.cpu * 1000.0).collect();
    let rss: Vec<f64> = rows.iter().map(|r| r.maxrss_kb as f64 / 1024.0).collect();
    let mut v = json!({"n": rows.len(), "hit@1": r3(hit(1)), "hit@5": r3(hit(5)), "mrr": r3(mrr),
           "median_ms": r1(pct(&ms, 0.5)), "p95_ms": r1(pct(&ms, 0.95))});
    if rows.iter().any(|r| r.cpu > 0.0) {
        v["median_cpu_ms"] = json!(r1(pct(&cpu, 0.5)));
    }
    if rows.iter().any(|r| r.maxrss_kb > 0) {
        v["median_peak_rss_mb"] = json!(r1(pct(&rss, 0.5)));
        v["max_peak_rss_mb"] = json!(r1(pct(&rss, 1.0)));
    }
    v
}

fn rank_of(ranked: &[String], right: &HashSet<String>) -> Option<usize> {
    ranked.iter().position(|r| right.contains(r)).map(|p| p + 1)
}

fn dedupe(paths: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for p in paths {
        if !seen.contains(&p) {
            seen.push(p);
        }
    }
    seen
}

fn parse_webfold(out: &str, corpus: &str) -> Vec<String> {
    dedupe(out.lines().filter_map(|ln| {
        let (path, _) = ln.split_once('\t')?;
        let (p, _) = path.rsplit_once(':')?;
        Some(p.strip_prefix(&format!("{corpus}/")).unwrap_or(p).to_string())
    }))
}

fn parse_xerj(body: &str, corpus: &str) -> Vec<String> {
    let base = Path::new(corpus).file_name().map(|b| b.to_string_lossy().into_owned()).unwrap_or_default();
    let Ok(v) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    dedupe(v["hits"]["hits"].as_array().into_iter().flatten().map(|h| {
        let p = h["_source"]["ax_path"].as_str().unwrap_or("");
        let r = p.strip_prefix(&format!("{corpus}/")).unwrap_or(p);
        r.strip_prefix(&format!("{base}/")).unwrap_or(r).to_string()
    }))
}

// ---- a small HTTP/1.1 client (keep-alive, Content-Length and chunked) ----

/// Read one HTTP message; returns (raw bytes, body).
fn read_http<R: BufRead>(r: &mut R) -> std::io::Result<Option<(Vec<u8>, Vec<u8>)>> {
    let mut raw = Vec::new();
    let mut line = String::new();
    let (mut len, mut chunked) = (0usize, false);
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        raw.extend_from_slice(line.as_bytes());
        let l = line.trim_end().to_ascii_lowercase();
        if let Some(v) = l.strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
        if l.starts_with("transfer-encoding:") && l.contains("chunked") {
            chunked = true;
        }
        if l.is_empty() && raw.len() > 2 {
            break;
        }
    }
    let mut body = Vec::new();
    if chunked {
        loop {
            line.clear();
            r.read_line(&mut line)?;
            raw.extend_from_slice(line.as_bytes());
            let n = usize::from_str_radix(line.trim().split(';').next().unwrap_or("0"), 16).unwrap_or(0);
            let mut chunk = vec![0u8; n + 2];
            r.read_exact(&mut chunk)?;
            raw.extend_from_slice(&chunk);
            if n == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..n]);
        }
    } else {
        body = vec![0u8; len];
        r.read_exact(&mut body)?;
        raw.extend_from_slice(&body);
    }
    Ok(Some((raw, body)))
}

fn host_port(url: &str) -> String {
    url.trim_start_matches("http://").trim_end_matches('/').to_string()
}

/// Record, for every query, the `_search` body that `xerj search` sends, by running the real CLI once against a
/// forwarding proxy. Untimed: the bodies are then replayed over one keep-alive connection by the `xerj-http` arm.
fn capture_bodies(xj: &str, node: &str, key: &str, k: usize, queries: &[Query]) -> Vec<String> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let node = node.to_string();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let Ok(mut up) = TcpStream::connect(&node) else { continue };
            let mut down_r = BufReader::new(conn.try_clone().unwrap());
            let mut down_w = conn;
            let mut up_r = BufReader::new(up.try_clone().unwrap());
            while let Ok(Some((raw, body))) = read_http(&mut down_r) {
                if raw.starts_with(b"POST ") && raw.windows(7).any(|w| w == b"_search") {
                    let _ = tx.send(String::from_utf8_lossy(&body).into_owned());
                }
                if up.write_all(&raw).is_err() {
                    break;
                }
                let Ok(Some((resp, _))) = read_http(&mut up_r) else { break };
                if down_w.write_all(&resp).is_err() {
                    break;
                }
            }
        }
    });
    queries
        .iter()
        .map(|q| {
            while rx.try_recv().is_ok() {}
            let _ = Command::new(xj)
                .args(["search", "--url", &format!("http://127.0.0.1:{port}"), "-k", &k.to_string(), "--json", &q.text])
                .env("XERJ_API_KEY", key)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            rx.recv_timeout(Duration::from_secs(60)).unwrap_or_default()
        })
        .collect()
}

fn proc_mem(pid: &str) -> Value {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let field = |name: &str| status.lines().find_map(|l| l.strip_prefix(name)).and_then(|l| l.split_whitespace().next()).and_then(|v| v.parse::<f64>().ok());
    let pss = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("Pss:")).and_then(|l| l.split_whitespace().next()).and_then(|v| v.parse::<f64>().ok()));
    let mb = |kb: Option<f64>| kb.map(|k| json!(r1(k / 1024.0))).unwrap_or(Value::Null);
    json!({"rss_mb": mb(field("VmRSS:")), "peak_rss_mb": mb(field("VmHWM:")), "pss_mb": mb(pss)})
}

fn dir_mb(d: &Path) -> f64 {
    let mut ps = Vec::new();
    walk(d, &mut ps);
    r1(ps.iter().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum::<u64>() as f64 / 1e6)
}

/// Drop this file's pages from the page cache (clean pages only; other processes' files are not touched).
fn evict(files: &[PathBuf]) {
    for p in files {
        if let Ok(f) = std::fs::File::open(p) {
            use std::os::fd::AsRawFd;
            unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
        }
    }
}

fn all_files(d: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    walk(d, &mut v);
    v
}

struct Serve {
    child: std::process::Child,
    conn: BufReader<UnixStream>,
    write: UnixStream,
    started: Duration,
}

impl Serve {
    fn start(wf: &str, corpus: &str, sock: &Path, env: &[(&str, String)]) -> Serve {
        let _ = std::fs::remove_file(sock);
        let t = Instant::now();
        let mut c = Command::new(wf);
        c.args(["folder-search", "serve", corpus, "--socket", &sock.to_string_lossy()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        for (k, v) in env {
            c.env(k, v);
        }
        let child = c.spawn().expect("spawn serve");
        let conn = loop {
            if let Ok(s) = UnixStream::connect(sock) {
                break s;
            }
            std::thread::sleep(Duration::from_millis(1));
            assert!(t.elapsed() < Duration::from_secs(120), "serve did not come up");
        };
        let write = conn.try_clone().unwrap();
        Serve { child, conn: BufReader::new(conn), write, started: t.elapsed() }
    }
    fn ask(&mut self, q: &str, k: usize, corpus: &str) -> Vec<String> {
        let req = json!({"q": q, "n": k}).to_string();
        writeln!(self.write, "{req}").unwrap();
        let mut line = String::new();
        self.conn.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        dedupe(v["hits"].as_array().into_iter().flatten().map(|h| {
            let p = h["path"].as_str().unwrap_or("");
            p.strip_prefix(&format!("{corpus}/")).unwrap_or(p).to_string()
        }))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let corpus = args.get(1).expect("usage: webfold-xerj-h2h <corpus-dir> [options]").trim_end_matches('/').to_string();
    let n: usize = flag("--n").and_then(|v| v.parse().ok()).unwrap_or(60);
    let k: usize = flag("--k").and_then(|v| v.parse().ok()).unwrap_or(10);
    let seed: u64 = flag("--seed").and_then(|v| v.parse().ok()).unwrap_or(7);
    let sampler = flag("--sampler").unwrap_or_else(|| "v1".into());
    let cold_n: usize = flag("--cold").and_then(|v| v.parse().ok()).unwrap_or(0);
    let arms: Vec<String> = flag("--arms").unwrap_or_else(|| "wf-oneshot,wf-serve,xerj-cli,xerj-http".into()).split(',').map(String::from).collect();
    let want = |a: &str| arms.iter().any(|x| x == a);
    let wf = std::env::var("WEBFOLD_BIN").expect("WEBFOLD_BIN");
    let wf_old = std::env::var("WEBFOLD_OLD_BIN").ok();
    let xj = std::env::var("XERJ_BIN").unwrap_or_default();
    let key = std::env::var("XERJ_API_KEY").unwrap_or_default();
    let node = host_port(&flag("--xerj-url").unwrap_or_else(|| "http://127.0.0.1:9200".into()));
    let scratch = PathBuf::from(flag("--scratch").unwrap_or_else(|| "/tmp/xerj-h2h-scratch".into()));
    let _ = std::fs::create_dir_all(&scratch);
    // webfold keeps its saved index in a private directory so its size and cold state are ours to read and evict.
    let cache_dir = scratch.join("wf-cache");
    let cache_dir_old = scratch.join("wf-cache-old");
    let wf_env = [("WEBFOLD_CACHE_DIR", cache_dir.to_string_lossy().into_owned())];

    let mut paths = Vec::new();
    walk(Path::new(&corpus), &mut paths);
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    for p in paths {
        if let Ok(text) = std::fs::read_to_string(&p) {
            files.insert(p.strip_prefix(&corpus).unwrap().to_string_lossy().into_owned(), text);
        }
    }
    let mut df: HashMap<String, usize> = HashMap::new();
    for t in files.values() {
        for w in tokens(t).into_iter().collect::<HashSet<_>>() {
            *df.entry(w).or_default() += 1;
        }
    }
    let queries = if sampler == "v2" { sample_v2(&files, &df, n, seed) } else { sample_v1(&files, &df, n, seed) };
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let mut res = json!({"corpus": corpus, "files": files.len(), "bytes": files.values().map(String::len).sum::<usize>(),
        "queries": queries.len(), "sampler": sampler, "seed": seed, "k": k, "cores": std::thread::available_parallelism().map_or(0, usize::from),
        "loadavg_at_start": load.trim()});
    let cmd = |bin: &str, env: &[(&str, String)], a: &[&str]| -> Ran {
        let mut c = Command::new(bin);
        c.args(a);
        for (k, v) in env {
            c.env(k, v);
        }
        run(&mut c)
    };

    // ---- index builds ----
    let mut index = serde_json::Map::new();
    if args.iter().any(|a| a == "--index") {
        let r = cmd(&xj, &[("XERJ_API_KEY", key.clone())], &["autoindex", &corpus]);
        index.insert("xerj_autoindex_wall_s".into(), json!(r1(r.wall * 10.0) / 10.0));
        index.insert("xerj_autoindex_cpu_s".into(), json!(r1(r.cpu * 10.0) / 10.0));
    }
    let cache_files = |d: &Path| all_files(d);
    let skip_index = args.iter().any(|a| a == "--skip-index");
    for (label, bin, dir) in [("webfold", Some(wf.clone()), cache_dir.clone()), ("webfold_old", wf_old.clone(), cache_dir_old.clone())] {
        let Some(bin) = bin else { continue };
        if skip_index {
            // Still warm the saved index so the arms below read it.
            let env = [("WEBFOLD_CACHE_DIR", dir.to_string_lossy().into_owned())];
            if (label == "webfold") || want("wf-old") {
                let _ = cmd(&bin, &env, &["folder-search", &corpus, "warmup query", "-n", "1"]);
            }
            continue;
        }
        if label == "webfold_old" && !want("wf-old") {
            continue;
        }
        let env = [("WEBFOLD_CACHE_DIR", dir.to_string_lossy().into_owned())];
        let (mut nocache, mut nocache_cpu, mut save, mut save_cpu) = (vec![], vec![], vec![], vec![]);
        for _ in 0..5 {
            let r = cmd(&bin, &env, &["folder-search", &corpus, "warmup query", "-n", "1", "--no-cache"]);
            nocache.push(r.wall);
            nocache_cpu.push(r.cpu);
            for f in cache_files(&dir) {
                let _ = std::fs::remove_file(f);
            }
            let r = cmd(&bin, &env, &["folder-search", &corpus, "warmup query", "-n", "1"]);
            save.push(r.wall);
            save_cpu.push(r.cpu);
        }
        index.insert(format!("{label}_build_no_cache_s"), json!({"median": r3(pct(&nocache, 0.5)), "min": r3(pct(&nocache, 0.0)), "max": r3(pct(&nocache, 1.0)), "cpu_median": r3(pct(&nocache_cpu, 0.5)), "runs": nocache.len()}));
        index.insert(format!("{label}_build_and_save_s"), json!({"median": r3(pct(&save, 0.5)), "min": r3(pct(&save, 0.0)), "max": r3(pct(&save, 1.0)), "cpu_median": r3(pct(&save_cpu, 0.5)), "runs": save.len()}));
        let sz: u64 = cache_files(&dir).iter().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum();
        index.insert(format!("{label}_index_on_disk_mb"), json!(r1(sz as f64 / 1e6)));
    }
    if let Some(d) = flag("--xerj-data") {
        index.insert("xerj_data_mb".into(), json!(dir_mb(Path::new(&d))));
    }
    res["index"] = Value::Object(index);

    // ---- the arms ----
    let mut rows: BTreeMap<(String, &str, &str), Vec<Row>> = BTreeMap::new();
    let mut arm_extra = serde_json::Map::new();
    let mut push = |arm: &str, q: &Query, ranked: &[String], wall: f64, cpu: f64, rss: u64| {
        rows.entry((arm.to_string(), q.kind, q.style)).or_default().push(Row { rank: rank_of(ranked, &q.right), wall, cpu, maxrss_kb: rss });
    };

    if want("wf-old") {
        if let Some(old) = &wf_old {
            let env = [("WEBFOLD_CACHE_DIR", cache_dir_old.to_string_lossy().into_owned())];
            for q in &queries {
                let r = cmd(old, &env, &["folder-search", &corpus, &q.text, "-n", &k.to_string()]);
                push("wf-old", q, &parse_webfold(&r.out, &corpus), r.wall, r.cpu, r.maxrss_kb);
            }
        }
    }
    if want("wf-oneshot") {
        for q in &queries {
            let r = cmd(&wf, &wf_env, &["folder-search", &corpus, &q.text, "-n", &k.to_string()]);
            push("wf-oneshot", q, &parse_webfold(&r.out, &corpus), r.wall, r.cpu, r.maxrss_kb);
        }
    }
    if want("wf-serve") {
        let sock = scratch.join("serve.sock");
        let mut s = Serve::start(&wf, &corpus, &sock, &wf_env);
        let pid = s.child.id().to_string();
        let first = Instant::now();
        let _ = s.ask("warmup query", k, &corpus);
        let first_ms = first.elapsed().as_secs_f64() * 1000.0;
        let idle = proc_mem(&pid);
        for q in &queries {
            let t = Instant::now();
            let ranked = s.ask(&q.text, k, &corpus);
            push("wf-serve", q, &ranked, t.elapsed().as_secs_f64(), 0.0, 0);
        }
        arm_extra.insert("wf-serve".into(), json!({"start_to_ready_ms": r1(s.started.as_secs_f64() * 1000.0), "first_query_ms": r1(first_ms), "memory_idle": idle, "memory_after_queries": proc_mem(&pid)}));
        let _ = s.child.kill();
        let _ = s.child.wait();
    }
    let mut bodies: Vec<String> = Vec::new();
    if (want("xerj-http") || want("xerj-cli")) && !xj.is_empty() {
        if want("xerj-http") {
            bodies = capture_bodies(&xj, &node, &key, k, &queries);
            // A query whose body was not captured (the CLI timed out or failed) would score as a miss for xerj.
            let empty = bodies.iter().filter(|b| b.is_empty()).count();
            if empty > 0 {
                eprintln!("WARNING: {empty} of {} xerj request bodies were not captured; those queries are scored as misses", bodies.len());
            }
            arm_extra.insert("xerj-capture".into(), json!({"queries": bodies.len(), "empty_bodies": empty}));
        }
        if want("xerj-cli") {
            for q in &queries {
                let r = cmd(&xj, &[("XERJ_API_KEY", key.clone())], &["search", "-k", &k.to_string(), "--json", &q.text]);
                push("xerj-cli", q, &parse_xerj(&r.out, &corpus), r.wall, r.cpu, r.maxrss_kb);
            }
        }
        if want("xerj-http") {
            let s = TcpStream::connect(&node).expect("connect to the xerj node");
            s.set_nodelay(true).ok();
            let mut w = s.try_clone().unwrap();
            let mut r = BufReader::new(s);
            for (q, body) in queries.iter().zip(&bodies) {
                let req = format!("POST /ax-*/_search?savings=false HTTP/1.1\r\nhost: {node}\r\nauthorization: ApiKey {key}\r\ncontent-type: application/json\r\ncontent-length: {}\r\naccept: */*\r\n\r\n{body}", body.len());
                let t = Instant::now();
                w.write_all(req.as_bytes()).unwrap();
                let resp = read_http(&mut r).ok().flatten();
                let wall = t.elapsed().as_secs_f64();
                let text = resp.map(|(_, b)| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
                push("xerj-http", q, &parse_xerj(&text, &corpus), wall, 0.0, 0);
            }
            if let Some(pid) = flag("--xerj-pid") {
                arm_extra.insert("xerj-http".into(), json!({"memory_after_queries": proc_mem(&pid)}));
            }
        }
    }

    // ---- cold: this process's own files are evicted from the page cache first ----
    if cold_n > 0 {
        let mut cold = serde_json::Map::new();
        let subset: Vec<&Query> = queries.iter().step_by((queries.len() / cold_n).max(1)).take(cold_n).collect();
        let mut evictable = all_files(Path::new(&corpus));
        evictable.extend(cache_files(&cache_dir));
        if want("wf-oneshot") {
            let mut ms = Vec::new();
            for q in &subset {
                evict(&evictable);
                ms.push(cmd(&wf, &wf_env, &["folder-search", &corpus, &q.text, "-n", &k.to_string()]).wall * 1000.0);
            }
            cold.insert("wf-oneshot".into(), json!({"n": ms.len(), "median_ms": r1(pct(&ms, 0.5)), "max_ms": r1(pct(&ms, 1.0))}));
        }
        if want("wf-serve") {
            let sock = scratch.join("serve.sock");
            evict(&evictable);
            let mut s = Serve::start(&wf, &corpus, &sock, &wf_env);
            let t = Instant::now();
            let _ = s.ask(&subset[0].text, k, &corpus);
            cold.insert("wf-serve".into(), json!({"start_to_ready_ms": r1(s.started.as_secs_f64() * 1000.0), "first_query_ms": r1(t.elapsed().as_secs_f64() * 1000.0)}));
            let _ = s.child.kill();
            let _ = s.child.wait();
        }
        if want("xerj-http") && !bodies.is_empty() {
            if let Some(d) = flag("--xerj-data") {
                let data = all_files(Path::new(&d));
                let s = TcpStream::connect(&node).expect("connect to the xerj node");
                let mut w = s.try_clone().unwrap();
                let mut r = BufReader::new(s);
                let mut ms = Vec::new();
                for (i, _) in subset.iter().enumerate() {
                    evict(&data);
                    let body = &bodies[(i * (queries.len() / cold_n).max(1)).min(bodies.len() - 1)];
                    let req = format!("POST /ax-*/_search?savings=false HTTP/1.1\r\nhost: {node}\r\nauthorization: ApiKey {key}\r\ncontent-type: application/json\r\ncontent-length: {}\r\naccept: */*\r\n\r\n{body}", body.len());
                    let t = Instant::now();
                    w.write_all(req.as_bytes()).unwrap();
                    let _ = read_http(&mut r);
                    ms.push(t.elapsed().as_secs_f64() * 1000.0);
                }
                cold.insert("xerj-http".into(), json!({"note": "node data files evicted before each query; pages the node holds mapped may survive", "n": ms.len(), "median_ms": r1(pct(&ms, 0.5)), "max_ms": r1(pct(&ms, 1.0))}));
            }
        }
        res["cold"] = Value::Object(cold);
    }

    let mut results = serde_json::Map::new();
    let mut all: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for ((arm, kind, style), v) in &rows {
        results.entry(arm.clone()).or_insert_with(|| json!({}))[format!("{kind}/{style}")] = summarize(v);
        all.entry(arm.clone()).or_default().extend(v.iter().copied());
    }
    let mut overall = serde_json::Map::new();
    for (arm, v) in &all {
        overall.insert(arm.clone(), summarize(v));
    }
    results.insert("all".into(), Value::Object(overall));
    res["results"] = Value::Object(results);
    res["arms_extra"] = Value::Object(arm_extra);
    if let Some(pid) = flag("--xerj-pid") {
        res["xerj_node_memory"] = proc_mem(&pid);
    }
    println!("{}", serde_json::to_string_pretty(&res).unwrap());
    if let Some(p) = flag("--json") {
        std::fs::write(p, serde_json::to_string_pretty(&res).unwrap()).unwrap();
    }
}
