//! `webfold bulk` against a loopback server: selection, saved/failed accounting, the manifest
//! and failure ledger, and resume.
#![cfg(feature = "native")]

#[path = "support/bulk_server.rs"]
mod bulk_server;

use std::sync::Arc;
use webfold::bulk::{resolve_urls, run, BulkOptions};
use webfold::fetch::hop_guard::{set_destination_policy, DestinationPolicy};
use webfold::fetch::FetchBackend;

fn backend() -> Arc<dyn FetchBackend> {
    set_destination_policy(DestinationPolicy { loopback: true });
    Arc::new(webfold::fetch::native::NativeFetcher::new().with_keep_alive(true))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sitemap_to_markdown_files_with_manifest_failures_and_resume() {
    let addr = bulk_server::spawn(bulk_server::Fixture {
        n: 120,
        fail_every: 20,
        empty_every: 25,
    })
    .await;
    let out = std::env::temp_dir().join(format!("webfold-bulk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let backend = backend();
    let options = BulkOptions {
        out: out.clone(),
        concurrency: 16,
        limit: 100,
        ..BulkOptions::default()
    };

    let urls = resolve_urls(&backend, &[format!("http://{addr}/sitemap.xml")], &options)
        .await
        .unwrap();
    assert_eq!(urls.len(), 100, "limit applies after the seeded shuffle");
    let again = resolve_urls(&backend, &[format!("http://{addr}/sitemap.xml")], &options)
        .await
        .unwrap();
    assert_eq!(urls, again, "the same seed selects the same pages");

    let summary = run(backend.clone(), urls.clone(), &options).await.unwrap();
    assert_eq!(summary.selected, 100);
    assert_eq!(summary.saved + summary.failed, 100);
    assert!(
        summary.failed > 0,
        "404 and empty pages are failures, not saves"
    );

    let failures = std::fs::read_to_string(out.join("failures.csv")).unwrap();
    assert!(failures.contains("http 404"), "{failures}");
    assert!(failures.contains("no content extracted"), "{failures}");
    let manifest = std::fs::read_to_string(out.join("manifest.csv")).unwrap();
    assert_eq!(manifest.lines().count() - 1, summary.saved);
    let first_saved = manifest
        .lines()
        .nth(1)
        .unwrap()
        .split(',')
        .nth(2)
        .unwrap()
        .to_owned();
    let markdown = std::fs::read_to_string(out.join(&first_saved)).unwrap();
    assert!(markdown.contains("Paragraph 0 of document"), "{markdown}");
    assert!(
        !markdown.contains("Navigation link"),
        "chrome must be dropped: {markdown}"
    );
    assert!(!markdown.contains("Legal and cookie notice"), "{markdown}");
    assert!(markdown.contains("| Name | Value |"), "{markdown}");

    // Resume: delete two saved files; only those are fetched again.
    let removed: Vec<String> = manifest
        .lines()
        .skip(1)
        .take(2)
        .map(|l| l.split(',').nth(2).unwrap().to_owned())
        .collect();
    for name in &removed {
        std::fs::remove_file(out.join(name)).unwrap();
    }
    let resume = BulkOptions {
        resume: true,
        ..options.clone()
    };
    let second = run(backend, urls, &resume).await.unwrap();
    assert_eq!(second.saved, 2, "only the deleted pages are fetched again");
    assert_eq!(second.resumed, summary.saved - 2);
    for name in &removed {
        assert!(out.join(name).exists());
    }
    let _ = std::fs::remove_dir_all(&out);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn robots_txt_is_honoured_by_default() {
    let addr = bulk_server::spawn(bulk_server::Fixture {
        n: 8,
        fail_every: 0,
        empty_every: 0,
    })
    .await;
    let out = std::env::temp_dir().join(format!("webfold-bulk-robots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let backend = backend();
    let options = BulkOptions {
        out: out.clone(),
        concurrency: 4,
        shuffle_seed: None,
        ..BulkOptions::default()
    };
    let urls = resolve_urls(&backend, &[format!("http://{addr}/sitemap.xml")], &options)
        .await
        .unwrap();
    let summary = run(backend, urls, &options).await.unwrap();
    assert_eq!(summary.saved, 7, "page 3 is disallowed");
    let failures = std::fs::read_to_string(out.join("failures.csv")).unwrap();
    assert!(failures.contains("blocked by robots.txt"), "{failures}");
    let _ = std::fs::remove_dir_all(&out);
}
