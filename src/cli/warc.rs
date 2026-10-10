use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use webfold::{render, to_blocks};

/// Buffer one WARC record at a time; record size is not capped. Report throughput
/// and current RSS. The decompressor is excluded from this process RSS reading.
pub(super) fn bench_warc(path: &str, limit: usize) {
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
        let mut content_type: Option<String> = None;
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
            } else if let Some(v) = lt.strip_prefix("Content-Type:") {
                content_type = Some(v.trim().to_string());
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
            // an `application/http` block (Common Crawl, webfold's default): skip the head up
            // to the blank line, the rest is HTML. A legacy body-only record is all payload.
            if let Some(p) = webfold::warc::payload_offset(content_type.as_deref(), &rec) {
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
        "  current process RSS: {} MB (record-buffered; decompressor excluded)",
        rss_mb()
    );
}

/// Dump the first `n` HTML response bodies from a WARC to `outdir` as `.html` files — so the field's
/// tools (trafilatura/html2text) run on the IDENTICAL pages webfold does (a fair head-to-head).
pub(super) fn dump_warc(path: &str, outdir: &str, n: usize) {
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
        let mut content_type: Option<String> = None;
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
            } else if let Some(v) = lt.strip_prefix("Content-Type:") {
                content_type = Some(v.trim().to_string());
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
            if let Some(p) = webfold::warc::payload_offset(content_type.as_deref(), &rec) {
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
pub(super) fn bench_batch(dir: &str) {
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

/// Read the complete WARC into memory and partition response records by byte range.
/// The extraction timer excludes the initial file read; RSS is sampled at completion.
pub(super) fn bench_warc_par(path: &str, threads: usize, limit: usize) {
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
        "  md out {:.0} MB · current RSS {} MB (corpus in memory: {:.1} GB)",
        md as f64 / 1e6,
        rss_mb(),
        data.len() as f64 / 1e9
    );
    eprintln!(
        "  per-thread completed records: {:?}",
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
        let mut content_type: Option<String> = None;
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
            } else if let Some(v) = strip_pfx(line, b"Content-Type:") {
                content_type = Some(String::from_utf8_lossy(trim_ascii(v)).into_owned());
            }
            j = le + 1;
        }
        let body_end = (j + clen).min(n);
        if is_resp && clen > 0 {
            if let Some(p) =
                webfold::warc::payload_offset(content_type.as_deref(), &data[j..body_end])
            {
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
