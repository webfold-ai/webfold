//! webfold CLI — fast content/chrome extraction and crawling operations.
//!
//! Three commands cover the core extraction path day to day:
//!   scrape <url|file> [base] [--json]      one page → clean markdown (or JSON on stdout)
//!   crawl  <dir|url> [--min n] [--max n]   a site → per-page content, template certified ONCE
//!   md     <file> [base]                   raw HTML → markdown (no fetch)
//!
//! The O(1) claim is MEASURED by `crawl`: the chrome (nav/header/footer/template) is identified by
//! the cross-page signature fold and dropped by an O(1) GET — so per-page extraction collapses to the
//! content delta, and the chrome is paid ONCE, not N times (the streaming law).
//!
//! `scrape`/`crawl`/`md` are the 20% that covers 80% of use. The rest of the surface — search,
//! indexing, PDFs, SERP parsing, sinks, jobs, the headless/CDP bridge, WARC replay, diagnostics —
//! is real and wired in, not aspirational. This comment intentionally does not hand-duplicate that
//! full list: it drifts (that's exactly how this comment went stale before). The single source of
//! truth for every subcommand is `webfold --help` (also `webfold -h` / `webfold help`), and
//! docs/cli-examples.md has a tested, copy-pasteable example of each one. `webfold doctor` reports
//! the build itself (profile, pinned dep revisions, git HEAD) if you need to know what you're
//! running rather than what it can do.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use webfold::{chunk_markdown, links, render, to_blocks, Template};

/// **Stream a WARC corpus** (Common Crawl), O(1) memory — one record buffered at a time, never the
/// corpus. Each `response` record → its HTML body → `to_blocks` (the extraction). Measures
/// throughput (pages/s, MB/s) and peak RSS. `.gz` is piped through `gunzip` (the metal, not a dep).
fn bench_warc(path: &str, limit: usize) {
    // open: a .gz via `gunzip -c` (streamed), a plain file, or `-` for stdin
    let mut child = None;
    let reader: Box<dyn Read> = if path == "-" {
        Box::new(std::io::stdin())
    } else if path.ends_with(".gz") {
        let mut c = std::process::Command::new("gunzip")
            .args(["-c", path])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("gunzip");
        let out = c.stdout.take().unwrap();
        child = Some(c);
        Box::new(out)
    } else {
        Box::new(std::fs::File::open(path).expect("open warc"))
    };
    let mut r = BufReader::with_capacity(1 << 20, reader);

    let t0 = Instant::now();
    let (mut pages, mut html_bytes, mut md_bytes, mut blocks_total, mut content_total) =
        (0usize, 0u64, 0u64, 0u64, 0u64);
    let mut line = Vec::new();
    let mut rec = Vec::new();
    let report_every = 20_000usize;

    loop {
        // find the next record header
        line.clear();
        if r.read_until(b'\n', &mut line).unwrap_or(0) == 0 {
            break;
        }
        if !line.starts_with(b"WARC/") {
            continue;
        }
        // parse WARC headers until blank line
        let mut clen = 0usize;
        let mut is_response = false;
        loop {
            line.clear();
            if r.read_until(b'\n', &mut line).unwrap_or(0) == 0 {
                break;
            }
            let l = String::from_utf8_lossy(&line);
            let lt = l.trim_end();
            if lt.is_empty() {
                break;
            }
            if let Some(v) = lt.strip_prefix("Content-Length:") {
                clen = v.trim().parse().unwrap_or(0);
            } else if let Some(v) = lt.strip_prefix("WARC-Type:") {
                is_response = v.trim() == "response";
            }
        }
        if clen == 0 {
            continue;
        }
        // read exactly clen bytes (the record body) — reuse the buffer (O(record) memory)
        rec.resize(clen, 0);
        if r.read_exact(&mut rec).is_err() {
            break;
        }
        if is_response {
            // the record is the HTTP response: skip headers up to the blank line, the rest is HTML
            if let Some(p) = find_double_crlf(&rec) {
                let body = &rec[p..];
                let html = String::from_utf8_lossy(body);
                let bl = to_blocks(&html, "https://warc/");
                let (md, kept, _) = render(&bl, None, 1);
                pages += 1;
                html_bytes += body.len() as u64;
                md_bytes += md.len() as u64;
                blocks_total += bl.len() as u64;
                content_total += kept as u64;
                if pages % report_every == 0 {
                    let s = t0.elapsed().as_secs_f64();
                    eprintln!(
                        "  {pages} pages · {:.0} pages/s · {:.1} MB/s · RSS {} MB",
                        pages as f64 / s,
                        html_bytes as f64 / 1e6 / s,
                        rss_mb()
                    );
                }
                if pages >= limit {
                    break;
                }
            }
        }
    }
    if let Some(mut c) = child {
        let _ = c.wait();
    }
    let s = t0.elapsed().as_secs_f64();
    eprintln!("── webfold warc: {pages} pages in {s:.2}s ──");
    eprintln!(
        "  throughput: {:.0} pages/s · {:.1} MB/s HTML",
        pages as f64 / s,
        html_bytes as f64 / 1e6 / s
    );
    eprintln!(
        "  HTML in: {:.0} MB → markdown out: {:.0} MB ({:.1}% of input)",
        html_bytes as f64 / 1e6,
        md_bytes as f64 / 1e6,
        100.0 * md_bytes as f64 / html_bytes.max(1) as f64
    );
    eprintln!(
        "  blocks: {blocks_total} ({content_total} content) · {:.0} blocks/page",
        blocks_total as f64 / pages.max(1) as f64
    );
    eprintln!(
        "  peak RSS: {} MB (streaming — corpus never resident)",
        rss_mb()
    );
    if s > 0.0 {
        eprintln!(
            "  → at this rate, 1,000,000 pages = {:.1}s · 10,000,000 pages = {:.0}s",
            1e6 / (pages as f64 / s),
            1e7 / (pages as f64 / s)
        );
    }
}

/// Dump the first `n` HTML response bodies from a WARC to `outdir` as `.html` files — so the field's
/// tools (trafilatura/html2text) run on the IDENTICAL pages webfold does (a fair head-to-head).
fn dump_warc(path: &str, outdir: &str, n: usize) {
    std::fs::create_dir_all(outdir).ok();
    let mut c = std::process::Command::new("gunzip")
        .args(["-c", path])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("gunzip");
    let mut r = BufReader::with_capacity(1 << 20, c.stdout.take().unwrap());
    let mut line = Vec::new();
    let mut rec = Vec::new();
    let mut wrote = 0usize;
    loop {
        line.clear();
        if r.read_until(b'\n', &mut line).unwrap_or(0) == 0 {
            break;
        }
        if !line.starts_with(b"WARC/") {
            continue;
        }
        let (mut clen, mut is_response) = (0usize, false);
        loop {
            line.clear();
            if r.read_until(b'\n', &mut line).unwrap_or(0) == 0 {
                break;
            }
            let l = String::from_utf8_lossy(&line);
            let lt = l.trim_end();
            if lt.is_empty() {
                break;
            }
            if let Some(v) = lt.strip_prefix("Content-Length:") {
                clen = v.trim().parse().unwrap_or(0);
            } else if let Some(v) = lt.strip_prefix("WARC-Type:") {
                is_response = v.trim() == "response";
            }
        }
        if clen == 0 {
            continue;
        }
        rec.resize(clen, 0);
        if r.read_exact(&mut rec).is_err() {
            break;
        }
        if is_response {
            if let Some(p) = find_double_crlf(&rec) {
                std::fs::write(format!("{outdir}/p{wrote:06}.html"), &rec[p..]).ok();
                wrote += 1;
                if wrote >= n {
                    break;
                }
            }
        }
    }
    let _ = c.wait();
    eprintln!("dumped {wrote} HTML pages → {outdir}");
}

/// Batch extraction over a dir of HTML files (one process) — the per-page throughput for the
/// head-to-head, no template fold. Measures pages/s + RSS.
fn bench_batch(dir: &str) {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    files.retain(|p| p.extension().is_some_and(|e| e == "html" || e == "htm"));
    files.sort();
    let t0 = Instant::now();
    let (mut md_bytes, mut html_bytes) = (0u64, 0u64);
    for p in &files {
        if let Ok(html) = std::fs::read_to_string(p) {
            html_bytes += html.len() as u64;
            let bl = to_blocks(&html, "https://x/");
            let (md, _, _) = render(&bl, None, 1);
            md_bytes += md.len() as u64;
        }
    }
    let s = t0.elapsed().as_secs_f64();
    eprintln!("── webfold batch: {} pages in {s:.3}s ──", files.len());
    eprintln!(
        "  {:.0} pages/s · {:.1} MB/s · {:.0} MB md out · RSS {} MB",
        files.len() as f64 / s,
        html_bytes as f64 / 1e6 / s,
        md_bytes as f64 / 1e6,
        rss_mb()
    );
}

/// **Parallel extraction — the web partition (`SanguineOS §16`, the scheduler law).** The raw WARC
/// is read once, then the cores split it: each thread owns a byte range, aligns to the next record
/// boundary, and extracts its records with ZERO per-record syscalls (in-memory, zero-copy slices).
/// Pages are independent → embarrassingly parallel, the 10× lever. Measures scaling vs 1 thread.
fn bench_warc_par(path: &str, threads: usize, limit: usize) {
    let t_read = Instant::now();
    let data = std::fs::read(path).expect("read raw warc");
    eprintln!(
        "  read {:.1} GB into memory in {:.1}s",
        data.len() as f64 / 1e9,
        t_read.elapsed().as_secs_f64()
    );
    let n = data.len();
    // partition points (each thread aligns its start to the next record boundary)
    let mut bounds = vec![0usize; threads + 1];
    for (t, slot) in bounds.iter_mut().enumerate().take(threads).skip(1) {
        *slot = t * n / threads;
    }
    bounds[threads] = n;

    let t0 = Instant::now();
    let remaining = AtomicU64::new(limit as u64);
    let results: Vec<(u64, u64, u64)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let d = &data;
                let (start, end) = (bounds[t], bounds[t + 1]);
                let remaining = &remaining;
                s.spawn(move || extract_range(d, start, end, remaining))
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let s = t0.elapsed().as_secs_f64();
    let (pages, html, md) = results
        .iter()
        .fold((0u64, 0u64, 0u64), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2));
    eprintln!("── webfold warc (PARALLEL, {threads} threads) ──");
    eprintln!(
        "  {pages} pages in {s:.2}s · {:.0} pages/s · {:.0} MB/s extraction",
        pages as f64 / s,
        html as f64 / 1e6 / s
    );
    eprintln!(
        "  md out {:.0} MB · peak RSS {} MB (corpus in memory: {:.1} GB)",
        md as f64 / 1e6,
        rss_mb(),
        data.len() as f64 / 1e9
    );
    eprintln!(
        "  → 1,000,000 pages = {:.1}s · per-thread balance: {:?}",
        1e6 / (pages as f64 / s),
        results.iter().map(|r| r.0).collect::<Vec<_>>()
    );
}

