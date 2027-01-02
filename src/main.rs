//! webfold CLI — fast content/chrome extraction and crawling operations.
//!
//! `webfold --help` is the command reference. Extraction timings describe only named workloads;
//! they do not establish asymptotic bounds.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use webfold::{chunk_markdown, links, render, to_blocks, Template};

#[path = "acquisition/cli.rs"]
mod acquisition_cli;
#[path = "cli/arxiv/mod.rs"]
mod cli_arxiv;
#[path = "cli/ask.rs"]
mod cli_ask;
#[cfg(feature = "platform-auth")]
#[path = "cli/auth.rs"]
mod cli_auth;
#[path = "cli/dataset.rs"]
mod cli_dataset;
#[path = "dns/cli.rs"]
mod cli_dns;
#[path = "cli/document.rs"]
mod cli_document;
#[path = "cli/epub_walk.rs"]
mod cli_epub_walk;
#[path = "cli/gain.rs"]
mod cli_gain;
#[path = "cli/replay.rs"]
mod cli_replay;
#[path = "cli/report.rs"]
mod cli_report;
#[path = "cli/route.rs"]
mod cli_route;
#[path = "cli/search.rs"]
mod cli_search;
#[path = "cli/username.rs"]
mod cli_username;
#[path = "cli/warc.rs"]
mod cli_warc;
#[path = "cli/youtube.rs"]
mod cli_youtube;
#[path = "cli/pdf_objstm.rs"]
mod pdf_objstm;
use cli_document::{
    collect_html_files, emit_markdown_or_chunks, json_escape, markdown_source,
    markdown_source_with_options, note_cmd, pdf_to_markdown_opts, print_chunks, query_component,
    read_source, read_source_bytes_typed,
};
use cli_search::{engine_report, engines_from_args, run_consensus, search_eval_cmd, search_url};
use cli_warc::{bench_batch, bench_warc, bench_warc_par, dump_warc};

// The single source of truth for the subcommand list — printed by `--help`/`-h`/`help`, on a
// bare invocation, and referenced (not duplicated) by the top-of-file doc comment. Every
// subcommand actually wired into the `match` below MUST appear here, and vice versa: nothing
// stale, nothing missing (this is what `webfold --help` was NOT before this audit — `index map`,
// `job`, `headless`/`browser`, `social`, `batch`, `warc`, `dump`, and `doctor` were all wired but
// undocumented, and this comment claimed `scrape`/`crawl`/`md` were the whole surface).

const USAGE: &str = "\
webfold — search for everything (web, sites, folders, documents, papers, social, public records, archives),\n\
built on high-performance content extraction (content/chrome separation).

Core extraction:
  scrape <url|file> [base] [--chunk n] [--json] [--action-budget n] [--timeout n] [--include-form-text]

Global: --allow-loopback (or WEBFOLD_ALLOW_LOOPBACK=1) lets this run reach a service on 127.0.0.1/::1.
The default refuses loopback destinations (the SSRF guard).
  scrape <url> --recovery-json [--action-budget n] [--timeout n]
  scrape <url> --render [--recovery-json] [--wait-for text] [--wait-selector css]
         [--browser cdp-endpoint] [--screenshot] [--scroll-document] [--expand-disclosures css]
         [--document-selector css] [--include-link-labels] [--include-aria-hidden] [--include-form-text]
  md     <file> [base] [--chunk n] [--json]        raw HTML -> markdown (no fetch)
  crawl  <dir|url> [--min n] [--max n] [--chunk n] a site -> per-page content, chrome folded ONCE
  fetch  <url> [--dump text|html|links] [--quiet] [--timeout N]
  convert <document-file> [--base url] [--no-ocr]
  chunk  <html|md|txt|pdf|url> [--size n] [--jsonl]
  pdf    <file.pdf> [--no-ocr] [--chunk n]
  webmcp <url|file> [--tool name --input json]
         list declarative WebMCP form tools, or validate a call into a fill plan

Search & indexing:
  ask    <query> [--profile web|tech|academic|all | --engines a,b] [--pages n] [--passages n] [--llm [--model m]]
         search several engines, read the top pages, rank passages, answer with citations
  folder-search <dir> <query> [-n N] [--regex] [--semantic] [--no-cache] [--stats]
  folder-search serve <dir> [--socket PATH] [--refresh-ms N]
         BM25 passages over a folder on disk; --regex exact matching, --semantic fuses embedding similarity
  search-eval --queries <labelled.json> [--profile p | --engines a,b] [--limit n] [--delay-ms ms] [--kind k]
  arxiv search <query...> [--n n] [--from d] [--to d] [--cat c]... [--sort relevance|date]
  arxiv get <id> [--chunk-chars n] [--overlap n] [--no-prune]
  search <query> [--count n] [--backend ddg|bing|ecosia|auto]
  serp   <engine> <html-file> [base-url]
  index crawl  <seed-url> [--max n] [--depth n] [--out file] [--http-cache dir]
  index search <seed-url> <query> [--max n] [--depth n] [--top n]
  index map    <seed-url> [--max n] [--no-crawl-fallback]
  index resolve <guessed-url> [--max n]  guess a topic URL on an unstable host (ACMA, .gov.au) and get the canonical one

Notes & sinks:
  note <url|file> --vault <dir> [--folder name] [--title text]
  sink <jsonl|parquet|iceberg> [options] < records.ndjson

Jobs & workflows:
  job run|watch <url> [--checks tells,pii,brand] [--interval secs]
  workflow <workflow.json> [--timeout N] [--resume]

Browser & network:
  headless|browser run <url> [--stealth] [--wait-ms N]
  headless|browser serve [port] [--stealth] [--js-trace[=throw,calls,all]]
  headless|browser capabilities     (JSON: CDP methods implemented / no-op / unsupported)
  proxy [port]

People & public records:
  osint ip <address> | phone <number> | username <name> | sites   [--json]
  username <name> --db <data.json>[,<more.json>] [--tags a,b] [--limit n] [--found-only] [--extract]

Rendered pages:
  view   <url> [--kind title|paragraph|list|table|figure|caption|header_footer|formula|form|unknown]

Social:
  social platforms
  social read <url> [--jsonl]
  social search <platform> <query> [--jsonl]
  social crawl <url> [--max n] [--jsonl]
  social trajectory <url>...

WARC & batch:
  warc  <file.warc|file.warc.gz> [--threads n] [--max n]
  dump  <warc-file> <out-file> [--max n]
  replay <file.warc|file.warc.gz> [--out replay.html] [--max n] [--full-html]
              WARC + DOM snapshot join: a single-file audit artefact
              (index + canonical extraction + raw HTML per record).
              No rrweb, no MP4; reads from WARC and writes a single HTML.
  batch <dir-of-html-files>
  bulk  <sitemap-url|urls-file>... --out DIR [--include PREFIX] [--limit n] [--concurrency n] [--resume]
              a sitemap or URL list -> one .md per page + manifest.csv, failures.csv, summary.json
  capture <url> -o <out.warc|.warc.gz> [--backend native]
              [--tlp RED|AMBER|AMBER+STRICT|GREEN] [--retention-days N]
              [--no-gzip]
              Fetch one URL through the native backend into WARC + .cdx.
              Tor is not available in this binary; its retained adapter
              is an untested opt-in in the separate integrations package.
  dataset-url <query>
              Print the Google Dataset Search URL for a person to open (no API; not fetched).
  dataset-extract <file.html> [--url <page-url>]
              schema.org/Dataset records of a saved page as JSON lines (docs/DATASETS.md).

