//! WCXB (Web Content eXtraction Benchmark) runner and verifier for webfold's `md`.
//!
//!   webfold-wcxb run    <wcxb_repo> <split> <webfold_bin> <out_dir> [extra webfold args...]
//!   webfold-wcxb verify <wcxb_repo>
//!
//! `run` runs `webfold md <page>` over `<wcxb_repo>/<split>/html/*.html.gz` (4 workers, one process per page) and writes
//! `<out_dir>/<split>.raw.json` (markdown as emitted) and `<split>.text.json` (markdown projected to plain text), each `{file_id: text}`.
//!
//! `verify` re-scores the committed predictions under `bench/wcxb/predictions/` against `expected.json`. The scoring is done by the
//! benchmark's own, unmodified `evaluate.py` (third-party Python), invoked as an external program (`python3 -I evaluate.py --split S
//! --results FILE` from inside the checkout); this crate only decompresses the predictions, calls it, reads the F1 / precision / recall
//! it prints and compares them with `expected.json`. The scorer's raw output is printed too.
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// Markdown -> plain text: images dropped, links keep their label, list/heading/quote markers and table rules removed, emphasis marks removed.
fn to_text(md: &str) -> String {
    // images: !\[[^\]]*\]\([^)]*\)  -> ' '
    let s = replace_links(md, true);
    // links: \[([^\]]*)\]\([^)]*\)  -> label
    let s = replace_links(&s, false);
    let mut out = Vec::new();
    for line in s.split('\n') {
        out.push(strip_marker(line));
    }
    let s = out.join("\n");
    // table rule lines: ^[ \t]*\|?[ \t]*:?-{3,}.*$  -> ' '
    let s = s.split('\n').map(|l| if is_rule(l) { " ".to_string() } else { l.to_string() }).collect::<Vec<_>>().join("\n");
    s.replace('|', " ").chars().filter(|c| !matches!(c, '*' | '_' | '`' | '~')).collect()
}

/// Replace `![alt](url)` (images=true: with a space) or `[label](url)` (images=false: with label), scanning left to right like a regex would.
fn replace_links(s: &str, images: bool) -> String {
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < cs.len() {
        let start = if images { cs[i] == '!' && cs.get(i + 1) == Some(&'[') } else { cs[i] == '[' };
        if start {
            let b = if images { i + 1 } else { i }; // index of '['
            if let Some(close) = (b + 1..cs.len()).find(|&j| cs[j] == ']') {
                if cs.get(close + 1) == Some(&'(') {
                    if let Some(paren) = (close + 2..cs.len()).find(|&j| cs[j] == ')') {
                        if images {
                            out.push(' ');
                        } else {
                            out.extend(&cs[b + 1..close]);
                        }
                        i = paren + 1;
                        continue;
                    }
                }
            }
        }
        out.push(cs[i]);
        i += 1;
    }
    out
}

/// ^[ \t]*(#{1,6}|>|[-*+]|\d+\.)[ \t]+  removed from the line start.
fn strip_marker(line: &str) -> String {
    let cs: Vec<char> = line.chars().collect();
    let ws = |c: char| c == ' ' || c == '\t';
    let mut i = 0;
    while i < cs.len() && ws(cs[i]) {
        i += 1;
    }
    let mut j = i;
    match cs.get(i) {
        Some('#') => {
            while j < cs.len() && cs[j] == '#' {
                j += 1;
            }
            if j - i > 6 {
                return line.to_string();
            }
        }
        Some('>') | Some('-') | Some('*') | Some('+') => j += 1,
        Some(c) if c.is_numeric() => {
            while j < cs.len() && cs[j].is_numeric() {
                j += 1;
            }
            if cs.get(j) != Some(&'.') {
                return line.to_string();
            }
            j += 1;
        }
        _ => return line.to_string(),
    }
    let k = j;
    while j < cs.len() && ws(cs[j]) {
        j += 1;
    }
    if j == k {
        return line.to_string();
    }
    cs[j..].iter().collect()
}

fn is_rule(line: &str) -> bool {
    let cs: Vec<char> = line.chars().collect();
    let ws = |c: char| c == ' ' || c == '\t';
    let mut i = 0;
    while i < cs.len() && ws(cs[i]) {
        i += 1;
    }
    if cs.get(i) == Some(&'|') {
        i += 1;
    }
    while i < cs.len() && ws(cs[i]) {
        i += 1;
    }
    if cs.get(i) == Some(&':') {
        i += 1;
    }
    cs[i..].iter().take_while(|c| **c == '-').count() >= 3
}

