use crate::{arg_present, arg_usize, arg_val};
use std::collections::HashMap;
use std::sync::Arc;
use webfold::search::exec::{Composite, FlareSolverrExecutor, NativeExecutor};
use webfold::search::fetch_policy::{Egress, PolicyTable};
use webfold::search::route::{build_urlset, metrics, Extractor, Raw, Router};
use webfold::search::urlset::write_manifest;

const MIN_WORDS: usize = 150;

/// Bytes to markdown, and whether it is a document worth keeping. HTML goes through the trained
/// main-content selector, PDFs through superdocuments, text and markdown pass through.
pub(crate) fn extract_markdown(url: &str, raw: &Raw) -> (String, bool) {
    let ct = raw
        .content_type
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let text = if ct.contains("pdf") || raw.body.starts_with(b"%PDF") {
        // the same path as `webfold md file.pdf`: expand object streams, then superdocuments
        if webfold::pdf_guard::check_inflation(&raw.body).is_err() {
            return (String::new(), false);
        }
        let bytes = crate::pdf_objstm::expand_object_streams(&raw.body)
            .unwrap_or_else(|_| raw.body.clone());
        superdocuments::pdf::extract_markdown(&bytes).unwrap_or_default()
    } else if ct.contains("html") || ct.contains("xml") || ct.is_empty() {
        let html = webfold::charset::decode(raw.content_type.as_deref(), &raw.body).text;
        let (blocks, ctxs) = webfold::html_extract::to_blocks_with_ctx(&html, url);
        let blocks = webfold::html_extract::main_select::select_main(
            blocks,
            &ctxs,
            webfold::html_extract::main_select::DEFAULT_THRESHOLD,
        );
        webfold::render(&blocks, None, 1).0
    } else {
        webfold::charset::decode(raw.content_type.as_deref(), &raw.body).text
    };
    let ok = text.split_whitespace().count() >= MIN_WORDS;
    (text, ok)
}

/// The router `route` and `ask` share: policy from `--policy`, executors from the flags given.
pub(crate) fn build_router(args: &[String], concurrency: usize) -> Result<Arc<Router>, String> {
    let policy = match arg_val(args, "--policy") {
        Some(p) => {
            PolicyTable::from_json(&std::fs::read_to_string(&p).map_err(|e| format!("{p}: {e}"))?)?
        }
        None => PolicyTable::default(),
    };
    let mut proxies = HashMap::new();
    for (flag, egress) in [
        ("--proxy-datacentre", Egress::Datacentre),
        ("--proxy-residential", Egress::Residential),
        ("--proxy-tor", Egress::Tor),
    ] {
        if let Some(p) = arg_val(args, flag) {
            proxies.insert(egress, p);
        }
    }
    let mut execs: Vec<Box<dyn webfold::search::route::Executor>> =
        vec![Box::new(NativeExecutor::new(proxies, 30_000))];
    if let Some(ep) = arg_val(args, "--flaresolverr") {
        execs.push(Box::new(FlareSolverrExecutor::new(&ep, "webfold-route")?));
    }
    let extract: Arc<Extractor> = Arc::new(extract_markdown);
    let mut router = Router::new(policy, Arc::new(Composite(execs)), extract, concurrency);
    router.contact_email = arg_val(args, "--email");
    Ok(Arc::new(router))
}

/// `webfold route <blocks-file|-> [--manifest out.jsonl] [--texts dir] [--policy p.json] [--email e]
/// [--flaresolverr host:port] [--proxy-datacentre|--proxy-residential|--proxy-tor url] [--concurrency n]`
///
/// Reads answer blocks (a JSON array of strings, or text split on blank lines), extracts links in
/// parallel, de-duplicates them, fetches each distinct URL under per-host policy and writes a JSONL
/// manifest plus reconciled coverage metrics.
pub(crate) fn route_cmd(args: &[String]) {
    let Some(input) = args.get(2).filter(|a| !a.starts_with("--")) else {
        eprintln!("usage: webfold route <blocks-file|-> [--manifest out.jsonl] [--texts dir] [--policy p.json] [--email e] [--flaresolverr host:port] [--proxy-datacentre|--proxy-residential|--proxy-tor url] [--concurrency n]");
        std::process::exit(2)
    };
    let text = if input == "-" {
        std::io::read_to_string(std::io::stdin()).unwrap_or_default()
    } else {
        std::fs::read_to_string(input).unwrap_or_else(|e| {
            eprintln!("{input}: {e}");
            std::process::exit(2)
        })
    };
    let blocks: Vec<String> = serde_json::from_str(&text)
        .unwrap_or_else(|_| text.split("\n\n").map(str::to_string).collect());
    let concurrency = arg_usize(args, "--concurrency").unwrap_or(32).clamp(1, 256);
    let router = build_router(args, concurrency).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2)
    });
    let (set, mentions) = build_urlset(&blocks);
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let t0 = std::time::Instant::now();
    let records = rt.block_on(router.run(&set));
    if let Some(dir) = arg_val(args, "--texts") {
        std::fs::create_dir_all(&dir).ok();
        for r in &records {
            if let Some(t) = &r.text {
                std::fs::write(format!("{dir}/{:05}.md", r.entry.id), t).ok();
            }
        }
    }
    if let Some(m) = arg_val(args, "--manifest") {
        if let Err(e) = write_manifest(std::path::Path::new(&m), &records) {
            eprintln!("manifest {m}: {e}");
            std::process::exit(1)
        }
    }
    let mut m = metrics(&records, &mentions);
    m["wall_ms"] = serde_json::json!(t0.elapsed().as_millis() as u64);
    m["bloom_false_positives"] = serde_json::json!(set.bloom_false_positives);
    if arg_present(args, "--records") {
        m["records"] = serde_json::json!(records);
    }
    println!("{m}");
}
