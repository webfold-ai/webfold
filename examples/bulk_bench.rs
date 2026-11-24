//! Local throughput check for `webfold::bulk`: N synthetic documentation pages (about 10 KB
//! each) from a loopback server, no network. Prints one JSON line.
//!
//! `cargo run --release --example bulk_bench -- [pages=7000] [concurrency=96]`
//!
//! This measures webfold's side only (connection reuse, extraction, file writes) over
//! loopback. It says nothing about a real site's latency, rate limits or robots rules.

#[path = "../tests/support/bulk_server.rs"]
mod bulk_server;

use std::sync::Arc;
use webfold::bulk::{resolve_urls, run, BulkOptions};
use webfold::fetch::hop_guard::{set_destination_policy, DestinationPolicy};
use webfold::fetch::FetchBackend;

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let pages: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(7000);
    let concurrency: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(96);
    let addr = bulk_server::spawn(bulk_server::Fixture {
        n: pages,
        fail_every: 0,
        empty_every: 0,
    })
    .await;
    set_destination_policy(DestinationPolicy { loopback: true });
    let backend: Arc<dyn FetchBackend> =
        Arc::new(webfold::fetch::native::NativeFetcher::new().with_keep_alive(true));
    let out = std::env::temp_dir().join("webfold-bulk-bench");
    let _ = std::fs::remove_dir_all(&out);
    let options = BulkOptions {
        out: out.clone(),
        concurrency,
        limit: pages,
        ..BulkOptions::default()
    };
    let urls = resolve_urls(&backend, &[format!("http://{addr}/sitemap.xml")], &options)
        .await
        .expect("sitemap");
    let summary = run(backend, urls, &options).await.expect("bulk");
    println!(
        "{}",
        serde_json::json!({
            "pages": pages,
            "concurrency": concurrency,
            "saved": summary.saved,
            "failed": summary.failed,
            "elapsed_ms": summary.elapsed_ms,
            "pages_per_second": summary.pages_per_second(),
            "html_mb": summary.html_bytes as f64 / 1e6,
            "markdown_mb": summary.markdown_bytes as f64 / 1e6,
        })
    );
    let _ = std::fs::remove_dir_all(&out);
}