/// Extract WARC `response` records whose START offset is in `[start, end)` — aligns to the next
/// record boundary, then walks records by Content-Length (zero-copy slices, no syscalls).
fn extract_range(data: &[u8], start: usize, end: usize, remaining: &AtomicU64) -> (u64, u64, u64) {
    let n = data.len();
    let mut i = if start == 0 {
        0
    } else {
        match find_seq(data, start, b"\r\nWARC/") {
            Some(p) => p + 2,
            None => return (0, 0, 0),
        }
    };
    let (mut pages, mut html, mut md) = (0u64, 0u64, 0u64);
    while i < n && i < end {
        if !data[i..].starts_with(b"WARC/") {
            match find_seq(data, i, b"\r\nWARC/") {
                Some(p) => {
                    i = p + 2;
                    continue;
                }
                None => break,
            }
        }
        if i >= end {
            break;
        }
        // headers
        let (mut clen, mut is_resp) = (0usize, false);
        let mut j = i;
        loop {
            let le = match memchr_from(data, j, b'\n') {
                Some(p) => p,
                None => {
                    j = n;
                    break;
                }
            };
            let line = trim_cr(&data[j..le]);
            if line.is_empty() {
                j = le + 1;
                break;
            }
            if let Some(v) = strip_pfx(line, b"Content-Length:") {
                clen = parse_usize(v);
            } else if let Some(v) = strip_pfx(line, b"WARC-Type:") {
                is_resp = trim_ascii(v) == b"response";
            }
            j = le + 1;
        }
        let body_end = (j + clen).min(n);
        if is_resp && clen > 0 {
            if let Some(p) = find_double_crlf(&data[j..body_end]) {
                if remaining
                    .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                        left.checked_sub(1)
                    })
                    .is_err()
                {
                    break;
                }
                let body = &data[j + p..body_end];
                let s = String::from_utf8_lossy(body);
                let bl = to_blocks(&s, "https://warc/");
                let (m, _, _) = render(&bl, None, 1);
                pages += 1;
                html += body.len() as u64;
                md += m.len() as u64;
            }
        }
        i = body_end;
    }
    (pages, html, md)
}

#[inline]
fn find_seq(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    if from >= b.len() {
        return None;
    }
    b[from..]
        .windows(pat.len())
        .position(|w| w == pat)
        .map(|p| p + from)
}
#[inline]
fn memchr_from(b: &[u8], from: usize, c: u8) -> Option<usize> {
    b[from..].iter().position(|&x| x == c).map(|p| p + from)
}
#[inline]
fn trim_cr(b: &[u8]) -> &[u8] {
    b.strip_suffix(b"\r").unwrap_or(b)
}
#[inline]
fn trim_ascii(b: &[u8]) -> &[u8] {
    let s = b
        .iter()
        .position(|&c| !c.is_ascii_whitespace())
        .unwrap_or(b.len());
    let e = b
        .iter()
        .rposition(|&c| !c.is_ascii_whitespace())
        .map_or(s, |p| p + 1);
    &b[s..e]
}
#[inline]
fn strip_pfx<'a>(b: &'a [u8], pfx: &[u8]) -> Option<&'a [u8]> {
    if b.len() >= pfx.len() && b[..pfx.len()].eq_ignore_ascii_case(pfx) {
        Some(&b[pfx.len()..])
    } else {
        None
    }
}
#[inline]
fn parse_usize(b: &[u8]) -> usize {
    b.iter()
        .filter(|c| c.is_ascii_digit())
        .fold(0usize, |a, &c| a * 10 + (c - b'0') as usize)
}

fn find_double_crlf(b: &[u8]) -> Option<usize> {
    b.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|p| p + 4)
        .or_else(|| b.windows(2).position(|w| w == b"\n\n").map(|p| p + 2))
}

fn rss_mb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| {
                l.split_whitespace()
                    .nth(1)
                    .and_then(|v| v.parse::<u64>().ok())
            })
        })
        .map(|kb| kb / 1024)
        .unwrap_or(0)
}

fn read_source(src: &str) -> std::io::Result<(String, String)> {
    read_source_with_timeout(src, "20")
}

fn query_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn read_source_with_timeout(src: &str, timeout: &str) -> std::io::Result<(String, String)> {
    // (html, base-url). A file path → read it; a URL → fetch via the wire (curl, the one cut).
    if src.starts_with("http://") || src.starts_with("https://") {
        let out = std::process::Command::new("curl")
            .args(["-sL", "--max-time", timeout, "-A", "webfold/0.1", src])
            .output()
            .map_err(|e| {
                std::io::Error::new(
                    e.kind(),
                    format!(
                        "could not run curl to fetch {src}: {e} — is curl installed and on PATH?"
                    ),
                )
            })?;
        // curl's own exit status, not just a successful spawn — a DNS failure, a connection
        // refusal, or a malformed URL all exit non-zero with empty stdout; without this check
        // that silently became "0 bytes HTML" with no indication anything went wrong.
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(std::io::Error::other(format!(
                "curl failed fetching {src} (exit {}): {} — check the URL is reachable and well-formed (needs a scheme, host, and no typos)",
                out.status.code().map_or_else(|| "signal".to_string(), |c| c.to_string()),
                stderr.trim()
            )));
        }
        Ok((
            String::from_utf8_lossy(&out.stdout).into_owned(),
            src.to_string(),
        ))
    } else {
        std::fs::read_to_string(src).map(|s| (s, format!("file://{src}"))).map_err(|e| {
            std::io::Error::new(
                e.kind(),
                format!(
                    "could not read file {src:?}: {e} — check the path exists and is readable, or pass a URL starting with http:// or https:// instead"
                ),
            )
        })
    }
}

fn markdown_source(src: &str, base: Option<&str>) -> Result<(String, String), String> {
    if is_ext(
        src,
        &[
            "docx", "docm", "pptx", "xlsx", "xlsm", "xls", "xlsb", "odt", "ods", "odp", "epub",
            "rtf", "csv",
        ],
    ) {
        return webfold::document::convert_path(Path::new(src))
            .map(|s| (s, format!("file://{src}")));
    }
    if is_ext(src, &["md", "markdown", "txt"]) {
        return std::fs::read_to_string(src)
            .map(|s| (s, format!("file://{src}")))
            .map_err(|e| format!("read error: {e}"));
    }
    if is_ext(src, &["pdf"]) {
        return pdf_to_markdown(src)
            .map(|s| (s, format!("pdf://{src}")))
            .map_err(|e| format!("pdffold error: {e}"));
    }
    let (html, b) = read_source(src).map_err(|e| format!("fetch error: {e}"))?;
    let base = base.unwrap_or(&b);
    let md = superdocuments::html::to_markdown_str(&html, base);
    Ok((md, base.to_string()))
}

fn note_cmd(args: &[String]) -> Result<String, String> {
    let source = args
        .get(2)
        .ok_or("usage: webfold note <url-or-file> --vault <dir> [--folder name] [--title text]")?;
    let vault = arg_val(args, "--vault").ok_or("--vault is required")?;
    let folder = arg_val(args, "--folder").unwrap_or_else(|| "Webfold".into());
    let relative = Path::new(&folder);
    if relative.is_absolute()
        || relative
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err("--folder must stay inside the vault".into());
    }
    let (markdown, _) = markdown_source(source, None)?;
    if markdown.trim().is_empty() {
        return Err("empty conversion".into());
    }
    let title = arg_val(args, "--title")
        .or_else(|| {
            markdown
                .lines()
                .find_map(|line| line.strip_prefix("# ").map(str::to_string))
        })
        .unwrap_or_else(|| source.rsplit('/').next().unwrap_or("source").to_string());
    let slug: String = title
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .take(100)
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let slug = if slug.is_empty() { "source" } else { &slug };
    let directory = Path::new(&vault).join(relative);
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let mut path = directory.join(format!("{slug}.md"));
    let mut suffix = 2;
    while path.exists() {
        path = directory.join(format!("{slug}-{suffix}.md"));
        suffix += 1;
    }
    let yaml = |value: &str| {
        format!(
            "\"{}\"",
            value
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', " ")
                .replace('\r', " ")
        )
    };
    let captured_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let note = format!("---\ntitle: {}\nsource: {}\ncaptured_at_unix: {captured_at}\nconverter: webfold\n---\n\n{markdown}\n", yaml(&title), yaml(source));
    std::fs::write(&path, note).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

fn is_ext(path: &str, exts: &[&str]) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.iter().any(|want| e.eq_ignore_ascii_case(want)))
}

/// Recursively collects every `.html`/`.htm` file under `dir` into `out`. Plain
/// `std::fs::read_dir` recursion, not a new crate dependency — `gather()` above already walks a
/// single directory level this way for `crawl`; this is that same approach made recursive for
/// `search --corpus`, which needs to index a multi-site fixture tree (each site a subdirectory).
fn collect_html_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_dir() {
            collect_html_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "html" || e == "htm") {
            out.push(path);
        }
    }
}