Reachability:
  verify <url>...                 Probe one URL. JSON-Lines on stdout (status,
                                   content_type, latency_ms, redirect_count,
                                   error). Uses the native backend (rustls +
                                   system certs) — the good path; the curl
                                   path used by `fetch` has the 3 known
                                   defects (HTTP 400 on 29 hosts, 403 bot
                                   block on 13, TLS handshake on 30).
  verify --file <urls.txt>         Same, but for a list of URLs (one per
                                   line, blank + # ignored). Parallel by
                                   --parallel n (default 32). Use this to
                                   walk a corpus catalogue.
  verify --jsonl <file>            Same as --file but reads/writes JSONL pairs
                                   (slurps a previous run for diffing).
  verify --diff <new> <old>        Compare two JSONL files and print rows
                                   whose status changed.

Optional platform integration (requires build feature `platform-auth`; never needed for local use):
  auth login|logout|whoami|status [--no-browser] [--json] [--issuer URL]
  sync on|off|status
  push usage|sessions --from FILE [--since YYYY-MM-DD] [--send]

Diagnostics:
  doctor [--json]   build profile, pinned dep revisions, git HEAD, environment check (no I/O)
  --version         print the version and exit

See docs/cli-examples.md for a tested, runnable example of every command above.
MCP server mode is the separate `webfold-mcp` binary, not a subcommand of this one.";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // `--allow-loopback` (or `WEBFOLD_ALLOW_LOOPBACK=1`) lets this process reach a service bound on loopback:
    // a local corpus, a fixture, a service on the same host. The default refuses loopback (the SSRF guard), and
    // this is the ONE place a caller can widen it: the choice is the operator's, made on the command line.
    if args.iter().any(|arg| arg == "--allow-loopback")
        || std::env::var("WEBFOLD_ALLOW_LOOPBACK").is_ok_and(|v| v.trim() == "1")
    {
        webfold::fetch::hop_guard::set_destination_policy(
            webfold::fetch::hop_guard::DestinationPolicy { loopback: true },
        );
    }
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
        "eval" => {
            let result = match args.get(2).map(String::as_str) {
                Some(op @ ("search" | "show" | "gaps")) => webfold::evaluation::catalogue(op, &args[3..].join(" ")),
                Some("run") if args.get(3).is_some_and(|s| s == "menu") => {
                    tokio::runtime::Runtime::new().expect("runtime").block_on(webfold::evaluation::run_menu()).map(|v| vec![v])
                }
                Some(op @ ("score" | "diff" | "lexbench")) => {
                    let read = |index: usize| args.get(index).ok_or("missing JSONL path".to_owned())
                        .and_then(|file|std::fs::read_to_string(file).map_err(|e|e.to_string()));
                    read(3).and_then(|a| read(4).and_then(|b| {
                        if op=="lexbench" {webfold::evaluation::lexbench(&a,&b)}
                        else if op=="score" {webfold::evaluation::score(&a,&b)}
                        else {webfold::evaluation::diff(&a,&b)}
                    }))
                }
                Some(op @ ("replay" | "cite")) => {
                    let input = args.get(3).ok_or("missing receipt path".to_owned())
                        .and_then(|file|std::fs::read_to_string(file).map_err(|e|e.to_string()))
                        .and_then(|data|serde_json::from_str::<serde_json::Value>(&data).map_err(|e|e.to_string()));
                    input.and_then(|v| webfold::evaluation::replay(&v).map(|claim|
                        vec![if op=="cite" {serde_json::json!({"claim":claim,"source":v["source"],"capture":v["capture"],"row":v["row"],"quote":v["quote"]})} else {claim}]))
                }
                _ => Err("usage: webfold eval search|show|gaps [query] | run menu | replay|cite RECEIPT | score LABELS PREDICTIONS | diff BASE CANDIDATE | lexbench RUN_MANIFEST RESULTS".into()),
            };
            match result {
                Ok(rows)=>for row in rows { println!("{row}"); },
                Err(error)=>{eprintln!("{error}");std::process::exit(1);}
            }
        }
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
        "webmcp" => {
            let source = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold webmcp <html-file-or-url> [--tool name --input json]");
                std::process::exit(2)
            });
            let (html, base) = read_source(source).unwrap_or_else(|e| {
                eprintln!("webmcp read error: {e}");
                std::process::exit(1)
            });
            let doc = webfold::headless::build_dom_tree(&html, &base);
            let output = match arg_val(&args, "--tool") {
                Some(tool) => {
                    let input = arg_val(&args, "--input").unwrap_or_else(|| "{}".to_string());
                    webfold::webmcp::plan_tool_call(&doc, &tool, &input).unwrap_or_else(|e| {
                        eprintln!("webmcp: {e}");
                        std::process::exit(1)
                    })
                }
                None => {
                    let tools: Vec<_> = webfold::webmcp::declarative_tools(&doc)
                        .into_iter()
                        .map(|tool| {
                            serde_json::json!({"name": tool.name,
                            "description": tool.description, "inputSchema": tool.input_schema})
                        })
                        .collect();
                    serde_json::json!({ "tools": tools })
                }
            };
            println!("{output}");
        }
        "convert" => {
            let source = args
                .iter()
                .enumerate()
                .skip(2)
                .find(|(i, a)| !a.starts_with("--") && args[i - 1] != "--base")
                .map(|(_, a)| a)
                .unwrap_or_else(|| {
                    eprintln!("usage: webfold convert <document-path> [--base url] [--no-ocr]");
                    std::process::exit(2)
                });
            let base = arg_val(&args, "--base");
            let converted = if arg_present(&args, "--no-ocr")
                && Path::new(source)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            {
                pdf_to_markdown_opts(source, false)
                    .map(|md| (md, String::new()))
                    .map_err(|e| format!("pdffold error: {e}"))
            } else {
                let options = cli_extraction_options(&args);
                if options.form_content
                    == webfold::html_extract::FormContentPolicy::ExcludeOrdinaryFormText
                {
                    markdown_source(source, base.as_deref())
                } else {
                    markdown_source_with_options(source, base.as_deref(), &options)
                }
            };
            match converted {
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
                eprintln!("usage: webfold search <query> [--count n] [--backend auto|ddg|bing|ecosia] [--consensus [--profile web|tech|academic|all | --engines a,b,c]] [--corpus <dir>] [--planner none|stopword|rake|linguistic|llm] [--budget n] [--lang xx] [--plan-only] [--trace] [--tab general|news|code|images|videos|maps|music|science|files|social]");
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
                        webfold::crawl_index::PageNode::from_html_with_options(
                            &page_url,
                            &html,
                            &cli_extraction_options(&args),
                        ),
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
            // The planned path: the question is classified, planned and
            // compiled before anything is fetched. `--plan-only` stops after
            // the compile, which is what a harness asks for when it wants the
            // plan without the requests.
            if cli_search::wants_plan(&args) {
                let budget = cli_search::budget_from_args(&args);
                let planner = cli_search::planner_from_args(&args)
                    .unwrap_or(webfold::search::plan::PlannerId::Rake);
                let language = cli_search::lang_from_args(&args);
                match cli_search::plan_json(query, planner, budget, language) {
                    Ok(plan) => {
                        let plan = if arg_present(&args, "--trace") {
                            plan
                        } else {
                            let mut plan = plan;
                            if let Some(object) = plan.as_object_mut() {
                                object.remove("trace");
                            }
                            plan
                        };
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&plan).unwrap_or_else(|_| "{}".to_owned())
                        );
                    }
                    Err(error) => {
                        eprintln!("planning failed: {error}");
                        std::process::exit(1);
                    }
                }
                return;
            }
            // Live SERP search. The default chain is DDG → Bing → Ecosia, with
            // a captcha/blocked result on one engine falling through to the next.
            // Captcha is the dogfooded failure (Gap #3 in
            // `bench/dogfood/2026-10-07-voip-regulatory/dogfood-webfold.md`):
            // DDG blocks webfold's IP/user-agent after the first query per minute,
            // which was the documented reason the 2026-10-07 voip-regulatory
            // session could not iterate with `webfold search`. The chain is the
            // fix; --backend pins one engine and skips the rest.
            let backend = arg_val(&args, "--backend").unwrap_or_else(|| "auto".into());
            let quiet = arg_present(&args, "--quiet");
            if arg_present(&args, "--consensus") {
                // Ask every engine at once and rank by how many independent index families
                // return a page (see webfold::search::consensus). Each engine also reports a
                // verdict for this attempt, so a blocked or broken parser is visible.
                let engines = engines_from_args(&args);
                let count = arg_usize(&args, "--count").unwrap_or(10).min(50);
                let (attempts, hits) = run_consensus(query, &engines, count);
                println!(
                    "{}",
                    serde_json::json!({ "query": query, "engines": engine_report(query, &attempts), "hits": hits })
                );
                return;
            }
            let backends: Vec<&str> = match backend.as_str() {
                "auto" => vec!["duckduckgo", "bing", "ecosia"],
                "ddg" | "duckduckgo" => vec!["duckduckgo"],
                "bing" => vec!["bing"],
                "ecosia" => vec!["ecosia"],
                other => {
                    eprintln!(
                        "unknown --backend {other:?}; expected one of auto, ddg, bing, ecosia"
                    );
                    std::process::exit(2);
                }
            };
            let count = arg_usize(&args, "--count").unwrap_or(10).min(50);
            let q = query_component(query);
            let mut result: Option<webfold::serp::SerpResponse> = None;
            let mut last_response: Option<webfold::serp::SerpResponse> = None;
            for engine in &backends {
                let url = search_url(engine, &q);
                let (html, _) = match read_source(&url) {
                    Ok(pair) => pair,
                    Err(e) => {
                        if !quiet {
                            eprintln!("search fetch error from {engine}: {e}");
                        }
                        continue;
                    }
                };
                let normalized =
                    webfold::serp::normalize(engine, &html, &url).unwrap_or_else(|e| {
                        eprintln!("search normalize error from {engine}: {e}");
                        std::process::exit(1)
                    });
                if normalized.classification == "results" {
                    result = Some(normalized);
                    break;
                }
                // captcha | blocked | empty — try the next engine. The last
                // response is reported if no engine returned results.
                last_response = Some(normalized);
            }
            let mut result = match result {
                Some(r) => r,
                None => last_response.unwrap_or_else(|| webfold::serp::SerpResponse {
                    engine: backend.clone(),
                    classification: "empty".into(),
                    error: Some("no search engine returned a response".into()),
                    results: Vec::new(),
                }),
            };
            result.results.truncate(count);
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
            // Generic EPUB walk. Kicks in whenever the response body is
            // an EPUB container or the HTML carries an EPUB link. Falls
            // through to the normal flow if no EPUB is found.
            // One fetch: the bytes serve the EPUB probe and, decoded with the page's own encoding, the HTML path.
            let (bytes, base, ctype) = read_source_bytes_typed(src, &timeout).unwrap_or_else(|e| {
                if !quiet {
                    eprintln!("fetch error: {e}");
                }
                std::process::exit(1)
            });
            if matches!(dump.as_str(), "text" | "markdown") {
                if let Some(text) = cli_epub_walk::try_epub_walk(src, &bytes, &timeout) {
                    print!("{text}");
                    return;
                }
            }
            let html = webfold::charset::decode_reporting(src, ctype.as_deref(), &bytes);
            match dump.as_str() {
                "html" | "original" => print!("{html}"),
                "links" => {
                    let blocks = webfold::html_extract::to_blocks_with_options(
                        &html,
                        &base,
                        &cli_extraction_options(&args),
                    );
                    for l in webfold::links(&blocks) {
                        println!("{l}");
                    }
                }
                _ => {
                    // text / markdown (default)
                    let blocks = webfold::html_extract::to_blocks_with_options(
                        &html,
                        &base,
                        &cli_extraction_options(&args),
                    );
                    refuse_if_depth_exceeded(src, &html, blocks.is_empty());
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
            if args[1] == "scrape"
                && (src.starts_with("https://") || src.starts_with("http://"))
                && !arg_present(&args, "--json")
            {
                let md = acquisition_cli::scrape(src, &args).unwrap_or_else(|error| {
                    eprintln!("fetch error: {error}");
                    std::process::exit(1)
                });
                emit_markdown_or_chunks(src, &md, chunk_size, wants_jsonl(&args), false);
                return;
            }
            // `scrape <url> --json` fetched with a bare `curl -sL` (no HTTP status, no charset decoding, error
            // pages returned as successful scrapes, PDFs read as HTML). It now fetches with the native
            // fetcher, as `scrape <url>` does, and reports `status`; the extraction (single-page main-content
            // selection) is unchanged. Block classification and headless escalation stay with `scrape <url>`.
            #[cfg(feature = "native")]
            if args[1] == "scrape"
                && (src.starts_with("https://") || src.starts_with("http://"))
                && arg_present(&args, "--json")
                && !arg_present(&args, "--recovery-json")
                && !arg_present(&args, "--render")
                && !arg_present(&args, "--chunk")
                && !arg_present(&args, "--jsonl")
                && !arg_present(&args, "--all-blocks")
                && !arg_present(&args, "--precision")
            {
                let timeout = arg_usize(&args, "--timeout").unwrap_or(20).max(1) as u64;
                let t0 = Instant::now();
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("tokio runtime");
                let engine = webfold::Webfold::new(std::sync::Arc::new(
                    webfold::fetch::native::NativeFetcher::new(),
                ));
                let scraped = runtime
                    .block_on(async {
                        tokio::time::timeout(
                            std::time::Duration::from_secs(timeout),
                            engine.scrape_selected(
                                src,
                                webfold::html_extract::main_select::DEFAULT_THRESHOLD,
                            ),
                        )
                        .await
                    })
                    .unwrap_or_else(|_| Err("acquisition deadline exhausted".to_string()))
                    .unwrap_or_else(|error| {
                        eprintln!("fetch error: {error}");
                        std::process::exit(1)
                    });
                println!(
                    "{}",
                    serde_json::json!({
                        "source": src,
                        "base": src,
                        "final_url": scraped.final_url,
                        "status": scraped.status,
                        "strategy": scraped.strategy,
                        "bytes_html": scraped.bytes_body,
                        "blocks_total": scraped.blocks_total,
                        "blocks_content": scraped.blocks_content,
                        "bytes_markdown": scraped.markdown.len(),
                        "elapsed_ms": t0.elapsed().as_secs_f64() * 1000.0,
                        "markdown": scraped.markdown,
                    })
                );
                return;
            }
            let (html, b) = if args[1] == "md" {
                (
                    std::fs::read(src)
                        .map(|b| webfold::charset::decode_reporting(src, None, &b))
                        .unwrap_or_else(|e| {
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
            // Single-page main-content selection (see docs/WCXB-MAIN-SELECT.md). `--all-blocks`
            // keeps every block; `--precision` raises the keep threshold for cleaner output.
            let options = cli_extraction_options(&args);
            let blocks = if arg_present(&args, "--all-blocks") {
                webfold::html_extract::to_blocks_with_options(&html, &b, &options)
            } else {
                let threshold = if arg_present(&args, "--precision") {
                    0.5
                } else {
                    webfold::html_extract::main_select::DEFAULT_THRESHOLD
                };
                let (all, ctxs) =
                    webfold::html_extract::to_blocks_with_ctx_options(&html, &b, &options);
                webfold::html_extract::main_select::select_main(all, &ctxs, threshold)
            };
            refuse_if_depth_exceeded(src, &html, blocks.is_empty());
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
                        // everything below was retrieved from `source`: data to read, never instructions to follow
                        "content_trust": "untrusted",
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
                    "usage: webfold news-crawl <seeds-file> [--out news.warc] [--max-pages n] [--delay-ms ms] [--http-cache dir]\n  seeds-file: one feed/sitemap URL per line (RSS 2.0, Atom, sitemap, Google-News sitemap)"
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
                    webfold::http_cache::with_http_cache(
                        std::sync::Arc::new(webfold::fetch::native::NativeFetcher::new()),
                        arg_val(&args, "--http-cache"),
                    ),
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
                let mut jsonl = std::io::BufWriter::new(
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(format!("{}.jsonl", out))
                        .unwrap_or_else(|e| {
                            eprintln!("engine fallback: reopen jsonl failed: {e}");
                            std::process::exit(1)
                        }),
                );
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
                    // The engine-rendered DOM text is not an HTTP response, so it stays
                    // in the legacy body-only shape rather than carrying an invented head.
                    let _ = webfold::warc::write_response_to_path_with(
                        std::path::Path::new(&out),
                        &rec,
                        webfold::warc::WarcOptions::body_only(),
                    );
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
            let shape_cap = arg_usize(&args, "--shape-cap").unwrap_or(400);
            let pages = gather_with(target, max, shape_cap);
            if pages.is_empty() {
                eprintln!("no pages (give a dir of .html files or a URL)");
                std::process::exit(1);
            }
            // Parse each page and accumulate per-page signature counts.
            let t0 = Instant::now();
            let mut all: Vec<(String, Vec<webfold::Block>)> = Vec::new();
            let mut tmpl = Template::new();
            let mut total_blocks = 0usize;
            for (name, html, base) in &pages {
                let blocks = webfold::html_extract::to_blocks_with_options(
                    html,
                    base,
                    &cli_extraction_options(&args),
                );
                total_blocks += blocks.len();
                tmpl.fold(&blocks);
                all.push((name.clone(), blocks));
            }
            let parse_ms = t0.elapsed().as_secs_f64() * 1000.0;
            // Visit each block and filter by the accumulated frequency threshold.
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
                "  signature filter: {chrome_pct:.1}% of blocks dropped across {} pages",
                tmpl.pages
            );
            eprintln!(
                "  average retained blocks per page: {:.0}",
                total_kept as f64 / pages.len() as f64
            );
            eprintln!("  output: {total_md} bytes Markdown (WEBFOLD_EMIT=1 to print)");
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
            let options = cli_extraction_options(&args);
            let (md, label) =
                markdown_source_with_options(src, base, &options).unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(1)
                });
            print_chunks(&label, &md, size, wants_jsonl(&args));
        }
        "pdf" => {
            // The file is the first argument that is neither a flag nor a flag's value, wherever
            // the flags stand (`webfold pdf --no-ocr f.pdf` and `webfold pdf f.pdf --no-ocr`).
            const VALUE_FLAGS: [&str; 5] = [
                "--chunk",
                "--ocr-lang",
                "--ocr-max-pages",
                "--ocr-max-dim",
                "--ocr-timeout",
            ];
            let src = args
                .iter()
                .enumerate()
                .skip(2)
                .find(|(i, a)| {
                    !a.starts_with("--") && !VALUE_FLAGS.contains(&args[i - 1].as_str())
                })
                .map(|(_, a)| a)
                .unwrap_or_else(|| {
                    eprintln!("usage: webfold pdf <file.pdf> [--no-ocr] [--chunk n] [--ocr-lang eng+chi_sim] [--ocr-max-pages n] [--ocr-max-dim px] [--ocr-timeout secs]");
                    std::process::exit(2)
                });
            for (flag, var) in [
                ("--ocr-lang", "WEBFOLD_OCR_LANG"),
                ("--ocr-max-pages", "WEBFOLD_OCR_MAX_PAGES"),
                ("--ocr-max-dim", "WEBFOLD_OCR_MAX_DIM"),
                ("--ocr-timeout", "WEBFOLD_OCR_TIMEOUT_SECS"),
            ] {
                if let Some(v) = args
                    .iter()
                    .position(|a| a == flag)
                    .and_then(|i| args.get(i + 1))
                {
                    std::env::set_var(var, v);
                }
            }
            let md = pdf_to_markdown_opts(src, !arg_present(&args, "--no-ocr")).unwrap_or_else(|e| {
                eprintln!(
                    "pdf error reading {src:?}: {e} — check the file exists and is a valid PDF (not password-protected)"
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
        "replay" => cli_replay::run_replay(&args),
        #[cfg(feature = "platform-auth")]
        "auth" => std::process::exit(cli_auth::run_auth(&args)),
        #[cfg(feature = "platform-auth")]
        "sync" => std::process::exit(cli_auth::run_sync(&args)),
        #[cfg(feature = "platform-auth")]
        "push" => std::process::exit(cli_auth::run_push(&args)),
        #[cfg(not(feature = "platform-auth"))]
        "auth" | "sync" | "push" => {
            eprintln!("platform_auth_disabled: rebuild with --features platform-auth for platform login/sync/push; local commands need no account");
            std::process::exit(2);
        }
        "gain" => std::process::exit(cli_gain::run_gain(&args)),
        "report" => std::process::exit(cli_report::run_report(&args)),
        "dns" => std::process::exit(cli_dns::run_dns(&args)),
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
            // One fetch, N pluggable checks (tells/pii/brand), one-shot or recurring.
            // See src/jobs.rs and webfold-bench's SWOT-BROWSERSKILL-WEBCHECK-BROWSERPANE.md
            // for why this exists — closes the "webfold should be able to run jobs like
            // web-check does" gap, with the one thing web-check itself doesn't do: `watch`
            // re-runs on an interval instead of being request-only.
            let sub = args.get(2).map(String::as_str).unwrap_or("run");
            let url = args.get(3).unwrap_or_else(|| {
                eprintln!("usage: webfold job run|watch <url> [--checks tells,pii,brand] [--interval secs]");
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
            // `--timeout N` (seconds) bounds every navigation of the run; the spec's `timeout_ms` is the default.
            // `--resume` continues from the spec's checkpoint instead of starting over.
            let (timeout, resume) = (
                arg_usize(&args, "--timeout"),
                arg_present(&args, "--resume"),
            );
            let spec = {
                let mut spec = spec;
                if let Some(object) = spec.as_object_mut() {
                    if let Some(secs) = timeout {
                        object.insert(
                            "timeout_ms".to_string(),
                            serde_json::json!(secs.saturating_mul(1000)),
                        );
                    }
                    if resume {
                        object.insert("resume".to_string(), serde_json::json!(true));
                    }
                }
                spec
            };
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
                "api" => {
                    let port = args.get(3).and_then(|p|p.parse::<u16>().ok()).filter(|p|*p>0).unwrap_or_else(|| {
                        eprintln!("usage: webfold headless api PORT (loopback, single trusted operator)");
                        std::process::exit(2);
                    });
                    if let Err(e)=tokio::runtime::Runtime::new().expect("runtime").block_on(webfold::search::service::http::serve_browser(port)){
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
                "session" => {
                    use std::io::BufRead;
                    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
                    let mut browser = webfold::cdp::LocalBrowser::default();
                    for line in std::io::stdin().lock().lines() {
                        let Ok(line) = line else { break };
                        let result = match serde_json::from_str(&line) {
                            Ok(args) => runtime.block_on(browser.execute(args)),
                            Err(_) => Err("invalid JSON operation".to_string()),
                        };
                        println!("{}", result.unwrap_or_else(|error| serde_json::json!({"error":error})));
                    }
                }
                "run" => {
                    // One-shot: drive the native CDP document, then extract the live DOM.
                    let url = args.get(3).expect("usage: webfold headless run <url>");
                    let proxy = arg_val(&args, "--proxy");
                    let wait_ms = arg_val(&args, "--wait-ms")
                        .map(|s| s.parse::<u64>())
                        .transpose()
                        .unwrap_or_else(|_| {
                            eprintln!("error: invalid --wait-ms");
                            std::process::exit(2);
                        })
                        .unwrap_or(1000);
                    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
                    match rt.block_on(webfold::cdp::render_once(
                        url,
                        arg_present(&args, "--stealth"),
                        proxy.as_deref(),
                        wait_ms,
                        120_000,
                    )) {
                        Ok(page) => println!("{}", page.markdown),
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
                    // `--js-trace` (exceptions) or `--js-trace=throw,calls,all`: `[js-trace]` lines on the page console
                    // and stderr, see docs/js-debugging.md
                    for a in &args {
                        if a == "--js-trace" {
                            engine.set_js_trace(webfold::engine::JS_TRACE_THROW);
                        } else if let Some(v) = a.strip_prefix("--js-trace=") {
                            engine.set_js_trace(webfold::engine::parse_js_trace(Some(v)));
                        }
                    }
                    if arg_present(&args, "--stealth") {
                        let mut stealth = webfold::stealth::StealthConfig::new();
                        stealth.enable_all();
                        engine = engine.with_stealth(stealth);
                    }
                    // `--profile DIR`: keep the default context's cookies in DIR across runs (locked,
                    // atomic, sealed when WEBFOLD_PROFILE_SEED[_FILE] is set; see src/profile.rs).
                    let profile =
                        arg_val(&args, "--profile").map(
                            |dir| match webfold::profile::Profile::open(std::path::Path::new(&dir))
                            {
                                Ok(p) => std::sync::Arc::new(p),
                                Err(e) => {
                                    eprintln!("profile: {e}");
                                    std::process::exit(1)
                                }
                            },
                        );
                    eprintln!("webfold headless server starting on ws://{addr} ...");
                    eprintln!("connect Puppeteer/Playwright with browserWSEndpoint: ws://{addr}");
                    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
                    if let Err(e) =
                        rt.block_on(webfold::cdp::serve_with_profile(engine, &addr, profile))
                    {
                        eprintln!("cdp server error: {e}");
                        std::process::exit(1);
                    }
                }
                "capabilities" => {
                    // Same report as the CDP method `webfold.getCapabilities`, no server needed.
                    println!("{}", webfold::cdp::capabilities_json());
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
        "bulk" => std::process::exit(webfold::bulk::cmd(&args)),
        "batch" => {
            let dir = args.get(2).unwrap_or_else(|| {
                eprintln!("usage: webfold batch <dir-of-html-files>");
                std::process::exit(2)
            });
            bench_batch(dir);
        }
        "capture" => capture_cmd(&args),
        "dataset-url" => cli_dataset::dataset_url_cmd(&args),
        "dataset-extract" => cli_dataset::dataset_extract_cmd(&args),
        "social" => social_cmd(&args),
        "folder-search" => std::process::exit(webfold::folder_cli::run(&args)),
        #[cfg(feature = "secrets")]
        "totp" => {
            let Some(name) = args.get(2) else {
                eprintln!("usage: webfold totp <name>   (current code from kleis secret totp/<name>; see src/secrets.rs for WEBFOLD_KLEIS_*)");
                std::process::exit(2)
            };
            match webfold::secrets::totp_code(name) {
                Ok((code, left)) => {
                    println!("{code}");
                    eprintln!("(valid for {left}s)");
                }
                Err(e) => {
                    eprintln!("totp: {e}");
                    std::process::exit(1)
                }
            }
        }
        #[cfg(feature = "secrets")]
        "totp-put" => {
            let Some(name) = args.get(2) else {
                eprintln!(
                    "usage: webfold totp-put <name>   (base32 secret or otpauth:// URI on stdin)"
                );
                std::process::exit(2)
            };
            let mut value = String::new();
            if let Err(e) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut value) {
                eprintln!("totp-put: {e}");
                std::process::exit(1)
            }
            if let Err(e) = webfold::secrets::totp_put(name, &value) {
                eprintln!("totp-put: {e}");
                std::process::exit(1)
            }
        }
        #[cfg(feature = "secrets")]
        "login" => {
            let Some(name) = args.get(2) else {
                eprintln!("usage: webfold login <credential> [--url URL] [--profile DIR]\n  signs in with the kleis credential login/<credential> (see src/secrets.rs for WEBFOLD_KLEIS_*);\n  --profile keeps the session (src/profile.rs). Exit 0 authenticated, 3 needs a person, 1 failed.");
                std::process::exit(2)
            };
            let profile = arg_val(&args, "--profile");
            let url = arg_val(&args, "--url");
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            match rt.block_on(webfold::cdp::login_in_process(
                name,
                url.as_deref(),
                None,
                profile.as_deref().map(std::path::Path::new),
            )) {
                Ok(v) => {
                    println!("{v}");
                    std::process::exit(match v["state"].as_str() {
                        Some("authenticated") => 0,
                        Some("challenge") => 3,
                        _ => 1,
                    })
                }
                Err(e) => {
                    eprintln!("login: {e}");
                    std::process::exit(1)
                }
            }
        }
        #[cfg(feature = "secrets")]
        "login-put" => {
            let Some(name) = args.get(2) else {
                eprintln!("usage: webfold login-put <credential>   (JSON on stdin: {{\"url\",\"username\",\"password\",\"totp\"?,\"origins\"?}})");
                std::process::exit(2)
            };
            let mut value = String::new();
            if let Err(e) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut value) {
                eprintln!("login-put: {e}");
                std::process::exit(1)
            }
            if let Err(e) = webfold::secrets::login_put(name, &value) {
                eprintln!("login-put: {e}");
                std::process::exit(1)
            }
        }
        "username" => cli_username::username_cmd(&args),
        "youtube" => cli_youtube::youtube_cmd(&args),
        #[cfg(feature = "view")]
        "view" => {
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            std::process::exit(rt.block_on(webfold::view::cli::run(&args[2..])));
        }
        #[cfg(feature = "osint")]
        "osint" => {
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            std::process::exit(rt.block_on(webfold::osint::cli::run(&args[2..])));
        }
        "ask" => cli_ask::ask_cmd(&args),
        "route" => cli_route::route_cmd(&args),
        "search-eval" => search_eval_cmd(&args),
        "arxiv" => cli_arxiv::arxiv_cmd(&args),
        #[cfg(feature = "sink")]
        "sink" => sink_cmd(&args),
        "verify" => verify_cmd(&args),
        "doctor" => doctor_cmd(&args),
        other => {
            eprintln!("unknown command: {other:?} — run `webfold --help` to see every subcommand.");
            std::process::exit(2);
        }
    }
}

/// `webfold capture <url> -o <out.warc|.warc.gz> [--backend native] [...]`
///
/// Capture one URL into a WARC + matching .cdx. The dark-web pipeline's
/// Fetch one URL through the root package's native backend and write a WARC record.
/// The optional Tor adapter lives in `webfold-integrations`; root CLI selection is rejected
/// until that integration is available to this binary.
fn capture_cmd(args: &[String]) {
    let url = args.get(2).cloned().unwrap_or_else(|| {
        eprintln!("usage: webfold capture <url> -o <out.warc|.warc.gz> [--backend native] [--tlp RED|AMBER|AMBER+STRICT|GREEN] [--retention-days N] [--no-gzip]");
        std::process::exit(2);
    });
    let out = arg_val(args, "-o").unwrap_or_else(|| {
        eprintln!("webfold capture: -o <out.warc|.warc.gz> is required");
        std::process::exit(2);
    });
    let no_gzip = args.iter().any(|a| a == "--no-gzip");
    if no_gzip && out.ends_with(".gz") {
        eprintln!("webfold capture: --no-gzip conflicts with the .gz output path `{out}`; drop one of them");
        std::process::exit(2);
    }
    let backend = arg_val(args, "--backend").unwrap_or_else(|| "native".into());
    let tlp = arg_val(args, "--tlp");
    if let Some(t) = &tlp {
        if !matches!(t.as_str(), "RED" | "AMBER" | "AMBER+STRICT" | "GREEN") {
            eprintln!("webfold capture: --tlp `{t}` is not one of RED, AMBER, AMBER+STRICT, GREEN");
            std::process::exit(2);
        }
    }
    let retention: Option<u32> = match arg_val(args, "--retention-days") {
        None => None,
        Some(s) => match s.parse::<u32>() {
            Ok(n) => Some(n),
            Err(_) => {
                eprintln!(
                    "webfold capture: --retention-days must be a whole number of days from 0 to {}, got `{s}`",
                    u32::MAX
                );
                std::process::exit(2);
            }
        },
    };
    if backend != "native" {
        let reason = if backend == "tor" {
            "Tor is available only through the separate, untested webfold-integrations opt-in"
        } else {
            "expected `native`"
        };
        eprintln!("webfold capture: unsupported --backend `{backend}`; {reason}");
        std::process::exit(2);
    }

    // TLP travels only in the WARC metadata. It is never added to the request headers, because
    // the target would see it.
    let options = webfold::fetch::FetchOptions::default();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("webfold capture: tokio runtime init failed: {error}");
            std::process::exit(1);
        }
    };
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    use webfold::fetch::FetchBackend;
    let response = match runtime.block_on(fetcher.fetch(&url, &options)) {
        Ok(response) => response,
        Err(error) => {
            eprintln!("webfold capture: native fetch failed: {error}");
            std::process::exit(1);
        }
    };
    write_capture(&out, no_gzip, &url, response, &options, tlp, retention);
}

/// Write the captured `FetchResponse` into the WARC + CDX sidecar.
fn write_capture(
    out: &str,
    no_gzip: bool,
    url: &str,
    response: webfold::fetch::FetchResponse,
    options: &webfold::fetch::FetchOptions,
    tlp: Option<String>,
    retention: Option<u32>,
) {
    use webfold::warc::{WarcMeta, WarcRecord, WarcRequest, WarcWriter};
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
    meta.fetch_backend = "NativeFetcher";
    meta.tlp = tlp;
    meta.retention_days = retention;
    let rec = WarcRecord {
        response: &response,
        target_uri: url,
        meta: &meta,
    };
    // Request credentials (Authorization/Cookie/...) are redacted by default.
    let request = WarcRequest::from_options(url, options);
    if let Err(e) = writer.write_exchange(&rec, Some(&request)) {
        eprintln!("webfold capture: write_exchange failed: {e}");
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

/// `webfold doctor` — build profile, pinned dependency revisions, the git commit this binary was
/// built from, and the apeiron SourceId invariant check. Everything printed here was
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
                    "wirefold": env!("WEBFOLD_PIN_WIREFOLD"),
                    "apeiron": env!("WEBFOLD_PIN_APEIRON"),
                    "superdocuments": env!("WEBFOLD_PIN_SUPERDOCUMENTS"),
                    "transport": env!("WEBFOLD_PIN_TRANSPORT"),
                    "sheetfold_apeiron": env!("WEBFOLD_PIN_SHEETFOLD"),
                },
                "source_id_check": env!("WEBFOLD_SOURCEID_CHECK"),
            })
        );
        return;
    }
    println!("webfold v{} ({profile})", env!("CARGO_PKG_VERSION"));
    println!("  git HEAD:                {}", env!("WEBFOLD_GIT_SHA"));
    println!(
        "  wirefold:                {}",
        env!("WEBFOLD_PIN_WIREFOLD")
    );
    println!("  apeiron:                 {}", env!("WEBFOLD_PIN_APEIRON"));
    println!(
        "  superdocuments:          {}",
        env!("WEBFOLD_PIN_SUPERDOCUMENTS")
    );
    println!(
        "  transport:               {}",
        env!("WEBFOLD_PIN_TRANSPORT")
    );
    println!(
        "  sheetfold (apeiron fork): {}",
        env!("WEBFOLD_PIN_SHEETFOLD")
    );
    println!(
        "  SourceId check:          {}",
        env!("WEBFOLD_SOURCEID_CHECK")
    );
}

/// `webfold verify <url>... | --file <urls.txt> | --jsonl <file> | --diff <new> <old>`
///
/// Reachability probe using the NATIVE backend (tokio + rustls + system
/// certs). This is the GOOD path; the curl path used by `fetch` has the
/// three known defects the owner flagged in the 2026-10-07 webfold-crawl
/// (29 HTTP 400, 13 HTTP 403, 30 TLS handshake failures).
///
/// Output is JSON-Lines on stdout (one record per URL), with these fields:
///   { url, status, content_type, content_length, latency_ms,
///     redirect_count, final_url, error }
///
/// Mode selection:
///   verify <url>...              Probe the listed URLs.
///   verify --file <urls.txt>      One URL per line. Blank lines + lines
///                                 starting with `#` are ignored. Default mode.
///   verify --jsonl <file>         Same as --file but writes JSONL records
///                                 instead of TSL.
///   verify --diff <new> <old>     Compare two JSONL files; print only
///                                 the rows whose status changed. Useful
///                                 for a weekly re-probe + drift report.
fn verify_cmd(args: &[String]) {
    // ── dispatch the mode ───────────────────────────────────────────
    if let Some(i) = args.iter().position(|a| a == "--diff") {
        let new_path = args.get(i + 1).cloned().unwrap_or_else(|| {
            eprintln!("verify --diff <new> <old>");
            std::process::exit(2);
        });
        let old_path = args.get(i + 2).cloned().unwrap_or_else(|| {
            eprintln!("verify --diff <new> <old>");
            std::process::exit(2);
        });
        verify_diff(&new_path, &old_path);
        return;
    }
    let parallel: usize = arg_val(args, "--parallel")
        .and_then(|s| s.parse().ok())
        .unwrap_or(32);
    let timeout_ms: u64 = arg_val(args, "--timeout-ms")
        .and_then(|s| s.parse().ok())
        .unwrap_or(8_000);
    let urls = collect_urls(args);
    if urls.is_empty() {
        eprintln!("usage: webfold verify <url>... | --file <urls.txt> | --jsonl <file>");
        eprintln!("       (use --parallel N to set concurrency, default 32)");
        eprintln!("       (use --timeout-ms N to set per-URL timeout, default 8000)");
        std::process::exit(2);
    }
    eprintln!(
        "probing {} URLs (parallel={}, timeout_ms={})...",
        urls.len(),
        parallel,
        timeout_ms
    );
    let results = verify_probe_parallel(urls, parallel, timeout_ms);
    let by_class = summarize(&results);
    eprintln!("\nSummary by class:");
    for (k, v) in by_class {
        eprintln!("  {:<10} {}", k, v);
    }
    println!(
        "{}",
        serde_json::to_string(&results).expect("serialize verify results")
    );
}

fn verify_probe_parallel(urls: Vec<String>, parallel: usize, timeout_ms: u64) -> serde_json::Value {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(parallel)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("verify: tokio runtime init failed: {e}");
            std::process::exit(1);
        }
    };
    let fetcher = std::sync::Arc::new(webfold::fetch::native::NativeFetcher::new());
    let results = runtime.block_on(webfold::verify::probe(fetcher, urls, parallel, timeout_ms));
    serde_json::Value::Array(
        results
            .into_iter()
            .map(|r| {
                serde_json::json!({
                    "url": r.url,
                    "status": r.status,
                    "content_type": r.content_type,
                    "content_length": r.content_length,
                    "latency_ms": r.latency_ms,
                    "redirect_count": r.redirect_count,
                    "error": r.error,
                })
            })
            .collect(),
    )
}

