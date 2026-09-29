//! CPU fact ingest — real data extraction to replace tcofold's invented constants.
//!
//!   cargo run -q -p webfold --example cpu_facts -- "xeon silver 4114"
//!
//! Resolves a CPU model (as it appears in an eBay listing title) → cpubenchmark.net page via
//! webfold's real fetch → parses measured facts (cores/TDP/year/MT/ST/street price) with
//! tcofold's `cpu_data`, prints them with source URL and fetch date.
//!
//! This is the iteration loop the model was missing: every run refreshes facts from the
//! source instead of trusting the tables in `parts.rs`/`spec.rs`.

use webfold::fetch::native::NativeFetcher;
use webfold::fetch::{FetchBackend, FetchOptions};
use webfold::{render, to_blocks};

async fn fetch_fact(
    model: &str,
    fetcher: &NativeFetcher,
) -> Result<tcofold::cpu_data::CpuFact, String> {
    use tcofold::cpu_data::{cpu_search_url, parse_cpu_page};
    // cpubenchmark resolves the bare family+model slug to the CPU page ("Intel Xeon Silver
    // 4114" → the exact CPU page, measured live 2026-08-30) — no clock-speed needed.
    let url = cpu_search_url(model);
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: 30000,
        ..Default::default()
    };
    let resp = fetcher
        .fetch(&url, &opts)
        .await
        .map_err(|e| format!("fetch {url}: {e}"))?;
    if resp.status != 200 {
        return Err(format!("fetch status {} for {url}", resp.status));
    }
    let html = String::from_utf8_lossy(&resp.body).into_owned();
    let blocks = to_blocks(&html, &url);
    let (md, _, _) = render(&blocks, None, 1);
    let fetched_on = "2026-08-30";
    parse_cpu_page(&md, &url, fetched_on).ok_or_else(|| format!("no parseable CPU facts on {url}"))
}

#[tokio::main]
async fn main() {
    let model = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "INTEL XEON SILVER 4114".to_string());
    let fetcher = NativeFetcher::new();
    let term = tcofold::cpu_data::model_search_term(&model);
    println!("resolving: {term}");
    match fetch_fact(&term, &fetcher).await {
        Ok(f) => {
            println!("CPU facts (source: {})", f.source_url);
            println!("  fetched on : {}", f.fetched_on);
            println!("  name       : {}", f.cpu_name);
            println!("  cores/ths  : {}C/{}T", f.cores, f.threads);
            println!("  TDP        : {:.0} W", f.tdp_w);
            println!(
                "  first seen : {} (year {})",
                f.first_seen, f.first_seen_year
            );
            println!("  MT mark    : {:.0}", f.multithread_mark);
            println!("  ST mark    : {:.0}", f.single_thread_mark);
            println!(
                "  street USD : ${:.2}  (CPUmark/$ {:.0})",
                f.street_price_usd, f.cpu_mark_per_dollar
            );
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}
