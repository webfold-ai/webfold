use std::path::{Path, PathBuf};

use webfold_memory_h2h::backend::{Backend, Scope};
use webfold_memory_h2h::backends::{controls, iotadb};
use webfold_memory_h2h::corpus::{load_docs, load_queries, write_jsonl, Doc};
use webfold_memory_h2h::runner;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, ext, out);
            } else if p.extension().map(|x| x == ext).unwrap_or(false) {
                out.push(p);
            }
        }
    }
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A word that appears in `a` and NOT in `b`: the probe for cross-workspace leakage.
fn distinctive_word(a: &[Doc], b: &[Doc]) -> String {
    let other: String = b.iter().map(|d| d.text.to_lowercase()).collect::<Vec<_>>().join(" ");
    let mut best = String::new();
    for d in a {
        for w in d.text.split_whitespace() {
            let lw = w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
            if lw.len() < 6 || !lw.chars().all(|c| c.is_ascii_alphabetic()) {
                continue;
            }
            if other.contains(&lw) {
                continue;
            }
            if best.is_empty() || lw.len() > best.len() {
                best = lw;
            }
        }
        if !best.is_empty() {
            break;
        }
    }
    best
}

/// HTML -> (title, text). `main`/`article` when present, else body; script/style/nav/footer dropped.
fn html_doc(html: &str) -> (String, String) {
    use scraper::{Html, Selector};
    let d = Html::parse_document(html);
    let sel = |s: &str| Selector::parse(s).unwrap();
    let title = d
        .select(&sel("h1"))
        .next()
        .map(|e| e.text().collect::<String>())
        .or_else(|| d.select(&sel("title")).next().map(|e| e.text().collect::<String>()))
        .map(|t| clean(&t))
        .unwrap_or_default();
    let root = d.select(&sel("main")).next().or_else(|| d.select(&sel("article")).next()).or_else(|| d.select(&sel("body")).next());
    let skip: Vec<_> = ["script", "style", "nav", "footer", "noscript"].iter().map(|s| sel(s)).collect();
    let mut text = String::new();
    if let Some(r) = root {
        for n in r.descendants() {
            if let Some(t) = n.value().as_text() {
                let hidden = n.ancestors().filter_map(scraper::ElementRef::wrap).any(|a| skip.iter().any(|s| s.matches(&a)));
                if !hidden {
                    text.push_str(t);
                    text.push(' ');
                }
            }
        }
    }
    let title = title.split(" | ").next().unwrap_or("").to_string();
    (title, clean(&text))
}

fn prepare(site: &str, raw: &Path, out: &Path, limit: usize) -> Result<(), String> {
    let mut files = Vec::new();
    walk(raw, if site == "rfcs" { "md" } else { "html" }, &mut files);
    files.sort();
    // evenly spaced subset so a cap does not bias toward early paths
    if files.len() > limit {
        let step = files.len() as f64 / limit as f64;
        files = (0..limit).map(|i| files[(i as f64 * step) as usize].clone()).collect();
    }
    let mut rows = Vec::new();
    for f in files {
        let body = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        let rel = f.strip_prefix(raw).unwrap_or(&f).to_string_lossy().to_string();
        let (title, text) = if site == "rfcs" {
            let t = rel.trim_end_matches(".md").trim_start_matches(|c: char| c.is_ascii_digit() || c == '-').replace(['-', '_'], " ");
            (t, clean(&body))
        } else {
            html_doc(&body)
        };
        if text.split_whitespace().count() < 40 {
            continue;
        }
        rows.push(serde_json::json!({"id": format!("{site}:{rel}"), "site": site, "url": rel, "title": title, "text": text}));
    }
    println!("{site}: {} docs", rows.len());
    write_jsonl(out, &rows)
}