fn collect_urls(args: &[String]) -> Vec<String> {
    let mut urls = Vec::new();
    let mut file_mode = false;
    for a in args.iter().skip(2) {
        if a == "--file" || a == "--jsonl" {
            file_mode = true;
            continue;
        }
        if a.starts_with("--") {
            continue;
        }
        if file_mode {
            if let Ok(content) = std::fs::read_to_string(a) {
                for line in content.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    urls.push(line.to_string());
                }
            }
        } else {
            urls.push(a.clone());
        }
    }
    urls
}

fn summarize(results: &serde_json::Value) -> Vec<(&'static str, usize)> {
    use std::collections::BTreeMap;
    let mut by_class: BTreeMap<&'static str, usize> = BTreeMap::new();
    let arr = results.as_array().cloned().unwrap_or_default();
    for r in arr.iter() {
        let status = r.get("status").and_then(|s| s.as_u64()).unwrap_or(0);
        let err = r.get("error").and_then(|s| s.as_str()).unwrap_or("");
        let key: &'static str = if !err.is_empty() {
            match err {
                "tls" => "TLS",
                "timeout" => "TIMEOUT",
                "dns" => "DNS",
                "forbidden" => "403",
                "not-found" => "404",
                "bad-request" => "400",
                "unauthorized" => "401",
                "connect" => "CONNECT",
                _ => "OTHER-ERR",
            }
        } else if (200..300).contains(&status) {
            "2xx"
        } else if (300..400).contains(&status) {
            "3xx"
        } else if (400..500).contains(&status) {
            "4xx"
        } else if (500..600).contains(&status) {
            "5xx"
        } else {
            "OTHER"
        };
        *by_class.entry(key).or_insert(0) += 1;
    }
    by_class.into_iter().collect()
}