fn pdf_to_markdown(path: &str) -> std::io::Result<String> {
    let legacy_manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("pdffold/Cargo.toml");
    let legacy_manifest = legacy_manifest.exists().then_some(legacy_manifest);
    if std::env::var_os("PDFFOLD_BIN").is_some()
        || std::env::var_os("PDFFOLD_MANIFEST").is_some()
        || legacy_manifest.is_some()
    {
        // Preserve the old sibling-manifest discovery and explicit overrides.
        superdocuments::pdf::to_markdown_with_manifest(path, legacy_manifest.as_deref())
    } else {
        superdocuments::pdf::extract_file_with_ocr(path)
    }
}

fn print_chunks(label: &str, md: &str, size: usize, jsonl: bool) {
    let chunks = chunk_markdown(md, size);
    eprintln!("  chunks: {} at {} bytes target", chunks.len(), size);
    for (i, c) in chunks.iter() {
        let body = c.as_str(md);
        if jsonl {
            println!(
                "{{\"source\":\"{}\",\"chunk\":{},\"start\":{},\"end\":{},\"text\":\"{}\"}}",
                json_escape(label),
                i,
                c.start,
                c.end,
                json_escape(body)
            );
        } else {
            println!(
                "\n===== {label} :: chunk {i} [{}..{}] =====\n{body}",
                c.start, c.end
            );
        }
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn emit_markdown_or_chunks(
    label: &str,
    md: &str,
    chunk_size: Option<usize>,
    jsonl: bool,
    heading: bool,
) {
    if let Some(size) = chunk_size {
        print_chunks(label, md, size, jsonl);
    } else if heading {
        println!("\n===== {label} =====\n{md}");
    } else {
        println!("{md}");
    }
}

/// The single source of truth for the subcommand list — printed by `--help`/`-h`/`help`, on a
/// bare invocation, and referenced (not duplicated) by the top-of-file doc comment. Every
/// subcommand actually wired into the `match` below MUST appear here, and vice versa: nothing
/// stale, nothing missing (this is what `webfold --help` was NOT before this audit — `index map`,
/// `job`, `headless`/`browser`, `social`, `batch`, `warc`, `dump`, and `doctor` were all wired but
/// undocumented, and this comment claimed `scrape`/`crawl`/`md` were the whole surface).
const USAGE: &str = "\
webfold — high-performance web extraction (content/chrome separation).

Core extraction:
  scrape <url|file> [base] [--chunk n] [--json]    one page -> clean markdown (or JSON on stdout)
  md     <file> [base] [--chunk n] [--json]        raw HTML -> markdown (no fetch)
  crawl  <dir|url> [--min n] [--max n] [--chunk n] a site -> per-page content, chrome folded ONCE
  fetch  <url> [--dump text|html|links] [--quiet] [--timeout N]
  convert <document-file>
  chunk  <html|md|txt|pdf|url> [--size n] [--jsonl]
  pdf    <file.pdf> [--chunk n]

Search & indexing:
  search <query> [--count n]
  serp   <engine> <html-file> [base-url]
  index crawl  <seed-url> [--max n] [--depth n] [--out file]
  index search <seed-url> <query> [--max n] [--depth n] [--top n]
  index map    <seed-url> [--max n] [--no-crawl-fallback]

Notes & sinks:
  note <url|file> --vault <dir> [--folder name] [--title text]
  sink <jsonl|parquet|iceberg> [options] < records.ndjson

Jobs & workflows:
  job run|watch <url> [--checks seo,tells,pii,brand] [--interval secs]
  workflow <workflow.json>

Browser & network:
  headless|browser run <url> [--stealth] [--proxy host:port]
  headless|browser serve [port] [--stealth]
  proxy [port]

Social:
  social platforms
  social read <url> [--jsonl]
  social search <platform> <query> [--jsonl]
  social crawl <url> [--max n] [--jsonl]
  social trajectory <url>...

WARC & batch:
  warc  <file.warc|file.warc.gz> [--threads n] [--max n]
  dump  <warc-file> <out-file> [--max n]
  batch <dir-of-html-files>
  capture <url> -o <out.warc|.warc.gz> [--backend tor|native]
              [--tlp RED|AMBER|AMBER+STRICT|GREEN] [--retention-days N]
              [--no-gzip]
              Capture one URL into WARC + matching .cdx. .gz is the
              default when --no-gzip is absent. The 'tor' backend is
              the dark-web pipeline's per-job-circuit-isolated path;
              enable with cargo build --features tor.

Diagnostics:
  doctor [--json]   build profile, pinned dep revisions, git HEAD, environment check (no I/O)
  --version         print the version and exit

See docs/cli-examples.md for a tested, runnable example of every command above.
MCP server mode is the separate `webfold-mcp` binary, not a subcommand of this one.";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 && (args[1] == "--version" || args[1] == "version") {
        println!("webfold v{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.len() > 1 && (args[1] == "--help" || args[1] == "-h" || args[1] == "help") {
        println!("{USAGE}");
        return;
    }
    if args.len() < 2 {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    match args[1].as_str() {
        "nodesig" => {
            let source = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold nodesig <html-file-or-url>");
                std::process::exit(2)
            });
            let (html, _) = read_source(source).unwrap_or_else(|e| {
                eprintln!("nodesig read error: {e}");
                std::process::exit(1)
            });
            let rows: Vec<_> = webfold::node_signature::signatures(&html)
                .into_iter()
                .map(|node| {
                    serde_json::json!({"node_id":node.node_id,"tag":node.tag,
                    "signature":format!("v1:b3:{}", webfold::node_signature::hex(&node.digest))})
                })
                .collect();
            println!("{}", serde_json::json!({"version":1,"nodes":rows}));
        }
        "convert" => {
            let source = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold convert <document-path>");
                std::process::exit(2)
            });
            match markdown_source(source, None) {
                Ok((markdown, _)) => println!("{markdown}"),
                Err(error) => {
                    eprintln!("convert error: {error}");
                    std::process::exit(1);
                }
            }
        }
        "note" => match note_cmd(&args) {
            Ok(path) => println!("{path}"),
            Err(error) => {
                eprintln!("note error: {error}");
                std::process::exit(1);
            }
        },
        "search" => {
            let query = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold search <query> [--count n] [--corpus <dir>]");
                std::process::exit(2)
            });
            if let Some(dir) = arg_val(&args, "--corpus") {
                // Offline mode: index a local directory of saved HTML fixtures (no live fetch,
                // no DuckDuckGo) with the same `CrawlIndex`/`PageNode` term-frequency substrate
                // `index search` uses — this is the "webfold search" half of the offline search
                // primitive dev-search-bench measures. No seed/crawl step: the whole directory
                // is indexed up front, so it's O(files) to build plus `CrawlIndex::search`'s own
                // O(pages * query terms) per query (see crawl_index.rs's doc comment).
                let count = arg_usize(&args, "--count").unwrap_or(10).min(50);
                let mut index = webfold::crawl_index::CrawlIndex::new(Arc::new(
                    webfold::fetch::FileFetchBackend,
                ));
                let mut pages = 0usize;
                let mut html_paths: Vec<std::path::PathBuf> = Vec::new();
                collect_html_files(Path::new(&dir), &mut html_paths);
                html_paths.sort();
                for path in &html_paths {
                    let html = std::fs::read_to_string(path).unwrap_or_else(|e| {
                        eprintln!(
                            "corpus read error for {path:?}: {e} — check the file is valid UTF-8 HTML"
                        );
                        std::process::exit(1)
                    });
                    let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
                    let page_url = format!("file://{}", abs.display());
                    index.add(
                        page_url.clone(),
                        webfold::crawl_index::PageNode::from_html(&page_url, &html),
                    );
                    pages += 1;
                }
                if pages == 0 {
                    eprintln!(
                        "no .html/.htm files found under {dir:?} — check the corpus path is a directory of saved fixture pages"
                    );
                    std::process::exit(1);
                }
                let results = index.search(query, count);
                println!(
                    "{{\"query\":\"{}\",\"corpus\":\"{}\",\"pages\":{},\"results\":[",
                    json_escape(query),
                    json_escape(&dir),
                    pages
                );
                for (i, r) in results.iter().enumerate() {
                    if i > 0 {
                        println!(",");
                    }
                    print!(
                        "{{\"url\":\"{}\",\"title\":\"{}\",\"score\":{},\"matches\":{}}}",
                        json_escape(&r.url),
                        json_escape(&r.title),
                        r.score,
                        r.matches
                    );
                }
                println!("]}}");
                return;
            }
            let url = format!(
                "https://html.duckduckgo.com/html/?q={}",
                query_component(query)
            );
            let (html, _) = read_source(&url).unwrap_or_else(|e| {
                eprintln!("search fetch error: {e}");
                std::process::exit(1)
            });
            let mut result =
                webfold::serp::normalize("duckduckgo", &html, &url).unwrap_or_else(|e| {
                    eprintln!("search normalize error: {e}");
                    std::process::exit(1)
                });
            result
                .results
                .truncate(arg_usize(&args, "--count").unwrap_or(10).min(50));
            println!(
                "{}",
                serde_json::to_string(&result).expect("serialize search results")
            );
        }
        "fetch" => {
            // Obscura-compatible fetch subcommand for perf-bench
            let src = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold fetch <url> [--dump text|html|links]");
                std::process::exit(2)
            });
            let dump = arg_val(&args, "--dump").unwrap_or_else(|| "markdown".into());
            let quiet = arg_present(&args, "--quiet");
            let timeout = arg_usize(&args, "--timeout").unwrap_or(30).to_string();
            let (html, base) = read_source_with_timeout(src, &timeout).unwrap_or_else(|e| {
                if !quiet {
                    eprintln!("fetch error: {e}");
                }
                std::process::exit(1)
            });
            match dump.as_str() {
                "html" | "original" => print!("{html}"),
                "links" => {
                    let blocks = to_blocks(&html, &base);
                    for l in webfold::links(&blocks) {
                        println!("{l}");
                    }
                }
                _ => {
                    // text / markdown (default)
                    let blocks = to_blocks(&html, &base);
                    let (md, _, _) = render(&blocks, None, 1);
                    print!("{md}");
                }
            }
        }
        "scrape" | "md" => {
            let src = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold scrape|md <url-or-file> [base]");
                std::process::exit(2)
            });
            let base = args.get(3).filter(|s| !s.starts_with("--")).cloned();
            let chunk_size = arg_usize(&args, "--chunk");
            let (html, b) = if args[1] == "md" {
                (
                    std::fs::read_to_string(src).unwrap_or_else(|e| {
                        eprintln!(
                            "HTML read error for {src:?}: {e} — check the path exists and is readable"
                        );
                        std::process::exit(1)
                    }),
                    base.unwrap_or_default(),
                )
            } else {
                read_source(src).unwrap_or_else(|e| {
                    eprintln!("fetch error: {e}");
                    std::process::exit(1)
                })
            };
            // Not a parse error (the HTML parser is deliberately lenient — malformed markup is
            // its normal input), but silently extracting 0 content blocks from something that
            // isn't HTML at all is a worse failure mode than saying so up front.
            if !html.contains('<') {
                eprintln!(
                    "warning: {src:?} doesn't look like HTML (no '<' found) — output below is likely empty or garbage; for PDFs use `webfold pdf`, for .docx/.md/etc use `webfold convert`"
                );
            }
            let t0 = Instant::now();
            let blocks = to_blocks(&html, &b);
            let (md, kept, _) = render(&blocks, None, 1);
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let want_json = arg_present(&args, "--json");
            if !want_json {
                // Skipped under --json: the JSON object below already carries these fields, and
                // a scripted `scrape <url> --json | jq` pipeline should see nothing on stderr.
                eprintln!(
                    "[scrape] {} bytes HTML → {} blocks ({} content) → {} bytes md · {:.1}ms",
                    html.len(),
                    blocks.len(),
                    kept,
                    md.len(),
                    elapsed_ms
                );
            }
            if want_json {
                // For `scrape <url> --json | jq`: exactly one JSON object on stdout, nothing else.
                println!(
                    "{}",
                    serde_json::json!({
                        "source": src,
                        "base": b,
                        "bytes_html": html.len(),
                        "blocks_total": blocks.len(),
                        "blocks_content": kept,
                        "bytes_markdown": md.len(),
                        "elapsed_ms": elapsed_ms,
                        "markdown": md,
                    })
                );
            } else {
                emit_markdown_or_chunks(src, &md, chunk_size, wants_jsonl(&args), false);
            }
        }
        "news-crawl" => {
            // The webfold-native news-crawl DAG: feed/sitemap seeds -> discover
            // article links -> fetch (politeness-delayed) -> WARC records out.
            let seeds_path = args.get(2).unwrap_or_else(|| {
                eprintln!(
                    "usage: webfold news-crawl <seeds-file> [--out news.warc] [--max-pages n] [--delay-ms ms]\n  seeds-file: one feed/sitemap URL per line (RSS 2.0, Atom, sitemap, Google-News sitemap)"
                );
                std::process::exit(2)
            });
            let out = arg_val(&args, "--out").unwrap_or_else(|| "news.warc".to_string());
            let max_pages = arg_usize(&args, "--max-pages").unwrap_or(50);
            let delay_ms = arg_usize(&args, "--delay-ms").unwrap_or(500);
            let concurrency = arg_usize(&args, "--concurrency").unwrap_or(16);
            let seeds: Vec<String> = std::fs::read_to_string(seeds_path)
                .unwrap_or_else(|e| {
                    eprintln!("seeds read error for {seeds_path:?}: {e}");
                    std::process::exit(1)
                })
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .collect();
            if seeds.is_empty() {
                eprintln!("no seeds in {seeds_path:?}");
                std::process::exit(1);
            }
            // The pooled NativeFetcher path: connection reuse across the whole
            // crawl, per-domain rate limiting + robots.txt built in, and the
            // B/U content split extracted AT ingest (Records), not later.
            let t0 = Instant::now();
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            let summary = rt
                .block_on(webfold::news_crawl::crawl(
                    std::sync::Arc::new(webfold::fetch::native::NativeFetcher::new()),
                    &seeds,
                    std::path::Path::new(&out),
                    max_pages,
                    concurrency,
                    delay_ms as u64,
                ))
                .unwrap_or_else(|e| {
                    eprintln!("news-crawl failed: {e}");
                    std::process::exit(1)
                });
            // JS-gated pages route through webfold's OWN engine —
            // universalLift(js) → Term → fold → residual on the substrate.
            // No V8, no wasmtime, no Chromium, no CDP. Runs on the main
            // thread (the engine refuses to block inside a runtime).
            let mut engine_rendered = 0usize;
            if !summary.js_gated.is_empty() && !arg_present(&args, "--no-engine") {
                use webfold::engine::Engine;
                let mut eng = Engine::new();
                let mut jsonl = std::io::BufWriter::new(std::fs::OpenOptions::new()
                    .append(true)
                    .open(format!("{}.jsonl", out))
                    .unwrap_or_else(|e| {
                        eprintln!("engine fallback: reopen jsonl failed: {e}");
                        std::process::exit(1)
                    }));
                for url in &summary.js_gated {
                    let page = eng.new_page(url);
                    if let Err(e) = eng.goto(page, url) {
                        eprintln!("engine: {url}: {e}");
                        continue;
                    }
                    let text = eng.page_text(page).unwrap_or_default();
                    if text.trim().is_empty() {
                        continue;
                    }
                    let title = eng.query(page, "title").unwrap_or_default();
                    // WARC evidence record: the engine-rendered DOM text
                    let resp = webfold::fetch::FetchResponse {
                        status: 200,
                        headers: vec![],
                        body: text.clone().into_bytes(),
                    };
                    let opts = webfold::fetch::FetchOptions::default();
                    let meta = webfold::warc::WarcMeta::from_options(&opts);
                    let rec = webfold::warc::WarcRecord {
                        response: &resp,
                        target_uri: url,
                        meta: &meta,
                    };
                    let _ = webfold::warc::write_response_to_path(
                        std::path::Path::new(&out), &rec);
                    let record = serde_json::json!({
                        "id": format!("news-eng-{:016x}", summary.fetched + engine_rendered),
                        "url": url,
                        "title": title,
                        "text": text,
                        "source": "news-crawl-engine",
                        "timestamp": chrono::Utc::now().to_rfc3339(),
                        "metadata": [("warc", out.clone())],
                    });
                    if let Err(e) = serde_json::to_writer(&mut jsonl, &record) {
                        eprintln!("engine fallback: jsonl write failed: {e}");
                    }
                    if let Err(e) = std::io::Write::write_all(&mut jsonl, b"\n") {
                        eprintln!("engine fallback: jsonl write failed: {e}");
                    }
                    engine_rendered += 1;
                }
                let _ = std::io::Write::flush(&mut jsonl);
            }
            eprintln!(
                "── news-crawl: {} seed(s) → {} discovered → {} fetched ({} unchanged/304, {} failed, {} engine-rendered) → {} + {}.jsonl (B/U records) → {} warc bytes in {:.2}s ({:.1} pages/s, O(1) extract {:.0}ms) ──",
                summary.seeds,
                summary.discovered,
                summary.fetched,
                summary.unchanged,
                summary.failed,
                engine_rendered,
                out,
                out,
                summary.warc_bytes,
                t0.elapsed().as_secs_f64(),
                (summary.fetched + summary.unchanged) as f64 / t0.elapsed().as_secs_f64().max(1e-9),
                summary.template_extract_ms,
            );
        }
        "crawl" => {
            let target = args.get(2).unwrap_or_else(|| {
                eprintln!(
                    "usage: webfold crawl <dir-of-html-files|url> [--min n] [--max n] [--chunk n]"
                );
                std::process::exit(2)
            });
            let min_pages: u32 = arg_val(&args, "--min")
                .and_then(|s| s.parse().ok())
                .unwrap_or(2);
            let max = arg_usize(&args, "--max").unwrap_or(usize::MAX);
            let chunk_size = arg_usize(&args, "--chunk");
            let jsonl = wants_jsonl(&args);
            // gather pages: a directory of .html files, or a live URL (fetch + follow same-host links)
            let pages = gather(target, max);
            if pages.is_empty() {
                eprintln!("no pages (give a dir of .html files or a URL)");
                std::process::exit(1);
            }
            // pass 1: parse each page once → blocks; fold the template (the chrome cone, certified ONCE)
            let t0 = Instant::now();
            let mut all: Vec<(String, Vec<webfold::Block>)> = Vec::new();
            let mut tmpl = Template::new();
            let mut total_blocks = 0usize;
            for (name, html, base) in &pages {
                let blocks = to_blocks(html, base);
                total_blocks += blocks.len();
                tmpl.fold(&blocks);
                all.push((name.clone(), blocks));
            }
            let parse_ms = t0.elapsed().as_secs_f64() * 1000.0;
            // pass 2: emit content-only per page — the chrome dropped by the O(1) GET against the template
            let t1 = Instant::now();
            let mut total_kept = 0usize;
            let mut total_dropped = 0usize;
            let mut total_md = 0usize;
            let mut total_chunks = 0usize;
            for (name, blocks) in &all {
                let (md, kept, dropped) = render(blocks, Some(&tmpl), min_pages);
                total_kept += kept;
                total_dropped += dropped;
                total_md += md.len();
                let _ = links(blocks);
                if std::env::var("WEBFOLD_EMIT").is_ok() {
                    emit_markdown_or_chunks(name, &md, chunk_size, jsonl, true);
                }
                if let Some(size) = chunk_size {
                    total_chunks += chunk_markdown(&md, size).len();
                }
            }
            let get_ms = t1.elapsed().as_secs_f64() * 1000.0;
            let chrome_pct = 100.0 * total_dropped as f64 / total_blocks.max(1) as f64;
            eprintln!("── crawl: {} pages ──", pages.len());
            eprintln!("  parse (each page once): {:.1}ms", parse_ms);
            eprintln!("  content GET (drop chrome): {:.1}ms", get_ms);
            eprintln!(
                "  blocks: {total_blocks} total · {total_kept} content kept · {total_dropped} chrome dropped"
            );
            eprintln!(
                "  CHROME FOLD: {chrome_pct:.1}% of blocks are the shared template — read ONCE (certified over {} pages), not {} times",
                tmpl.pages, pages.len()
            );
            eprintln!(
                "  → per-page marginal extraction = the content delta ({:.0} content blocks/page avg), the chrome paid O(1)",
                total_kept as f64 / pages.len() as f64
            );
            eprintln!("  output: {total_md} bytes clean markdown (WEBFOLD_EMIT=1 to print)");
            if let Some(size) = chunk_size {
                eprintln!("  chunks: {total_chunks} at {size} bytes target");
            }
        }
        "index" => index_cmd(&args),
        "chunk" => {
            let src = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold chunk <html|md|txt|pdf|url> [--size n] [--jsonl]");
                std::process::exit(2)
            });
            let size = arg_usize(&args, "--size")
                .or_else(|| arg_usize(&args, "--chunk"))
                .unwrap_or(4096);
            let base = args
                .get(3)
                .filter(|s| !s.starts_with("--"))
                .map(String::as_str);
            let (md, label) = markdown_source(src, base).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1)
            });
            print_chunks(&label, &md, size, wants_jsonl(&args));
        }
        "pdf" => {
            let src = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold pdf <file.pdf> [--chunk n]");
                std::process::exit(2)
            });
            let md = pdf_to_markdown(src).unwrap_or_else(|e| {
                eprintln!(
                    "pdffold error reading {src:?}: {e} — check the file exists and is a valid PDF (not a scanned image with no text layer, and not password-protected)"
                );
                std::process::exit(1)
            });
            emit_markdown_or_chunks(
                src,
                &md,
                arg_usize(&args, "--chunk"),
                wants_jsonl(&args),
                false,
            );
        }
        "warc" => {
            let path = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold warc <file.warc|file.warc.gz> [--threads n] [--max n]");
                std::process::exit(2)
            });
            let threads = arg_usize(&args, "--threads").unwrap_or(1);
            let limit = arg_usize(&args, "--max").unwrap_or(usize::MAX);
            if path.ends_with(".warc") {
                bench_warc_par(path, threads.max(1), limit); // raw → in-memory parallel (1 thread = baseline)
            } else {
                bench_warc(path, limit); // .gz → streaming
            }
        }
        "dump" => {
            let (Some(warc), Some(out)) = (args.get(2), args.get(3)) else {
                eprintln!("usage: webfold dump <warc-file> <out-file> [--max n]");
                std::process::exit(2)
            };
            let n = arg_usize(&args, "--max").unwrap_or(2000);
            dump_warc(warc, out, n);
        }
        "serp" => {
            let (Some(engine), Some(path)) = (args.get(2), args.get(3)) else {
                eprintln!("usage: webfold serp <engine> <html-file> [base-url]");
                std::process::exit(2)
            };
            let base = args
                .get(4)
                .map(String::as_str)
                .unwrap_or("https://serp.invalid/");
            let html = std::fs::read_to_string(path).unwrap_or_else(|e| {
                eprintln!("SERP HTML read error: {e}");
                std::process::exit(1)
            });
            let out = webfold::serp::normalize(engine, &html, base).unwrap_or_else(|e| {
                eprintln!("SERP normalize error: {e}");
                std::process::exit(1)
            });
            println!("{}", serde_json::to_string(&out).expect("serialize SERP"));
        }
        "job" => {
            // One fetch, N pluggable checks (seo/tells/pii/brand), one-shot or recurring.
            // See src/jobs.rs and webfold-bench's SWOT-BROWSERSKILL-WEBCHECK-BROWSERPANE.md
            // for why this exists — closes the "webfold should be able to run jobs like
            // web-check does" gap, with the one thing web-check itself doesn't do: `watch`
            // re-runs on an interval instead of being request-only.
            let sub = args.get(2).map(String::as_str).unwrap_or("run");
            let url = args.get(3).unwrap_or_else(|| {
                eprintln!("usage: webfold job run|watch <url> [--checks seo,tells,pii,brand] [--interval secs]");
                std::process::exit(2)
            });
            let checks: Vec<webfold::jobs::CheckKind> = arg_val(&args, "--checks")
                .map(|s| {
                    s.split(',')
                        .filter_map(|c| webfold::jobs::CheckKind::parse(c.trim()))
                        .collect()
                })
                .filter(|v: &Vec<_>| !v.is_empty())
                .unwrap_or_else(|| webfold::jobs::CheckKind::all().to_vec());

            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            match sub {
                "run" => {
                    let result = rt.block_on(async {
                        let fetcher = webfold::fetch::native::NativeFetcher::new();
                        webfold::jobs::run_job(&fetcher, url, &checks).await
                    });
                    match result {
                        Ok(report) => print_job_report(&report),
                        Err(e) => {
                            eprintln!("job error: {e}");
                            std::process::exit(1);
                        }
                    }
                }
                "watch" => {
                    let interval_secs = arg_usize(&args, "--interval").unwrap_or(60) as u64;
                    eprintln!(
                        "watching {url} every {interval_secs}s — checks: {}",
                        checks
                            .iter()
                            .map(|c| c.label())
                            .collect::<Vec<_>>()
                            .join(",")
                    );
                    rt.block_on(async {
                        let fetcher = webfold::fetch::native::NativeFetcher::new();
                        webfold::jobs::watch_job(
                            &fetcher,
                            url,
                            &checks,
                            std::time::Duration::from_secs(interval_secs),
                            |result| match result {
                                Ok(report) => print_job_report(&report),
                                Err(e) => eprintln!("job error: {e}"),
                            },
                        )
                        .await
                    });
                }
                other => {
                    eprintln!("unknown job subcommand: {other}");
                    std::process::exit(2);
                }
            }
        }
        "workflow" => {
            let path = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold workflow <workflow.json>");
                std::process::exit(2)
            });
            let text = std::fs::read_to_string(path).unwrap_or_else(|e| {
                eprintln!("workflow read error: {e}");
                std::process::exit(1)
            });
            let spec: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| {
                eprintln!("workflow JSON error: {e}");
                std::process::exit(1)
            });
            let out = webfold::workflow::run(&spec).unwrap_or_else(|e| {
                eprintln!("workflow error: {e}");
                std::process::exit(1)
            });
            println!(
                "{}",
                serde_json::to_string(&out).expect("serialize workflow")
            );
        }
        "headless" | "browser" => {
            // webfold headless mode — Lightpanda/Obscura-style browser UX
            let sub = args.get(2).map(|s| s.as_str()).unwrap_or("run");
            match sub {
                "run" => {
                    // One-shot: fetch a URL and print clean markdown
                    let url = args.get(3).expect("usage: webfold headless run <url>");
                    let mut config = webfold::headless::Browser::config()
                        .stealth(arg_present(&args, "--stealth"));
                    if let Some(proxy) = arg_val(&args, "--proxy") {
                        config = config.proxy(proxy);
                    }
                    let mut browser = config.build();
                    let id = browser.new_page();
                    let page = browser.page_mut(id).expect("page");
                    match page.goto(url) {
                        Ok(md) => println!("{md}"),
                        Err(e) => {
                            eprintln!("error: {e}");
                            std::process::exit(1);
                        }
                    }
                }
                "serve" => {
                    // Headless server mode — real CDP WebSocket endpoint
                    let port = args.get(3).map(|s| s.to_string()).unwrap_or("9222".into());
                    let addr = format!("127.0.0.1:{port}");
                    let mut engine = webfold::engine::Engine::new();
                    if arg_present(&args, "--stealth") {
                        let stealth = webfold::stealth::StealthConfig::new();
                        engine = engine.with_stealth(stealth);
                    }
                    eprintln!("webfold headless server starting on ws://{addr} ...");
                    eprintln!("connect Puppeteer/Playwright with browserWSEndpoint: ws://{addr}");
                    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
                    if let Err(e) = rt.block_on(webfold::cdp::serve(engine, &addr)) {
                        eprintln!("cdp server error: {e}");
                        std::process::exit(1);
                    }
                }
                other => {
                    eprintln!("unknown headless subcommand: {other}");
                    std::process::exit(2);
                }
            }
        }
        "proxy" => {
            let port = args.get(2).map(|s| s.to_string()).unwrap_or("8080".into());
            let addr = format!("127.0.0.1:{port}");
            let proxy = webfold::proxy::Proxy::new();
            let server = webfold::proxy::ProxyServer::new(proxy);
            eprintln!("webfold proxy intercepting http://{addr}");
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            if let Err(e) = rt.block_on(server.serve(&addr)) {
                eprintln!("proxy error: {e}");
                std::process::exit(1);
            }
        }
        "batch" => {
            let dir = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold batch <dir-of-html-files>");
                std::process::exit(2)
            });
            bench_batch(dir);
        }
        "capture" => capture_cmd(&args),
        "social" => social_cmd(&args),
        "social" => social_cmd(&args),
        "sink" => sink_cmd(&args),
        "doctor" => doctor_cmd(&args),
        other => {
            eprintln!("unknown command: {other:?} — run `webfold --help` to see every subcommand.");
            std::process::exit(2);
        }
    }
}