fn gen_queries(docs: &Path, out: &Path, seed: u64, n: usize) -> Result<(), String> {
    let docs = load_docs(docs)?;
    let mut title_count = std::collections::HashMap::new();
    for d in &docs {
        *title_count.entry(d.title.to_lowercase()).or_insert(0usize) += 1;
    }
    let mut st = seed | 1;
    let mut next = || {
        st ^= st << 13;
        st ^= st >> 7;
        st ^= st << 17;
        st
    };
    let mut idx: Vec<usize> = (0..docs.len()).collect();
    for i in (1..idx.len()).rev() {
        idx.swap(i, (next() as usize) % (i + 1));
    }
    let mut rows = Vec::new();
    for &i in idx.iter().take(n) {
        let d = &docs[i];
        let words: Vec<&str> = d.text.split_whitespace().collect();
        // SYNTHETIC span query: a 9-word span from the middle half of the page.
        if words.len() >= 60 {
            let lo = words.len() / 4;
            let start = lo + (next() as usize) % (words.len() / 2 - 9);
            rows.push(serde_json::json!({"qid": format!("{}-span-{i}", d.site), "site": d.site, "kind": "synthetic-span",
                "query": words[start..start + 9].join(" "), "relevant": [d.id]}));
        }
        // SYNTHETIC title query, only when the title identifies exactly one page.
        if title_count[&d.title.to_lowercase()] == 1 && d.title.split_whitespace().count() >= 2 {
            rows.push(serde_json::json!({"qid": format!("{}-title-{i}", d.site), "site": d.site, "kind": "synthetic-title",
                "query": d.title, "relevant": [d.id]}));
        }
    }
    println!("{} synthetic queries", rows.len());
    write_jsonl(out, &rows)
}

/// The workspace this run indexes into: `personal` (the account's own tenant string) or `org:<id>`.
fn scope_of(a: &[String]) -> Scope {
    let w = arg(a, "--workspace").unwrap_or_else(|| "personal".into());
    Scope { workspace: w }
}