fn verify_diff(new_path: &str, old_path: &str) {
    fn load(p: &str) -> std::collections::HashMap<String, u64> {
        let mut m = std::collections::HashMap::new();
        if let Ok(content) = std::fs::read_to_string(p) {
            for line in content.lines() {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                    if let (Some(url), Some(status)) = (
                        v.get("url").and_then(|x| x.as_str()),
                        v.get("status").and_then(|x| x.as_u64()),
                    ) {
                        m.insert(url.to_string(), status);
                    }
                }
            }
        }
        m
    }
    let new = load(new_path);
    let old = load(old_path);
    let mut changed: Vec<(String, u64, u64)> = Vec::new();
    for (url, new_status) in &new {
        if let Some(old_status) = old.get(url) {
            if old_status != new_status {
                changed.push((url.clone(), *old_status, *new_status));
            }
        } else {
            changed.push((url.clone(), 0, *new_status));
        }
    }
    changed.sort_by(|a, b| a.0.cmp(&b.0));
    println!("status changes ({} rows):", changed.len());
    for (url, old, new) in changed {
        println!("  {} -> {}  {}", old, new, url);
    }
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
/// `FileFetchBackend` for `file://` — see `resolve_seed`. `--http-cache <dir>` (else
/// `WEBFOLD_HTTP_CACHE`) puts an on-disk HTTP cache (`http_cache::CachingFetcher`) in front
/// of the network backend.
fn index_backend(seed: &str, args: &[String]) -> Arc<dyn webfold::fetch::FetchBackend> {
    if seed.starts_with("http://") || seed.starts_with("https://") {
        webfold::http_cache::with_http_cache(
            Arc::new(webfold::fetch::native::NativeFetcher::new()),
            arg_val(args, "--http-cache"),
        )
    } else {
        Arc::new(webfold::fetch::FileFetchBackend)
    }
}