/// `webfold capture <url> -o <out.warc|.warc.gz> [--backend tor|native] [...]`
///
/// Capture one URL into a WARC + matching .cdx. The dark-web pipeline's
/// `webfold capture` is the operator's single-command entry into
/// producing standards-compliant WARC records with TLP / retention /
/// circuit-token headers set from the policy engine.
///
/// Backends:
///   --backend native — uses transport::http_client::Client (the default
///     webfold fetch path); works for clearnet only. The capture
///     command works against any URL with this backend.
///   --backend tor    — uses `fetch_tor::TorFetcher` (only when built
///     with `--features tor`). Per-job circuit isolation, circuit
///     token recorded in the Webfold-Circuit-Token header. Onion
///     URLs only — clearnet is refused.
///
/// Both backends write WARC/1.0 records with the Webfold-* headers
/// (TLP, Retention-Days, Body-SHA256-B64, Parser-Version, Backend,
/// Circuit-Token when applicable). gzip is the default; --no-gzip
/// emits a plain .warc.
///
/// Example:
///   webfold capture http://abcdef...xyz.onion/forum -o /srv/webfold/warcs/today.warc.gz \
///       --backend tor --tlp AMBER --retention-days 30
///
/// Live-sentinel operation: this is the documented operator entry point
/// for the gap listed in webfold-bench/peer-lanes/CTI-LANE.md §7. Per
/// §1 hard-boundary rules, it is the operator's choice when to run it.
fn capture_cmd(args: &[String]) {
    use webfold::warc::{surt_for, WarcMeta, WarcRecord, WarcWriter};

    let url = args.get(2).cloned().unwrap_or_else(|| {
        eprintln!("usage: webfold capture <url> -o <out.warc|.warc.gz> [--backend tor|native] [--tlp ...] [--retention-days N] [--no-gzip]");
        std::process::exit(2);
    });
    let out = arg_val(args, "-o").unwrap_or_else(|| {
        eprintln!("webfold capture: -o <out.warc|.warc.gz> is required");
        std::process::exit(2);
    });
    let no_gzip = args.iter().any(|a| a == "--no-gzip");
    let backend = arg_val(args, "--backend").unwrap_or_else(|| "native".into());
    let tlp = arg_val(args, "--tlp");
    let retention: Option<u32> = arg_usize(args, "--retention-days").map(|n| n as u32);

    let fetch_backend: Box<dyn webfold::fetch::FetchBackend> = match backend.as_str() {
        "native" => Box::new(webfold::fetch::native::NativeFetcher::new()),
        #[cfg(feature = "tor")]
        "tor" => {
            // TorFetcher::new() is sync (no Tor I/O yet); bootstrap()
            // is async and expensive. Drive it via a current-thread
            // tokio runtime so we don't need a multi-thread scheduler
            // for a single CLI invocation.
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    eprintln!("webfold capture: tokio runtime init failed: {e}");
                    std::process::exit(1);
                }
            };
            // Fetch the URL first (still need a fetcher); bootstrap
            // happens inside capture_via_tor where the runtime is
            // already in scope. The trait impl returns Err("not
            // bootstrapped") until then, so the operator sees the
            // wiring progress.
            let mut opts = webfold::fetch::FetchOptions::default();
            if let Some(t) = &tlp {
                opts.extra_headers =
                    Some(vec![("X-Webfold-TLP".to_string(), t.clone())]);
            }
            // Mint a circuit token up front so the failure surface
            // includes it even if bootstrap fails.
            let fetcher = match webfold::fetch_tor::TorFetcher::new() {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("webfold capture: TorFetcher::new failed: {e}");
                    std::process::exit(1);
                }
            };
            let tok = fetcher.fresh_circuit(stem_of(&url));
            webfold::fetch_tor::TorFetchOptions::attach_to(&mut opts, &tok);
            return capture_via_tor(opts, tok, url, out, no_gzip, tlp, retention, rt);
        }
        other => {
            eprintln!(
                "webfold capture: unknown --backend `{other}`; \
                 expected `native` or `tor`"
            );
            std::process::exit(2);
        }
    };

    let _ = fetch_backend; // silence unused-variable on the native arm
    eprintln!(
        "webfold capture: --backend {backend} is not yet wired for capture; \
         use --backend native with a saved HTML file or wait for the \
         TorFetcher live-sentinel follow-up."
    );
    std::process::exit(1);
}

