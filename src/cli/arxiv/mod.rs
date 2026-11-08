//! `webfold arxiv search <query...>`, `webfold arxiv get <id>` and `webfold arxiv bibtex <id...>`: arXiv
//! through the native client in `src/arxiv/`. JSON on stdout (BibTeX text for `bibtex`); errors on
//! stderr with exit status 1, usage with 2.

use std::sync::Arc;
use std::time::Duration;

use webfold::arxiv::content::{PrepOptions, DEFAULT_CHUNK_CHARS, DEFAULT_CHUNK_OVERLAP};
use webfold::arxiv::query::{SearchSpec, SortBy};
use webfold::arxiv::{ArxivClient, ClientConfig};
use webfold::fetch::native::NativeFetcher;

use crate::{arg_present, arg_usize, arg_val};

const USAGE: &str = "usage:
  webfold arxiv search <query...> [--n N] [--from YYYY-MM-DD] [--to YYYY-MM-DD] [--cat CAT]... [--sort relevance|date] [--delay-ms MS]
  webfold arxiv get <id> [--chunk-chars N] [--overlap N] [--no-prune] [--delay-ms MS]
  webfold arxiv bibtex <id>... [--delay-ms MS]

<id> is an arXiv id, with or without a version (2301.12345, 2301.12345v2, hep-th/9901001v3), or an
arxiv.org abs/pdf/html URL. `get` reads the HTML version and falls back to the PDF, for any version.";

/// Flags that take a value. Their values are skipped when collecting positional words.
const VALUE_FLAGS: &[&str] = &[
    "--n",
    "--from",
    "--to",
    "--cat",
    "--sort",
    "--delay-ms",
    "--chunk-chars",
    "--overlap",
];
const BOOL_FLAGS: &[&str] = &["--no-prune"];

pub(crate) fn arxiv_cmd(args: &[String]) {
    match args.get(2).map(String::as_str) {
        Some("search") => search_cmd(args),
        Some("get") => get_cmd(args),
        Some("bibtex") => bibtex_cmd(args),
        _ => die_usage(),
    }
}

fn die_usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2)
}

fn die<E: std::fmt::Display>(e: E) -> ! {
    eprintln!("arxiv: {e}");
    std::process::exit(1)
}

/// Positional words after `webfold arxiv <sub>`. Unknown flags are a usage error.
fn positionals(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip_value = false;
    for a in args.iter().skip(3) {
        if skip_value {
            skip_value = false;
        } else if VALUE_FLAGS.contains(&a.as_str()) {
            skip_value = true;
        } else if BOOL_FLAGS.contains(&a.as_str()) {
            // flag without a value
        } else if a.starts_with("--") {
            eprintln!("arxiv: unknown flag {a}");
            die_usage();
        } else {
            out.push(a.clone());
        }
    }
    out
}

/// Every value given to a repeatable flag, in order.
fn flag_values(args: &[String], flag: &str) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == flag)
        .map(|w| w[1].clone())
        .collect()
}

fn client(args: &[String]) -> ArxivClient<NativeFetcher> {
    let mut cfg = ClientConfig::default();
    if let Some(ms) = arg_usize(args, "--delay-ms") {
        cfg.min_interval = Duration::from_millis(u64::try_from(ms).unwrap_or(u64::MAX));
    }
    ArxivClient::new(Arc::new(NativeFetcher::new()), cfg)
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|e| die(format!("cannot start runtime: {e}")))
}

fn print_json<T: serde::Serialize>(v: &T) {
    match serde_json::to_string(v) {
        Ok(s) => println!("{s}"),
        Err(e) => die(e),
    }
}

fn search_cmd(args: &[String]) {
    let words = positionals(args);
    if words.is_empty() {
        die_usage();
    }
    let mut spec = SearchSpec::new(words.join(" "));
    spec.max_results = u32::try_from(arg_usize(args, "--n").unwrap_or(10)).unwrap_or(u32::MAX);
    spec.date_from = arg_val(args, "--from");
    spec.date_to = arg_val(args, "--to");
    spec.categories = flag_values(args, "--cat");
    spec.sort = match arg_val(args, "--sort") {
        Some(s) => SortBy::parse(&s).unwrap_or_else(|e| die(e)),
        None => SortBy::Relevance,
    };
    let client = client(args);
    match runtime().block_on(client.search(&spec)) {
        Ok(page) => print_json(&serde_json::json!({
            "total_results": page.total_results,
            "start_index": page.start_index,
            "skipped_entries": page.skipped_entries,
            "papers": page.papers,
        })),
        Err(e) => die(e),
    }
}

fn get_cmd(args: &[String]) {
    let words = positionals(args);
    let Some(raw) = words.first() else {
        die_usage();
    };
    let opts = PrepOptions {
        prune_references: !arg_present(args, "--no-prune"),
        chunk_chars: arg_usize(args, "--chunk-chars").unwrap_or(DEFAULT_CHUNK_CHARS),
        chunk_overlap: arg_usize(args, "--overlap").unwrap_or(DEFAULT_CHUNK_OVERLAP),
    };
    let client = client(args);
    match runtime().block_on(client.retrieve(raw, opts)) {
        Ok(prepared) => print_json(&prepared),
        Err(e) => die(e),
    }
}

fn bibtex_cmd(args: &[String]) {
    let words = positionals(args);
    if words.is_empty() {
        die_usage();
    }
    let client = client(args);
    match runtime().block_on(client.bibtex(&words)) {
        Ok(entries) => println!("{}", entries.join("\n\n")),
        Err(e) => die(e),
    }
}