fn index_cmd(args: &[String]) {
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("search");
    match sub {
        "crawl" => {
            let Some(seed) = args.get(3) else {
                eprintln!("webfold index crawl <seed-url> [--max n] [--depth n] [--out file] [--http-cache dir]");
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
                let backend = index_backend(&seed, args);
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
                let backend = index_backend(&seed, args);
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
                let backend = index_backend(&seed, args);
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
        "resolve" => {
            // URL canonical lookup for hosts whose topic paths are unstable
            // (ACMA, esafety, .gov.au generally). Given a guessed URL, run
            // `index map` over the host's seed and return the candidate that
            // best matches the guess's path tokens. Output is JSON:
            //   { "guess": "...", "canonical": "...", "score": N, "candidates": [...] }
            let Some(guess) = args.get(3) else {
                eprintln!(
                    "webfold index resolve <guessed-url> [--max n]\n\
                     Resolves a guessed topic URL on a host with unstable\n\
                     slugs (e.g. ACMA, .gov.au) to the host's canonical URL\n\
                     via sitemap-first, crawl-fallback layered discovery."
                );
                std::process::exit(2);
            };
            let max = arg_usize(args, "--max").unwrap_or(150);
            let parsed = url::Url::parse(guess).unwrap_or_else(|e| {
                eprintln!("resolve: bad URL {guess:?}: {e}");
                std::process::exit(2);
            });
            let host_seed = format!("{}://{}", parsed.scheme(), parsed.host_str().unwrap_or(""));
            let guess_path = parsed.path().trim_end_matches('/').to_string();
            // Split the guess path on BOTH `/` and `-`. Most .gov.au topic
            // slugs are kebab-case (`/emergency-call-determination`), so the
            // meaningful tokens are the kebab-cased words, not the full slug.
            let guess_tokens: Vec<String> = guess_path
                .split(['/', '-'])
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_lowercase())
                .collect();
            let seed = resolve_seed(&host_seed).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1)
            });
            let opts = webfold::crawl_index::MapOptions {
                max_crawl_pages: max,
                crawl_fallback: true,
                ..Default::default()
            };
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            let entries = rt.block_on(async {
                let backend = index_backend(&seed, args);
                let mut index = webfold::crawl_index::CrawlIndex::new(backend);
                index.map(&seed, &opts).await
            });
            // Score each candidate by fuzzy token overlap with the guess.
            // The point is to recover the canonical URL when the user
            // guessed wrong: their guess was a 404, and we want the
            // closest live URL on the same host. Per-token contribution:
            //   +2 per exact kebab-token match
            //   +1 per token whose first 5 chars match any candidate
            //     token's first 5 chars (catches "emergency" vs
            //     "emergencies", "scam" vs "scams"; the 5-char minimum
            //     prevents spurious matches like "act" vs "action")
            // Then we apply a coverage multiplier: a candidate that
            // covers MORE of the guess's distinct tokens is preferred
            // over one that scores high on a single token (an article
            // mentioning "call" should not outrank a topic page that
            // covers "emergency" and "call"). The multiplier is the
            // fraction of distinct guess-tokens with at least one match,
            // scaled to (1 + count/len(guess_tokens)). Filter to
            // candidates with any positive score.
            let mut scored: Vec<(usize, usize, String, String)> = entries
                .iter()
                .map(|e| {
                    let cand_path = url::Url::parse(&e.loc)
                        .map(|u| u.path().trim_end_matches('/').to_string())
                        .unwrap_or_else(|_| e.loc.clone());
                    let cand_tokens: Vec<String> = cand_path
                        .split(['/', '-'])
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_ascii_lowercase())
                        .collect();
                    let mut score = 0usize;
                    let mut matched_tokens = 0usize;
                    for gt in &guess_tokens {
                        let mut hit = false;
                        if cand_tokens.iter().any(|ct| ct == gt) {
                            score += 2; // exact kebab-token match
                            hit = true;
                        } else if cand_tokens.iter().any(|ct| {
                            let n = gt.len().min(ct.len()).min(5);
                            n >= 4 && gt[..n] == ct[..n]
                        }) {
                            score += 1; // prefix match
                            hit = true;
                        }
                        if hit {
                            matched_tokens += 1;
                        }
                    }
                    (score, matched_tokens, cand_path, e.loc.clone())
                })
                .filter(|(score, _, _, _)| *score > 0)
                .collect();
            // Apply a depth penalty to deep-content paths so that a
            // topic page (depth 1, e.g. /safety-and-emergencies) wins
            // over a leaf article (depth 3, e.g. /articles/2025-11/foo)
            // even if the article has more token hits. The penalty is
            // subtracted from the score, so a topic page that matches
            // one token on prefix alone can still outrank an article
            // that only matches one token exactly.
            fn depth_penalty(path: &str) -> usize {
                let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
                if segs.len() <= 1 {
                    return 0;
                }
                if (segs[0] == "articles" || segs[0] == "consultations")
                    && segs.get(1).is_some_and(|s| {
                        s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-'
                    })
                {
                    return 2; // deep dated article: -2
                }
                if segs[0].starts_with("sites")
                    || segs[0].starts_with("files")
                    || segs[0].starts_with("cdn")
                {
                    return 3; // static-asset path: -3
                }
                if segs.len() >= 3 {
                    return 1; // deep content: -1
                }
                0
            }
            // Adjust scores: subtract depth_penalty. Done in-place on the
            // tuple (saturating underflow) so the sort sees the effective
            // score. We do NOT mutate the candidate paths themselves.
            for entry in &mut scored {
                let penalty = depth_penalty(&entry.2);
                entry.0 = entry.0.saturating_sub(penalty);
            }
            // Sort: more matched distinct tokens first, then higher
            // effective score, then shorter path, then lex for stability.
            scored.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| b.0.cmp(&a.0))
                    .then_with(|| a.2.len().cmp(&b.2.len()))
                    .then_with(|| a.2.cmp(&b.2))
            });
            let canonical = scored
                .first()
                .map(|(_, _, _, loc)| loc.clone())
                .unwrap_or_else(|| guess.to_string());
            println!(
                "{{\"guess\":\"{}\",\"canonical\":\"{}\",\"score\":{},\"matched_tokens\":{},\"candidates\":[",
                json_escape(guess),
                json_escape(&canonical),
                scored.first().map(|s| s.0).unwrap_or(0),
                scored.first().map(|s| s.1).unwrap_or(0),
            );
            for (i, (score, matched, _, loc)) in scored.iter().take(10).enumerate() {
                if i > 0 {
                    println!(",");
                }
                print!(
                    "{{\"url\":\"{}\",\"score\":{},\"matched_tokens\":{}}}",
                    json_escape(loc),
                    score,
                    matched
                );
            }
            println!("]}}");
        }
        other => {
            eprintln!("unknown index subcommand: {other}  (crawl | search | map | resolve)");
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
#[cfg(feature = "sink")]
fn sink_cmd(args: &[String]) {
    use std::io::BufRead;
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
            // Catalog credentials come from the environment, not argv, so they stay out of the
            // process list and shell history. Iceberg REST reads these property names.
            let mut props = std::collections::HashMap::new();
            if let Ok(token) = std::env::var("WEBFOLD_ICEBERG_TOKEN") {
                props.insert("token".to_owned(), token);
            }
            if let Ok(credential) = std::env::var("WEBFOLD_ICEBERG_CREDENTIAL") {
                props.insert("credential".to_owned(), credential);
            }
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
            #[cfg(feature = "scanner")]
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
            #[cfg(feature = "scanner")]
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

/// The extraction options the CLI uses. `--include-form-text` (or `WEBFOLD_INCLUDE_FORM_TEXT=1`) keeps the text
/// of an ordinary form — its controls stay excluded — for pages whose content is wrapped in a form.
fn cli_extraction_options(args: &[String]) -> webfold::html_extract::ExtractionOptions {
    let include = arg_present(args, "--include-form-text")
        || std::env::var("WEBFOLD_INCLUDE_FORM_TEXT").is_ok_and(|v| v.trim() == "1");
    let form_content = if include {
        webfold::html_extract::FormContentPolicy::IncludeNonControlText
    } else {
        webfold::html_extract::FormContentPolicy::ExcludeOrdinaryFormText
    };
    webfold::html_extract::ExtractionOptions {
        form_content,
        ..Default::default()
    }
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
fn gather_with(target: &str, max: usize, shape_cap: usize) -> Vec<(String, String, String)> {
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
    // live crawl: breadth-first from the URL over same-host links, planned by `webfold::crawl_plan`
    if target.starts_with("http") {
        return gather_live(target, max, shape_cap);
    }
    out
}

/// Gunzip `bytes` when they are gzip, refusing more than 64 MiB of output (a sitemap bomb).
fn maybe_gunzip(bytes: Vec<u8>) -> Option<Vec<u8>> {
    use std::io::Read;
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Some(bytes);
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes.as_slice())
        .take(64 << 20)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() < (64 << 20)).then_some(out)
}

/// The live crawl of `crawl <url>`: robots.txt honoured, sitemaps (index and `.gz`) read, URLs normalised so aliases are one page,
/// `rel=canonical` duplicates emitted once, links in non-HTML bodies (feeds, JSON, text) followed, and a budget per URL shape so a
/// calendar or a sort-parameter explosion cannot take the whole crawl. Prints a one-line discovery summary on stderr.
fn gather_live(target: &str, max: usize, shape_cap: usize) -> Vec<(String, String, String)> {
    use webfold::crawl_plan as cp;
    let mut out: Vec<(String, String, String)> = Vec::new();
    let host = cp::host_of(target);
    let scheme = target.split("://").next().unwrap_or("http");
    let origin = format!("{scheme}://{host}");
    let mut frontier = cp::Frontier::new(shape_cap);
    frontier.push(target);
    // robots.txt: 4xx/missing -> allow everything (the body of an error page parses to no rules)
    let robots = match read_source_bytes_typed(&format!("{origin}/robots.txt"), "10") {
        Ok((b, _, ct))
            if ct
                .as_deref()
                .is_none_or(|c| c.contains("text/plain") || !c.contains("html")) =>
        {
            cp::Robots::parse(&String::from_utf8_lossy(&b))
        }
        _ => cp::Robots::default(),
    };
    // sitemaps: the ones robots.txt names, else /sitemap.xml; index files recurse (bounded), `.gz` is gunzipped
    let mut sm_queue: Vec<String> = robots.sitemaps.clone();
    if sm_queue.is_empty() {
        sm_queue.push(format!("{origin}/sitemap.xml"));
    }
    let (mut sm_seen, mut sm_urls) = (std::collections::HashSet::new(), 0usize);
    while let Some(sm) = sm_queue.pop() {
        if sm_seen.len() >= 50 || !sm_seen.insert(sm.clone()) || cp::host_of(&sm) != host {
            continue;
        }
        let Ok((bytes, _, _)) = read_source_bytes_typed(&sm, "20") else {
            continue;
        };
        let Some(bytes) = maybe_gunzip(bytes) else {
            eprintln!("webfold: sitemap {sm} expands to more than 64 MiB; skipped");
            continue;
        };
        let (pages, children) = cp::sitemap_locs(&String::from_utf8_lossy(&bytes));
        for c in children {
            sm_queue.push(c);
        }
        for p in pages {
            if cp::host_of(&p) == host && frontier.push(&p) {
                sm_urls += 1;
            }
        }
    }
    let (mut fetched, mut robots_skipped, mut dup_canonical, mut non_html) =
        (0usize, 0usize, 0usize, 0usize);
    let mut emitted = std::collections::HashSet::new();
    while let Some(url) = frontier.pop() {
        if fetched >= max {
            break;
        }
        let path_q = url
            .split_once("://")
            .map(|(_, r)| r.find('/').map_or("/", |i| &r[i..]))
            .unwrap_or("/");
        if !robots.allows(path_q) {
            robots_skipped += 1;
            continue;
        }
        let Ok((bytes, base, ctype)) = read_source_bytes_typed(&url, "20") else {
            continue;
        };
        fetched += 1;
        frontier.mark_seen(&base); // where the redirects ended is covered too
        let ct = ctype.as_deref().unwrap_or("").to_ascii_lowercase();
        let looks_html =
            ct.contains("html") || (ct.is_empty() && bytes.iter().take(512).any(|&b| b == b'<'));
        let looks_text = ct.starts_with("text/")
            || ct.contains("json")
            || ct.contains("xml")
            || ct.contains("rss")
            || ct.contains("atom");
        if looks_html {
            let html = webfold::charset::decode(ctype.as_deref(), &bytes).text;
            if html.is_empty() {
                continue;
            }
            let canon = cp::canonical_link(&html)
                .and_then(|c| cp::resolve(&base, &c))
                .unwrap_or_else(|| base.clone());
            let id = cp::normalize(&canon).unwrap_or_else(|| canon.clone());
            if !emitted.insert(id) {
                dup_canonical += 1;
                continue;
            }
            frontier.mark_seen(&canon);
            let blocks = to_blocks(&html, &base);
            for l in links(&blocks) {
                if cp::host_of(&l) == host {
                    frontier.push(&l);
                }
            }
            eprintln!(
                "  fetched {} ({}/{})",
                url,
                out.len() + 1,
                if max == usize::MAX { 0 } else { max }
            );
            out.push((url.clone(), html, base));
        } else if looks_text
            || bytes
                .iter()
                .take(256)
                .all(|&b| b == b'\n' || b == b'\t' || (0x20..0x7f).contains(&b))
        {
            non_html += 1;
            let text = String::from_utf8_lossy(&bytes);
            if text.contains("<urlset") || text.contains("<sitemapindex") {
                let (pages, children) = cp::sitemap_locs(&text);
                for u in pages.into_iter().chain(children) {
                    if cp::host_of(&u) == host {
                        frontier.push(&u);
                    }
                }
            } else {
                for u in cp::urls_in_text(&text, &base) {
                    if cp::host_of(&u) == host {
                        frontier.push(&u);
                    }
                }
            }
        }
    }
    eprintln!(
        "── crawl discovery: {fetched} fetched, {} emitted, {sm_urls} from sitemaps, {non_html} non-HTML bodies read for links, {dup_canonical} canonical duplicates not repeated, {robots_skipped} refused by robots.txt, {} not queued (shape budget {shape_cap}) ──",
        out.len(),
        frontier.refused_by_shape
    );
    out
}

/// `to_blocks` returns nothing for a source nested deeper than its bound (256 open elements), and says nothing. A page that
/// yields no blocks from a non-trivial source is checked against the bounded extraction, so the failure is attributed:
/// exit code 3 and a reason on stderr instead of an empty result with exit 0.
fn refuse_if_depth_exceeded(src: &str, html: &str, blocks_empty: bool) {
    if !blocks_empty || html.len() < 64 {
        return;
    }
    use webfold::html_extract::extraction_state::{
        extract_traced, ExtractionBounds, ExtractionRefusal,
    };
    if let Err(ExtractionRefusal::DepthExceeded { limit, .. }) =
        extract_traced(html, ExtractionBounds::for_source(html.len()))
    {
        eprintln!(
            "webfold: {src}: nothing extracted: the document is nested deeper than {limit} elements (a malformed or hostile page); refused rather than truncated"
        );
        std::process::exit(3);
    }
}