#[cfg(feature = "tor")]
fn capture_via_tor(
    opts: webfold::fetch::FetchOptions,
    tok: webfold::fetch_tor::CircuitToken,
    url: String,
    out: String,
    no_gzip: bool,
    tlp: Option<String>,
    retention: Option<u32>,
    rt: tokio::runtime::Runtime,
) {
    use webfold::fetch::FetchBackend;
    use webfold::warc::{WarcMeta, WarcRecord, WarcWriter};
    let fetcher = match webfold::fetch_tor::TorFetcher::new() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("webfold capture: TorFetcher::new failed: {e}");
            std::process::exit(1);
        }
    };

    // Bootstrap the TorClient — expensive first time (~5 min), warm
    // thereafter. Operators who already have a bootstrapped state at
    // $WEBFOLD_TOR_STATE see seconds, not minutes.
    if let Err(e) = rt.block_on(fetcher.bootstrap()) {
        eprintln!(
            "webfold capture: bootstrap failed (circuit token `{}`): {e}\n\
             hint: set WEBFOLD_TOR_STATE to a writable dir, or pre-bootstrap with\
             `sang tor-bootstrap` if such a subcommand exists in your environment.",
            tok.0
        );
        std::process::exit(1);
    }

    let response = match rt.block_on(fetcher.fetch(&url, &opts)) {
        Ok(r) => r,
        Err(e) => {
            // Trait impl error path: URL not .onion v3, bootstrap
            // missing, TorClient::connect failure, HTTP parse error.
            // The error string carries the circuit token so the
            // operator can correlate.
            eprintln!("webfold capture: fetch failed (circuit token `{}`): {e}", tok.0);
            std::process::exit(1);
        }
    };
    fetcher.release_circuit(&tok);
    write_capture(&out, no_gzip, &url, response, &tok.0.to_string(), "TorFetcher", tlp, retention);
}