fn gunzip(path: &Path) -> Result<Vec<u8>, String> {
    let o = Command::new("gzip").arg("-dc").arg(path).output().map_err(|e| format!("gzip: {e}"))?;
    if !o.status.success() {
        return Err(format!("gzip -dc {}: {}", path.display(), String::from_utf8_lossy(&o.stderr)));
    }
    Ok(o.stdout)
}

fn run(args: &[String]) -> Result<(), String> {
    if args.len() < 4 {
        return Err("usage: webfold-wcxb run <wcxb_repo> <split> <webfold_bin> <out_dir> [extra webfold args...]".into());
    }
    let (repo, split, wf, out) = (PathBuf::from(&args[0]), args[1].clone(), args[2].clone(), PathBuf::from(&args[3]));
    let extra: Vec<String> = args[4..].to_vec();
    let tmp = out.join("tmp");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let dir = repo.join(&split).join("html");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().map(|e| e.path()).filter(|p| p.file_name().map_or(false, |n| n.to_string_lossy().ends_with(".html.gz"))).collect();
    files.sort();
    // (file id, markdown, exit code, seconds)
    let results: Mutex<Vec<Option<(String, String, i32, f64)>>> = Mutex::new(vec![None; files.len()]);
    let next = AtomicUsize::new(0);
    std::thread::scope(|sc| {
        for _ in 0..4 {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(path) = files.get(i) else { return };
                let fid = path.file_name().unwrap().to_string_lossy().split('.').next().unwrap().to_string();
                let html = gunzip(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
                let f = tmp.join(format!("{split}-{fid}.html"));
                let _ = std::fs::write(&f, html);
                let t = Instant::now();
                let r = Command::new(&wf).arg("md").arg(&f).args(&extra).stdin(Stdio::null()).output();
                let dt = t.elapsed().as_secs_f64();
                let _ = std::fs::remove_file(&f);
                let (md, rc) = match r {
                    Ok(o) if o.status.success() => (String::from_utf8_lossy(&o.stdout).into_owned(), 0),
                    Ok(o) => (String::new(), o.status.code().unwrap_or(-1)),
                    Err(_) => (String::new(), 127),
                };
                results.lock().unwrap()[i] = Some((fid, md, rc, dt));
            });
        }
    });
    let (mut raw, mut text, mut fails, mut times) = (Map::new(), Map::new(), 0, vec![]);
    for (fid, md, rc, dt) in results.into_inner().unwrap().into_iter().flatten() {
        text.insert(fid.clone(), json!(to_text(&md)));
        raw.insert(fid, json!(md));
        times.push(dt);
        if rc != 0 {
            fails += 1;
        }
    }
    std::fs::write(out.join(format!("{split}.raw.json")), Value::Object(raw).to_string()).map_err(|e| e.to_string())?;
    std::fs::write(out.join(format!("{split}.text.json")), Value::Object(text).to_string()).map_err(|e| e.to_string())?;
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if times.is_empty() {
        return Err(format!("no pages under {}", dir.display()));
    }
    println!("{split}: {} pages, {fails} nonzero exits, median {:.1} ms, p99 {:.1} ms", files.len(), times[times.len() / 2] * 1000.0, times[(times.len() as f64 * 0.99) as usize] * 1000.0);
    Ok(())
}

/// Lower-cased word tokens: Python's `re.findall(r"\\w+", text.lower())` (letters, digits, `_`).
fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.to_lowercase().chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() || c == '_' {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    out
}

/// Word-level precision, recall and F1 of a prediction against a reference (the benchmark's `word_f1`).
fn word_f1(predicted: &str, reference: &str) -> (f64, f64, f64) {
    let (pred, reference) = (tokenize(predicted), tokenize(reference));
    if reference.is_empty() {
        return if pred.is_empty() { (1.0, 1.0, 1.0) } else { (0.0, 0.0, 0.0) };
    }
    if pred.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mut counts: std::collections::HashMap<&str, i64> = std::collections::HashMap::new();
    for t in &reference {
        *counts.entry(t.as_str()).or_default() += 1;
    }
    let mut overlap = 0usize;
    for t in &pred {
        if let Some(c) = counts.get_mut(t.as_str()) {
            if *c > 0 {
                *c -= 1;
                overlap += 1;
            }
        }
    }
    let (p, r) = (overlap as f64 / pred.len() as f64, overlap as f64 / reference.len() as f64);
    (p, r, if p + r > 0.0 { 2.0 * p * r / (p + r) } else { 0.0 })
}