fn make_backend(name: &str, a: &[String], scope: &Scope) -> Result<Box<dyn Backend>, String> {
    Ok(match name {
        "iotadb" => Box::new(iotadb_backend(a, scope.clone())?),
        "ocr-iotadb" | "ocr-iotadb-redact" | "ocr-shuffled-iotadb" => Box::new(webfold_memory_h2h::screens::OcrPipeline {
            engine: if name == "ocr-shuffled-iotadb" { "shuffled".into() } else { "tesseract".into() },
            redact: name == "ocr-iotadb-redact",
            inner: iotadb_backend(a, scope.clone())?,
            stats: vec![],
        }),
        "control-random" => Box::new(controls::RandomRanker::new(scope.clone())),
        "control-reversed" => Box::new(controls::Reversed(iotadb_backend(a, scope.clone())?)),
        #[cfg(feature = "memvid")]
        "memvid" => {
            let mut m = webfold_memory_h2h::backends::memvid::MemvidLex::new(scope.clone());
            m.chunk = arg(a, "--chunk").and_then(|v| v.parse().ok()).unwrap_or(0);
            m.no_sketch = a.iter().any(|x| x == "--no-sketch");
            m.clean = !a.iter().any(|x| x == "--raw-query");
            m.or_query = a.iter().any(|x| x == "--or-query");
            Box::new(m)
        }
        "ssm-lex" | "ssm-sem" | "ssm-auto" => {
            let bin = PathBuf::from(arg(a, "--ssm-bin").unwrap_or_else(|| "upstream/ssm/src/bin/ssm".into()));
            Box::new(webfold_memory_h2h::backends::ssm::Ssm::new(std::fs::canonicalize(bin).map_err(|e| e.to_string())?, &name[4..], scope.clone()))
        }
        "maw" => {
            let root = PathBuf::from(arg(a, "--site-root").ok_or("--site-root")?);
            let port: u16 = arg(a, "--port").and_then(|v| v.parse().ok()).unwrap_or(18200);
            let r2 = root.clone();
            std::thread::spawn(move || { let _ = serve(&r2, port); });
            std::thread::sleep(std::time::Duration::from_millis(300));
            let bin = PathBuf::from(arg(a, "--maw-bin").unwrap_or_else(|| "upstream/maw/node_modules/.bin/maw".into()));
            Box::new(webfold_memory_h2h::backends::maw::Maw::new(bin, root, port, scope.clone()))
        }
        other => return Err(format!("unknown system {other}")),
    })
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r: Result<(), String> = (|| match a.first().map(String::as_str) {
        Some("prepare") => prepare(&a[1], Path::new(&a[2]), Path::new(&a[3]), arg(&a, "--limit").and_then(|v| v.parse().ok()).unwrap_or(400)),
        Some("genqueries") => gen_queries(Path::new(&a[1]), Path::new(&a[2]), arg(&a, "--seed").and_then(|v| v.parse().ok()).unwrap_or(7), arg(&a, "--n").and_then(|v| v.parse().ok()).unwrap_or(100)),
        Some("shots") => {
            let docs: Vec<Doc> = arg(&a, "--docs").ok_or("--docs")?.split(',').map(|p| load_docs(Path::new(p))).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect();
            webfold_memory_h2h::shots::generate(&docs, Path::new(&a[1]), arg(&a, "--n").and_then(|v| v.parse().ok()).unwrap_or(150), arg(&a, "--seed").and_then(|v| v.parse().ok()).unwrap_or(11), &arg(&a, "--chromium").unwrap_or_else(|| "chromium".into()))
        }
        #[cfg(feature = "memvid")]
        Some("memvid-depth") => memvid_depth(Path::new(&a[1])),
        Some("report") => {
            println!("{}", webfold_memory_h2h::report::report(Path::new(&a[1])));
            Ok(())
        }
        #[cfg(feature = "memvid")]
        Some("memvid-try") => memvid_try(Path::new(&a[1]), Path::new(&a[2]), &a[3], a[4].parse().map_err(|_| "chunk")?),
        Some("shots-corpus") => webfold_memory_h2h::screens::to_corpus(Path::new(&a[1]), Path::new(&a[2]), Path::new(&a[3])),
        Some("ocr-eval") => {
            let home = PathBuf::from(arg(&a, "--home").unwrap_or_else(|| "work/ocr-eval-home".into()));
            std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
            let home = std::fs::canonicalize(home).map_err(|e| e.to_string())?;
            let ssm = arg(&a, "--ssm-bin").map(PathBuf::from);
            let v = webfold_memory_h2h::screens::ocr_eval(&a[1], Path::new(&a[2]), ssm.as_deref(), &home)?;
            if let Some(o) = arg(&a, "--out") {
                std::fs::write(o, v.to_string()).map_err(|e| e.to_string())?;
            }
            println!("{v}");
            Ok(())
        }
        Some("serve") => serve(Path::new(&a[1]), a[2].parse().map_err(|_| "port")?),
        Some("run") => {
            let system = arg(&a, "--system").ok_or("--system")?;
            let scope = scope_of(&a);
            let docs: Vec<Doc> = arg(&a, "--docs").ok_or("--docs a.jsonl,b.jsonl")?.split(',').map(|p| load_docs(Path::new(p))).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect();
            let queries = arg(&a, "--queries").ok_or("--queries")?.split(',').map(|p| load_queries(Path::new(p))).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect::<Vec<_>>();
            let work = PathBuf::from(arg(&a, "--work").unwrap_or_else(|| format!("work/{system}")));
            let mut b = make_backend(&system, &a, &scope)?;
            let res = runner::run(b.as_mut(), &docs, &queries, &work, arg(&a, "--build-runs").and_then(|v| v.parse().ok()).unwrap_or(1), 3)?;
            let mut jv = runner::to_json(&res);
            let mut files = serde_json::Map::new();
            for p in arg(&a, "--docs").unwrap_or_default().split(',').chain(arg(&a, "--queries").unwrap_or_default().split(',')) {
                if !p.is_empty() {
                    files.insert(p.to_string(), serde_json::Value::String(sha256_of(Path::new(p))));
                }
            }
            let exe = std::fs::read_link("/proc/self/exe").unwrap_or_default();
            jv["scope"] = serde_json::json!({"workspace": scope.workspace});
            jv["manifest"] = serde_json::json!({
                "argv": a, "harness_sha256": sha256_of(&exe), "input_sha256": files,
                "scope": {"workspace": scope.workspace},
                "iotadb_git_sha": std::env::var("MH2H_IOTADB_SHA").ok(),
                "iotadb_bin_sha256": arg(&a, "--iotadb-bin").map(|p| sha256_of(Path::new(&p))),
                "iotadb_pin": arg(&a, "--iotadb-bin").and_then(|p| std::fs::read_to_string(Path::new(&p).with_file_name("iotadb-server.pin")).ok()).map(|s| s.trim().to_string()),
                "pin_verified": arg(&a, "--iotadb-bin").is_some(),
                "upstream_pins": std::env::var("MH2H_UPSTREAM_PINS").ok(),
                "workdir_fresh": true,
                "utc": std::process::Command::new("date").args(["-u", "+%FT%TZ"]).output().ok().and_then(|o| String::from_utf8(o.stdout).ok()).map(|s| s.trim().to_string()),
            });
            let j = jv.to_string();
            if let Some(o) = arg(&a, "--out") {
                std::fs::write(o, &j).map_err(|e| e.to_string())?;
            }
            println!("{j}");
            Ok(())
        }
        Some("isolate") => {
            // The workspace isolation control: two workspaces, ONE server, two tables. Each workspace's docs must be
            // invisible to the other. This is the negative control for the scope: if the tables were shared, this
            // fails; if the harness silently dropped the scope, this fails too.
            let sa = Scope { workspace: arg(&a, "--workspace-a").unwrap_or_else(|| "personal".into()) };
            let sb = Scope { workspace: arg(&a, "--workspace-b").unwrap_or_else(|| "org:7".into()) };
            let da: Vec<Doc> = arg(&a, "--docs-a").ok_or("--docs-a")?.split(',').map(|p| load_docs(Path::new(p))).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect();
            let db: Vec<Doc> = arg(&a, "--docs-b").ok_or("--docs-b")?.split(',').map(|p| load_docs(Path::new(p))).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect();
            let bin = PathBuf::from(arg(&a, "--iotadb-bin").ok_or("--iotadb-bin")?);
            let port: u16 = arg(&a, "--port").and_then(|v| v.parse().ok()).unwrap_or(18400);
            let work = PathBuf::from(arg(&a, "--work").unwrap_or_else(|| "work/isolate".into()));
            let _ = std::fs::remove_dir_all(&work);
            std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
            let mut sg = iotadb::Iotadb::new(std::fs::canonicalize(bin).map_err(|e| e.to_string())?, port);
            sg.start(&work.join("iotadb-data"))?;
            let ta = sa.table(iotadb::TABLE_BASE);
            let tb = sb.table(iotadb::TABLE_BASE);
            sg.ingest(&ta, &da)?;
            sg.ingest(&tb, &db)?;
            // A word that is in A and not in B, and the other way round.
            let wa = distinctive_word(&da, &db);
            let wb = distinctive_word(&db, &da);
            let ha = sg.bm25(&ta, &wa, 20, "or").unwrap_or_default();
            let hb = sg.bm25(&tb, &wb, 20, "or").unwrap_or_default();
            let a_ids: Vec<&str> = da.iter().map(|d| d.id.as_str()).collect();
            let b_ids: Vec<&str> = db.iter().map(|d| d.id.as_str()).collect();
            let a_into_b: Vec<&str> = hb.iter().map(|h| h.doc_id.as_str()).filter(|id| a_ids.contains(id)).collect();
            let b_into_a: Vec<&str> = ha.iter().map(|h| h.doc_id.as_str()).filter(|id| b_ids.contains(id)).collect();
            // The strongest form: a word that only exists in A must return NOTHING from B's table.
            let leak_word = sg.bm25(&tb, &wa, 20, "or").unwrap_or_default();
            let leak_word_hits = leak_word.iter().filter(|h| a_ids.contains(&h.doc_id.as_str())).count();
            let out = serde_json::json!({
                "workspace_a": sa.workspace, "table_a": ta, "docs_a": da.len(),
                "workspace_b": sb.workspace, "table_b": tb, "docs_b": db.len(),
                "distinctive_word_a": wa, "distinctive_word_b": wb,
                "hits_a_in_table_a": ha.len(), "hits_b_in_table_b": hb.len(),
                "a_docs_found_in_b": a_into_b, "b_docs_found_in_a": b_into_a,
                "a_only_word_hits_in_b": leak_word_hits,
                "isolated": a_into_b.is_empty() && b_into_a.is_empty() && leak_word_hits == 0,
            });
            if let Some(o) = arg(&a, "--out") {
                std::fs::write(o, out.to_string()).map_err(|e| e.to_string())?;
            }
            println!("{out}");
            if out["isolated"] != serde_json::Value::Bool(true) {
                return Err("the workspaces are NOT isolated".into());
            }
            Ok(())
        }
        _ => Err("usage: memory-h2h prepare|genqueries|run|isolate ...".into()),
    })();
    if let Err(e) = r {
        eprintln!("error: {e}");
        std::process::exit(2);
    }
}