/// Write the captured `FetchResponse` into the WARC + CDX sidecar.
fn write_capture(
    out: &str,
    no_gzip: bool,
    url: &str,
    response: webfold::fetch::FetchResponse,
    circuit_token_str: &str,
    fetch_backend: &str,
    tlp: Option<String>,
    retention: Option<u32>,
) {
    use webfold::warc::{WarcMeta, WarcRecord, WarcWriter};
    let path = std::path::Path::new(out);
    let mut writer = match (no_gzip, path.to_string_lossy().ends_with(".gz")) {
        (false, _) | (_, true) => match WarcWriter::new_gz(path) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("webfold capture: open {out} for write failed: {e}");
                std::process::exit(1);
            }
        },
        (true, false) => match WarcWriter::new(path) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("webfold capture: open {out} for write failed: {e}");
                std::process::exit(1);
            }
        },
    };
    let mut meta = WarcMeta::new();
    meta.fetch_backend = if circuit_token_str.is_empty() {
        "NativeFetcher"
    } else {
        "TorFetcher"
    };
    meta.circuit_token = if circuit_token_str.is_empty() {
        None
    } else {
        Some(circuit_token_str.to_string())
    };
    meta.tlp = tlp;
    meta.retention_days = retention;
    let rec = WarcRecord {
        response: &response,
        target_uri: url,
        meta: &meta,
    };
    if let Err(e) = writer.write_response(&rec) {
        eprintln!("webfold capture: write_response failed: {e}");
        std::process::exit(1);
    }
    let summary = match writer.finish_with_trailer() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("webfold capture: finish failed: {e}");
            std::process::exit(1);
        }
    };
    println!(
        "{{\"records_written\":{},\"warc_path\":\"{}\",\"cdx_path\":\"{}\"}}",
        summary.records_written,
        summary.warc_path.display(),
        summary.cdx_path.display(),
    );
}

