//! `webfold dataset-url` and `webfold dataset-extract`: the offline halves of dataset discovery.
//! The network halves (`dataset_crawl`, `dataset_search`) are MCP tools; see docs/DATASETS.md.

use crate::arg_val;
use webfold::dataset::{extract_datasets, google_dataset_search_url, PageCapture};

/// `webfold dataset-url QUERY...`: print the Google Dataset Search URL for a person to open.
/// Google Dataset Search has no API and its results must not be scraped or automated, so this
/// only builds the link. Nothing is fetched.
pub(crate) fn dataset_url_cmd(args: &[String]) {
    let query = args[2..].join(" ");
    if query.trim().is_empty() {
        eprintln!("usage: webfold dataset-url <query>\n  prints the Google Dataset Search URL to open in a browser (no API; webfold never fetches it)");
        std::process::exit(2);
    }
    println!("{}", google_dataset_search_url(&query));
}

/// `webfold dataset-extract FILE.html [--url PAGE_URL]`: print the schema.org Dataset records of a
/// saved page as JSON lines (catalog schema v1); the extraction report goes to stderr.
pub(crate) fn dataset_extract_cmd(args: &[String]) {
    let Some(path) = args.get(2).filter(|a| !a.starts_with("--")) else {
        eprintln!("usage: webfold dataset-extract <file.html> [--url <page-url>]");
        std::process::exit(2);
    };
    let html = match std::fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) => {
            eprintln!("dataset-extract: {path}: {e}");
            std::process::exit(1);
        }
    };
    let page = PageCapture {
        page_url: arg_val(args, "--url").unwrap_or_else(|| format!("file:{path}")),
        ..Default::default()
    };
    let x = extract_datasets(&html, &page);
    for r in &x.records {
        println!("{}", r.to_json());
    }
    eprintln!(
        "{} dataset(s); {} JSON-LD block(s), {} malformed; {} microdata item(s)",
        x.records.len(),
        x.report.jsonld_blocks,
        x.report.jsonld_malformed,
        x.report.microdata_items
    );
    for e in &x.report.errors {
        eprintln!("  {e}");
    }
}