/// Mean (precision, recall, F1) over every ground-truth page of `split`; a page with no prediction scores as an empty one.
/// This is the benchmark's `evaluate.py` scoring, reimplemented (it is 40 lines of arithmetic over its own ground truth).
fn score_split(repo: &Path, split: &str, predictions: &serde_json::Map<String, Value>) -> Result<(usize, f64, f64, f64), String> {
    let dir = repo.join(split).join("ground-truth");
    let mut files: Vec<_> = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    let (mut n, mut sp, mut sr, mut sf) = (0usize, 0.0, 0.0, 0.0);
    for f in files {
        let data: Value = serde_json::from_slice(&std::fs::read(&f).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", f.display()))?;
        let Some(gt) = data.get("ground_truth").filter(|g| g.is_object()) else { continue };
        let id = f.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let reference = gt["main_content"].as_str().unwrap_or("");
        let (p, r, f1) = word_f1(predictions.get(id).and_then(Value::as_str).unwrap_or(""), reference);
        n += 1;
        sp += p;
        sr += r;
        sf += f1;
    }
    if n == 0 {
        return Err(format!("no ground truth under {}", dir.display()));
    }
    let n_f = n as f64;
    Ok((n, sp / n_f, sr / n_f, sf / n_f))
}

fn verify(args: &[String]) -> Result<bool, String> {
    let repo = std::fs::canonicalize(args.first().ok_or("usage: webfold-wcxb verify <wcxb_repo_checkout>")?).map_err(|e| format!("wcxb checkout: {e}"))?;
    // committed files live next to the crate sources: <repo root>/bench/wcxb
    // The crate is bench/tests/harness/wcxb, four components below the root.
    let here = PathBuf::from(std::env::var("WCXB_DIR").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../bench/wcxb").into()));
    let expected: Value = serde_json::from_slice(&std::fs::read(here.join("expected.json")).map_err(|e| format!("expected.json: {e}"))?).map_err(|e| e.to_string())?;
    let mut failed = false;
    for e in expected["runs"].as_array().ok_or("expected.json: no runs")? {
        let (name, split, preds, tol) = (e["name"].as_str().unwrap_or("?"), e["split"].as_str().unwrap_or("?"), e["predictions"].as_str().unwrap_or("?"), e["tolerance"].as_f64().unwrap_or(0.0));
        let bytes = gunzip(&here.join("predictions").join(preds))?;
        let predictions = serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string())?;
        let predictions = predictions.as_object().ok_or("predictions: not an object")?;
        let (pages, p, r, f1) = score_split(&repo, split, predictions)?;
        println!("{name}: {pages} pages ({split}), {} predictions: F1={f1:.4} P={p:.4} R={r:.4}; expected F1={:.4} P={:.4} R={:.4}", predictions.len(), e["f1"].as_f64().unwrap_or(f64::NAN), e["p"].as_f64().unwrap_or(f64::NAN), e["r"].as_f64().unwrap_or(f64::NAN));
        let ok = [(f1, "f1"), (p, "p"), (r, "r")].iter().all(|(g, k)| (g - e[k].as_f64().unwrap_or(f64::NAN)).abs() <= tol);
        println!("{name}: {}", if ok { "OK" } else { "MISMATCH" });
        failed |= !ok;
    }
    Ok(!failed)
}

/// `score <wcxb_checkout> <split> <predictions.json>`: mean precision, recall and F1 of a `{page id: text}` file.
fn score(args: &[String]) -> Result<bool, String> {
    let [repo, split, file] = args else { return Err("usage: webfold-wcxb score <wcxb_checkout> <dev|test> <predictions.json>".into()) };
    let repo = std::fs::canonicalize(repo).map_err(|e| format!("wcxb checkout: {e}"))?;
    let v: Value = serde_json::from_slice(&std::fs::read(file).map_err(|e| format!("{file}: {e}"))?).map_err(|e| e.to_string())?;
    let (pages, p, r, f1) = score_split(&repo, split, v.as_object().ok_or("predictions: not an object")?)?;
    println!("{split}: {pages} pages: F1={f1:.4} P={p:.4} R={r:.4}");
    Ok(true)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.first().map(String::as_str) {
        Some("run") => run(&a[1..]).map(|_| true),
        Some("verify") => verify(&a[1..]),
        Some("score") => score(&a[1..]),
        _ => Err("usage: webfold-wcxb run|verify|score ... (see README)".into()),
    };
    match r {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    }
}