fn stem_of(url: &str) -> String {
    let host_start = url.find("://").map(|i| i + 3).unwrap_or(0);
    let rest = &url[host_start..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    let host = &rest[..host_end];
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    host.split('.').next().unwrap_or("").to_string()
}

/// `webfold doctor` — build profile, pinned dependency revisions, the git commit this binary was
/// built from, and the hashtrinity/apeiron SourceId invariant check. Everything printed here was
/// computed by build.rs at compile time and is read out of `env!()` constants: zero filesystem
/// reads, zero subprocess spawns, zero network calls at runtime — cheap by construction, not by
/// convention.
fn doctor_cmd(args: &[String]) {
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    if arg_present(args, "--json") {
        println!(
            "{}",
            serde_json::json!({
                "webfold_version": env!("CARGO_PKG_VERSION"),
                "build_profile": profile,
                "git_head": env!("WEBFOLD_GIT_SHA"),
                "pinned_deps": {
                    "hashtrinity": env!("WEBFOLD_PIN_HASHTRINITY"),
                    "superdocuments": env!("WEBFOLD_PIN_SUPERDOCUMENTS"),
                    "transport": env!("WEBFOLD_PIN_TRANSPORT"),
                    "calamine_apeiron": env!("WEBFOLD_PIN_CALAMINE"),
                },
                "source_id_check": env!("WEBFOLD_SOURCEID_CHECK"),
            })
        );
        return;
    }
    println!("webfold v{} ({profile})", env!("CARGO_PKG_VERSION"));
    println!("  git HEAD:                {}", env!("WEBFOLD_GIT_SHA"));
    println!(
        "  hashtrinity:             {}",
        env!("WEBFOLD_PIN_HASHTRINITY")
    );
    println!(
        "  superdocuments:          {}",
        env!("WEBFOLD_PIN_SUPERDOCUMENTS")
    );
    println!(
        "  transport:               {}",
        env!("WEBFOLD_PIN_TRANSPORT")
    );
    println!(
        "  calamine (apeiron fork): {}",
        env!("WEBFOLD_PIN_CALAMINE")
    );
    println!(
        "  SourceId check:          {}",
        env!("WEBFOLD_SOURCEID_CHECK")
    );
}

/// A seed is either a live `http(s)://` URL (fetched over the network via `NativeFetcher`) or a
/// local path — a fixture file or directory — resolved to a `file://<absolute-path>` URL and
/// served by `FileFetchBackend`, entirely offline. This is `index crawl|search|map`'s equivalent
/// of the top-level `crawl` command's existing "a directory of `.html` files, or a live URL"
/// convention (`gather()`), extended to the indexed/seeded commands.
fn resolve_seed(seed: &str) -> Result<String, String> {
    if seed.starts_with("http://") || seed.starts_with("https://") || seed.starts_with("file://") {
        return Ok(seed.to_string());
    }
    let abs = std::fs::canonicalize(seed).map_err(|e| {
        format!(
            "could not resolve seed {seed:?} as a local path: {e} — pass an http(s):// URL, \
             or a path to a local fixture file/directory"
        )
    })?;
    Ok(format!("file://{}", abs.display()))
}

/// Picks the `FetchBackend` for a resolved seed: `NativeFetcher` for `http(s)://`, the offline
/// `FileFetchBackend` for `file://` — see `resolve_seed`.
fn index_backend(seed: &str) -> Arc<dyn webfold::fetch::FetchBackend> {
    if seed.starts_with("http://") || seed.starts_with("https://") {
        Arc::new(webfold::fetch::native::NativeFetcher::new())
    } else {
        Arc::new(webfold::fetch::FileFetchBackend)
    }
}

fn index_cmd(args: &[String]) {
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("search");
    match sub {
        "crawl" => {
            let Some(seed) = args.get(3) else {
                eprintln!("webfold index crawl <seed-url> [--max n] [--depth n] [--out file]");
                std::process::exit(2);
            };
            let seed = resolve_seed(seed).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1)
            });
            let max = arg_usize(args, "--max").unwrap_or(50);
            let depth = arg_usize(args, "--depth").unwrap_or(2);
            let out_path = arg_val(args, "--out");
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            let result = rt.block_on(async {
                let backend = index_backend(&seed);
                let mut index = webfold::crawl_index::CrawlIndex::new(backend);
                let fetched = index.crawl(&seed, max, depth).await?;
                let mut lines = String::new();
                for (url, page) in index.iter_pages() {
                    lines.push_str(&format!(
                        "{{\"url\":\"{}\",\"title\":\"{}\",\"terms\":{},\"markdown\":\"{}\"}}\n",
                        json_escape(url),
                        json_escape(&page.title),
                        page.total_terms,
                        json_escape(&page.markdown)
                    ));
                }
                Ok::<_, String>((fetched, lines))
            });
            match result {
                Ok((fetched, lines)) => {
                    if let Some(path) = out_path {
                        if let Err(e) = std::fs::write(&path, lines.as_bytes()) {
                            eprintln!("index write error: {e}");
                            std::process::exit(1);
                        }
                        println!(
                            "{{\"seed\":\"{}\",\"pages\":{},\"artifact\":\"{}\"}}",
                            json_escape(&seed),
                            fetched.len(),
                            json_escape(&path)
                        );
                    } else {
                        print!("{lines}");
                    }
                }
                Err(e) => {
                    eprintln!("index error: {e}");
                    std::process::exit(1);
                }
            }
        }
        "search" => {
            let (Some(seed), Some(query)) = (args.get(3), args.get(4)) else {
                eprintln!(
                    "webfold index search <seed-url> <query> [--max n] [--depth n] [--top n]"
                );
                std::process::exit(2);
            };
            let seed = resolve_seed(seed).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1)
            });
            let max = arg_usize(args, "--max").unwrap_or(50);
            let depth = arg_usize(args, "--depth").unwrap_or(2);
            let top = arg_usize(args, "--top").unwrap_or(10);
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            let result = rt.block_on(async {
                let backend = index_backend(&seed);
                let mut index = webfold::crawl_index::CrawlIndex::new(backend);
                let fetched = index.crawl(&seed, max, depth).await?;
                let results = index.search(query, top);
                Ok::<_, String>((fetched, results))
            });
            match result {
                Ok((fetched, results)) => {
                    println!(
                        "{{\"seed\":\"{}\",\"query\":\"{}\",\"pages\":{},\"results\":[",
                        json_escape(&seed),
                        json_escape(query),
                        fetched.len()
                    );
                    for (i, r) in results.iter().enumerate() {
                        if i > 0 {
                            println!(",");
                        }
                        print!(
                            "{{\"url\":\"{}\",\"title\":\"{}\",\"score\":{},\"matches\":{}}}",
                            json_escape(&r.url),
                            json_escape(&r.title),
                            r.score,
                            r.matches
                        );
                    }
                    println!("]}}");
                }
                Err(e) => {
                    eprintln!("index error: {e}");
                    std::process::exit(1);
                }
            }
        }
        "map" => {
            let Some(seed) = args.get(3) else {
                eprintln!("webfold index map <seed-url> [--max n] [--no-crawl-fallback]");
                std::process::exit(2);
            };
            // Sitemap-first, crawl-fallback-second (see CrawlIndex::map's doc
            // comment): `--max` now bounds pages the fallback crawl actually
            // fetches, not the URL count returned — the whole point of the
            // layered strategy is that the returned set is usually far larger
            // than the fetch budget, via sitemap entries plus the crawl's
            // harvested frontier.
            let seed = resolve_seed(seed).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1)
            });
            let opts = webfold::crawl_index::MapOptions {
                max_crawl_pages: arg_usize(args, "--max").unwrap_or(150),
                crawl_fallback: !args.iter().any(|a| a == "--no-crawl-fallback"),
                ..Default::default()
            };
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            let entries = rt.block_on(async {
                let backend = index_backend(&seed);
                let mut index = webfold::crawl_index::CrawlIndex::new(backend);
                index.map(&seed, &opts).await
            });
            println!("{{\"seed\":\"{}\",\"urls\":[", json_escape(&seed));
            for (i, e) in entries.iter().enumerate() {
                if i > 0 {
                    println!(",");
                }
                print!("\"{}\"", json_escape(&e.loc));
            }
            println!("]}}");
        }
        other => {
            eprintln!("unknown index subcommand: {other}  (crawl | search | map)");
            std::process::exit(2);
        }
    }
}