/// Minimal static file server for the frozen snapshot, so crawlers hit localhost, never the live site.
pub fn serve(root: &Path, port: u16) -> Result<(), String> {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    eprintln!("serving {} on 127.0.0.1:{port}", root.display());
    for s in l.incoming().flatten() {
        let root = root.to_path_buf();
        std::thread::spawn(move || {
            let mut s = s;
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req.split_whitespace().nth(1).unwrap_or("/").split(['?', '#']).next().unwrap_or("/").to_string();
            let rel = path.trim_start_matches('/');
            let mut p = root.join(rel);
            if rel.contains("..") {
                let _ = s.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
                return;
            }
            if p.is_dir() {
                p = p.join("index.html");
            }
            match std::fs::read(&p) {
                Ok(body) => {
                    let ct = match p.extension().and_then(|e| e.to_str()) {
                        Some("html") => "text/html; charset=utf-8",
                        Some("css") => "text/css",
                        Some("js") => "text/javascript",
                        Some("xml") => "application/xml",
                        _ => "application/octet-stream",
                    };
                    let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                    let _ = s.write_all(&body);
                }
                Err(_) => {
                    let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                }
            }
        });
    }
    Ok(())
}

/// Probe how deep into a document memvid-core's lexical index reaches: for each char offset, take a 9-word span that
/// starts there in docs long enough to contain it, and report the share found at rank <= 10.
#[cfg(feature = "memvid")]
fn memvid_depth(docs_path: &Path) -> Result<(), String> {
    use webfold_memory_h2h::backend::Backend;
    let docs = load_docs(docs_path)?;
    let mut m = webfold_memory_h2h::backends::memvid::MemvidLex::default();
    m.clean = true;
    m.no_sketch = std::env::var("MH2H_NO_SKETCH").is_ok();
    let w = PathBuf::from("work/memvid-depth");
    let _ = std::fs::remove_dir_all(&w);
    std::fs::create_dir_all(&w).map_err(|e| e.to_string())?;
    m.index(&docs, &w)?;
    m.open(&w)?;
    for off in [0usize, 250, 500, 1000, 2000, 4000, 8000, 16000, 32000] {
        let (mut found, mut tried) = (0, 0);
        for d in docs.iter().filter(|d| d.text.len() > off + 400).take(60) {
            let tail = &d.text[off.min(d.text.len())..];
            let tail = tail.char_indices().nth(0).map(|_| tail).unwrap_or("");
            let tail = tail.split_once(' ').map(|x| x.1).unwrap_or(tail);
            let span: Vec<&str> = tail.split_whitespace().take(9).collect();
            if span.len() < 9 {
                continue;
            }
            tried += 1;
            if let Ok(h) = m.query(&span.join(" "), 10) {
                if h.iter().any(|x| x.doc_id == d.id) {
                    found += 1;
                }
            }
        }
        println!("offset {off:>6} chars: {found}/{tried} spans found at rank<=10");
    }
    Ok(())
}