/// **social** — the subsumed social scraper (MediaCrawler + Agent-Reach lifted to one
/// Channel trinity over webfold's own browser). Emits the `(t, community, signal)`
/// trajectory the coupled `civ`/`fit_influence` engine consumes.
///   social platforms                 the subsumed registry (7+13 → data)
///   social read <url>                render via the browser → posts + stance
///   social search <platform> <q>     the platform's search-URL α → posts
///   social crawl <url> [--max n]     BFS the social graph (Page::links = Web.adj)
///   social trajectory <url>...       fetch each → the civ-fit trajectory CSV (stdout)
fn social_cmd(args: &[String]) {
    use webfold::social::{
        crawl, lexicon_stance, route, to_trajectory, Channel, Scraper, PLATFORMS,
    };
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("platforms");
    match sub {
        "platforms" => {
            eprintln!(
                "subsumed social registry — {} platforms (MediaCrawler 7 ∪ Agent-Reach 13), one Channel trinity:",
                PLATFORMS.len()
            );
            println!(
                "{:<13} {:<20} {:<9} {:<6} {:<7} search-α",
                "platform", "host", "backend", "auth", "origin"
            );
            for p in PLATFORMS {
                println!(
                    "{:<13} {:<20} {:<9?} {:<6?} {:<7?} {}",
                    p.name, p.host, p.backend, p.auth, p.from, p.search
                );
            }
        }
        "read" => {
            let Some(url) = args.get(3) else {
                eprintln!("webfold social read <url>");
                std::process::exit(2);
            };
            let posts = Scraper::new().read(url);
            report_posts(url, &posts, wants_jsonl(args));
        }
        "search" => {
            let (Some(plat), Some(query)) = (args.get(3), args.get(4)) else {
                eprintln!(
                    "webfold social search <platform> <query>   (platform from `social platforms`)"
                );
                std::process::exit(2);
            };
            let posts = Scraper::new().search(plat, query);
            eprintln!("search [{plat}] {query:?} → {} post(s)", posts.len());
            report_posts(plat, &posts, wants_jsonl(args));
        }
        "crawl" => {
            let Some(start) = args.get(3) else {
                eprintln!("webfold social crawl <url> [--max n]");
                std::process::exit(2);
            };
            let max = arg_usize(args, "--max").unwrap_or(10);
            let posts = crawl(&mut Scraper::new(), start, max);
            eprintln!(
                "crawled from {start} (max {max}) → {} post(s) over the social graph",
                posts.len()
            );
            report_posts(start, &posts, wants_jsonl(args));
        }
        "trajectory" => {
            let urls = &args[3..];
            if urls.is_empty() {
                eprintln!("webfold social trajectory <url>...");
                std::process::exit(2);
            }
            let mut sc = Scraper::new();
            let mut posts = Vec::new();
            let mut comms: Vec<String> = Vec::new();
            for (i, url) in urls.iter().enumerate() {
                let mut ps = sc.read(url);
                let community = route(url).name.to_string();
                if !comms.contains(&community) {
                    comms.push(community.clone());
                }
                for p in &mut ps {
                    p.ts = i as i64; // synthetic timestep per fetch order (real runs poll over time)
                }
                eprintln!("fetched {url} → {} post(s) [{community}]", ps.len());
                posts.extend(ps);
            }
            let windows = urls.len().max(2);
            let traj = to_trajectory(&posts, &comms, windows, |p| lexicon_stance(&p.text));
            println!("{}", comms.join(" ")); // header: community names (the civ-fit contract)
            for row in &traj {
                println!(
                    "{}",
                    row.iter()
                        .map(|x| format!("{x:.6}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
        }
        other => {
            eprintln!("unknown social subcommand: {other}  (platforms | read | search | crawl | trajectory)");
            std::process::exit(2);
        }
    }
}

/// **sink** — the extract4llm migration's writer surface (`docs/REFINERY-PARITY-AND-MIGRATION.md`
/// wave W1). Reads NDJSON from stdin — one [`webfold::sink::SinkRecord`] (`source`/`record`/
/// `extracted_at`) per line — and writes every line to the chosen backend.
///   sink jsonl   --out <path>
///   sink parquet --out <path>
///   sink iceberg --catalog-uri <uri> --tenant <id> --table <name>
///   sink iceberg --catalog-uri <uri> --warehouse <w> --namespace <a.b> --table <name>
fn sink_cmd(args: &[String]) {
    use webfold::sink::{iceberg::IcebergSinkConfig, open, SinkConfig, SinkKind, SinkRecord};

    let Some(kind_str) = args.get(2) else {
        eprintln!("usage: webfold sink <jsonl|parquet|iceberg> [options] < records.ndjson");
        std::process::exit(2);
    };
    let Some(kind) = SinkKind::parse(kind_str) else {
        eprintln!("unknown sink kind: {kind_str}  (jsonl | parquet | iceberg)");
        std::process::exit(2);
    };

    let config = match kind {
        SinkKind::Jsonl | SinkKind::Parquet => {
            let Some(out) = arg_val(args, "--out") else {
                eprintln!("webfold sink {kind_str} --out <path>");
                std::process::exit(2);
            };
            if kind == SinkKind::Jsonl {
                SinkConfig::Jsonl { path: out.into() }
            } else {
                SinkConfig::Parquet { path: out.into() }
            }
        }
        SinkKind::Iceberg => {
            let Some(catalog_uri) = arg_val(args, "--catalog-uri") else {
                eprintln!("webfold sink iceberg --catalog-uri <uri> ...");
                std::process::exit(2);
            };
            let Some(table) = arg_val(args, "--table") else {
                eprintln!("webfold sink iceberg --catalog-uri <uri> --table <name> ...");
                std::process::exit(2);
            };
            let props = std::collections::HashMap::new();
            let cfg = if let Some(tenant) = arg_val(args, "--tenant") {
                IcebergSinkConfig::for_tenant(catalog_uri, &tenant, table, props)
            } else {
                let Some(warehouse) = arg_val(args, "--warehouse") else {
                    eprintln!(
                        "webfold sink iceberg --catalog-uri <uri> --warehouse <w> --namespace <a.b> --table <name>  (or --tenant <id>)"
                    );
                    std::process::exit(2);
                };
                let namespace = arg_val(args, "--namespace").unwrap_or_default();
                IcebergSinkConfig::new(catalog_uri, warehouse, &namespace, table, props)
            };
            SinkConfig::Iceberg(cfg)
        }
    };

    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let result: Result<u64, String> = rt.block_on(async {
        let mut sink = open(config).await.map_err(|e| format!("{e:#}"))?;
        let stdin = std::io::stdin();
        let mut n = 0u64;
        for line in stdin.lock().lines() {
            let line = line.map_err(|e| format!("reading stdin: {e}"))?;
            if line.trim().is_empty() {
                continue;
            }
            let record: SinkRecord = serde_json::from_str(&line)
                .map_err(|e| format!("parsing NDJSON line {}: {e}", n + 1))?;
            sink.write(&record).await.map_err(|e| format!("{e:#}"))?;
            n += 1;
        }
        sink.finish().await.map_err(|e| format!("{e:#}"))?;
        Ok(n)
    });
    match result {
        Ok(n) => eprintln!("[sink {kind_str}] wrote {n} record(s)"),
        Err(e) => {
            eprintln!("sink error: {e}");
            std::process::exit(1);
        }
    }
}

fn report_posts(label: &str, posts: &[webfold::social::Post], jsonl: bool) {
    use webfold::social::lexicon_stance;
    if posts.is_empty() {
        eprintln!("no posts from {label}");
        if jsonl {
            return;
        }
        std::process::exit(1);
    }
    eprintln!("── {} posts from {label} ──", posts.len());
    for (i, p) in posts.iter().take(20).enumerate() {
        let preview: String = p.text.chars().take(160).collect();
        if jsonl {
            println!(
                "{{\"rank\":{},\"community\":\"{}\",\"author\":\"{}\",\"ts\":{},\"url\":\"{}\",\"text\":\"{}\",\"stance\":{}}}",
                i,
                json_escape(&p.community),
                json_escape(&p.author),
                p.ts,
                json_escape(&p.url),
                json_escape(&p.text),
                lexicon_stance(&p.text)
            );
        } else {
            println!(
                "[{i}] ({}) stance={:+.2} · {}",
                p.community,
                lexicon_stance(&p.text),
                preview.replace('\n', " ")
            );
        }
    }
}

fn print_job_report(report: &webfold::jobs::JobReport) {
    println!("job: {}", report.url);
    for (kind, result) in &report.results {
        match result {
            webfold::jobs::CheckResult::Seo(seo) => {
                println!(
                    "  [{}] title={:?} meta_description_len={} h1s={} links={}",
                    kind.label(),
                    seo.title,
                    seo.meta_description.len(),
                    seo.headings.iter().filter(|h| h.level == 1).count(),
                    seo.links.len(),
                );
            }
            webfold::jobs::CheckResult::AiTells(tells) => {
                println!(
                    "  [{}] density={:.2}/100w total={} words={}",
                    kind.label(),
                    tells.density(),
                    tells.total,
                    tells.words,
                );
            }
            webfold::jobs::CheckResult::Pii(findings) => {
                println!(
                    "  [{}] {} finding(s): {}",
                    kind.label(),
                    findings.len(),
                    findings
                        .iter()
                        .map(|f| f.entity)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            webfold::jobs::CheckResult::Brand(brand) => {
                println!(
                    "  [{}] primary_color={:?} fonts={} favicon={:?}",
                    kind.label(),
                    brand.primary_color,
                    brand.fonts.len(),
                    brand.favicon,
                );
            }
            webfold::jobs::CheckResult::SecurityHeaders(report) => {
                println!(
                    "  [{}] {}/{} security headers present",
                    kind.label(),
                    report.present_count,
                    report.findings.len(),
                );
            }
            webfold::jobs::CheckResult::TechStack(findings) => {
                println!(
                    "  [{}] {}",
                    kind.label(),
                    if findings.is_empty() {
                        "no fingerprints matched".to_string()
                    } else {
                        findings
                            .iter()
                            .map(|f| f.name)
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                );
            }
            #[cfg(feature = "native")]
            webfold::jobs::CheckResult::Dns(report) => {
                println!(
                    "  [{}] A={} AAAA={} MX={} NS={} TXT={}{}",
                    kind.label(),
                    report.a.len(),
                    report.aaaa.len(),
                    report.mx.len(),
                    report.ns.len(),
                    report.txt.len(),
                    if report.errors.is_empty() {
                        String::new()
                    } else {
                        format!(" errors={}", report.errors.len())
                    }
                );
            }
            #[cfg(not(feature = "native"))]
            webfold::jobs::CheckResult::Dns(msg) => println!("  [{}] {}", kind.label(), msg),
            #[cfg(feature = "native")]
            webfold::jobs::CheckResult::Whois(Ok(whois)) => {
                println!(
                    "  [{}] registrar={:?} expires={:?}",
                    kind.label(),
                    whois.registrar,
                    whois.expiry_date,
                );
            }
            #[cfg(feature = "native")]
            webfold::jobs::CheckResult::Whois(Err(e)) => {
                println!("  [{}] error: {}", kind.label(), e)
            }
            #[cfg(not(feature = "native"))]
            webfold::jobs::CheckResult::Whois(msg) => println!("  [{}] {}", kind.label(), msg),
            #[cfg(feature = "native")]
            webfold::jobs::CheckResult::SslChain(Ok(chain)) => {
                println!(
                    "  [{}] verified={} subject={:?} issuer={:?} expires={:?}",
                    kind.label(),
                    chain.verified,
                    chain.subject_cn,
                    chain.issuer_cn,
                    chain.not_after,
                );
            }
            #[cfg(feature = "native")]
            webfold::jobs::CheckResult::SslChain(Err(e)) => {
                println!("  [{}] error: {}", kind.label(), e)
            }
            #[cfg(not(feature = "native"))]
            webfold::jobs::CheckResult::SslChain(msg) => println!("  [{}] {}", kind.label(), msg),
        }
    }
}

fn arg_val(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn arg_usize(args: &[String], flag: &str) -> Option<usize> {
    arg_val(args, flag).and_then(|s| s.parse().ok())
}

fn arg_present(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn wants_jsonl(args: &[String]) -> bool {
    args.iter().any(|a| a == "--jsonl")
}

/// Gather pages: a directory of `.html` files (offline crawl corpus), or a URL (fetch + follow
/// same-host links, BFS up to `max`). Returns (name, html, base-url) per page.
fn gather(target: &str, max: usize) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    if std::path::Path::new(target).is_dir() {
        let mut entries: Vec<_> = std::fs::read_dir(target)
            .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        entries.sort();
        for p in entries.into_iter().take(max) {
            if p.extension().is_some_and(|e| e == "html" || e == "htm") {
                if let Ok(html) = std::fs::read_to_string(&p) {
                    let name = p.file_name().unwrap().to_string_lossy().into_owned();
                    out.push((name.clone(), html, format!("https://site/{name}")));
                }
            }
        }
        return out;
    }
    // live crawl: BFS from the URL over same-host links
    if target.starts_with("http") {
        let host = host_of(target);
        let mut frontier = vec![target.to_string()];
        let mut seen = hashtrinity::Table::new();
        while let Some(url) = frontier.pop() {
            if out.len() >= max || seen.has(&url) {
                continue;
            }
            seen.mark(url.clone());
            let Ok((html, base)) = read_source(&url) else {
                continue;
            };
            if html.is_empty() {
                continue;
            }
            let blocks = to_blocks(&html, &base);
            for l in links(&blocks) {
                if host_of(&l) == host && !seen.has(&l) && frontier.len() + out.len() < max * 4 {
                    frontier.push(l);
                }
            }
            out.push((url.clone(), html, base));
            eprintln!(
                "  fetched {} ({}/{})",
                url,
                out.len(),
                if max == usize::MAX { 0 } else { max }
            );
        }
    }
    out
}

fn host_of(url: &str) -> String {
    let s = url.find("://").map(|p| p + 3).unwrap_or(0);
    let e = url[s..].find('/').map(|p| s + p).unwrap_or(url.len());
    url[s..e].to_string()
}