/// Debug aid: show what memvid returns for one query against an already-built index (MH2H_REUSE_INDEX).
#[cfg(feature = "memvid")]
fn memvid_try(docs_path: &Path, work: &Path, q: &str, chunk: usize) -> Result<(), String> {
    use webfold_memory_h2h::backend::Backend;
    let docs = load_docs(docs_path)?;
    let mut m = webfold_memory_h2h::backends::memvid::MemvidLex::default();
    m.chunk = chunk;
    m.clean = !std::env::var("MH2H_RAW").is_ok();
    m.or_query = std::env::var("MH2H_OR").is_ok();
    m.no_sketch = std::env::var("MH2H_NO_SKETCH").is_ok();
    let w = work.to_path_buf();
    m.index(&docs, &w)?;
    m.open(&w)?;
    println!("system: {}", m.name());
    match m.query(q, 5) {
        Ok(h) => {
            for x in h {
                println!("{:.3} {}", x.score, x.doc_id);
            }
        }
        Err(e) => println!("ERROR: {e}"),
    }
    Ok(())
}

fn iotadb_backend(a: &[String], scope: Scope) -> Result<iotadb::IotadbPosting, String> {
    let bin = PathBuf::from(arg(a, "--iotadb-bin").ok_or("--iotadb-bin <iotadb-server>")?);
    // Pin check: refuse any binary that is not the one built from the pinned source commit.
    let want_src = std::env::var("MH2H_IOTADB_SHA").map_err(|_| "MH2H_IOTADB_SHA (pinned iotaDB commit) is required")?;
    let pin = std::fs::read_to_string(bin.with_file_name("iotadb-server.pin")).map_err(|e| format!("no iotadb-server.pin beside the binary ({e}): build with bench/scripts/build_iotadb.sh"))?;
    let mut it = pin.split_whitespace();
    let (pin_src, pin_sha) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
    let got = sha256_of(&bin);
    if pin_src != want_src || pin_sha != got {
        return Err(format!("iotaDB pin mismatch: want source {want_src}, pin says {pin_src}; binary sha256 {got}, pin says {pin_sha}"));
    }
    let port: u16 = arg(a, "--port").and_then(|v| v.parse().ok()).unwrap_or(18300);
    let mode = arg(a, "--mode").unwrap_or_else(|| "or".into());
    Ok(iotadb::IotadbPosting::new(std::fs::canonicalize(bin).map_err(|e| e.to_string())?, port, &mode, scope))
}

fn sha256_of(p: &Path) -> String {
    std::process::Command::new("sha256sum")
        .arg(p)
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.split_whitespace().next().map(str::to_string))
        .unwrap_or_else(|| "unknown".into())
}
