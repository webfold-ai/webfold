// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Store, writer, Vary and revalidation tests. Policy unit tests live in
//! `policy.rs`. Tests marked "webfold" are new to this port.

use std::{fs, path::PathBuf};

use anyhow::Result;
use url::Url;

use super::metadata::{read_metadata_file, HTTP_CACHE_FORMAT_VERSION, META_FILE};
use super::path_safety::{safe_body_file_name, safe_entry_key};
use super::time::{unique_suffix, unix_now_ms};
use super::*;

fn temp_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "webfold-http-cache-test-{name}-{}",
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&root);
    root
}

fn test_metadata(
    url: &str,
    status: u16,
    headers: Vec<(String, Vec<u8>)>,
    stored_at_unix_ms: u64,
    expires_at_unix_ms: Option<u64>,
) -> HttpCacheEntryMetadata {
    HttpCacheEntryMetadata::new(
        url.to_owned(),
        url.to_owned(),
        status,
        headers,
        stored_at_unix_ms,
        expires_at_unix_ms,
        Vec::new(),
    )
}

fn load_test_entry(store: &HttpCacheStore, key: &str) -> Result<Option<HttpCachedEntry>> {
    let Some(entry) = store.load_reader(key)? else {
        return Ok(None);
    };
    entry.try_into_bytes(1024 * 1024)
}

#[test]
fn response_vary_header_names_merges_all_header_fields() {
    let headers: Vec<(String, Vec<u8>)> = vec![
        ("Vary".to_owned(), b"Accept-Encoding, User-Agent".to_vec()),
        (
            "vary".to_owned(),
            b"accept-encoding, Accept-Language".to_vec(),
        ),
    ];

    assert_eq!(
        response_vary_header_names(&headers),
        Some(vec![
            "accept-encoding".to_owned(),
            "user-agent".to_owned(),
            "accept-language".to_owned()
        ])
    );
}

#[test]
fn response_vary_header_names_rejects_wildcard() {
    let headers: Vec<(String, Vec<u8>)> = vec![("Vary".to_owned(), b"Accept-Encoding, *".to_vec())];

    assert_eq!(response_vary_header_names(&headers), None);
}

#[test]
fn vary_match_requires_the_stored_request_values() {
    let headers: Vec<(String, Vec<u8>)> = vec![(
        "Vary".to_owned(),
        b"Accept-Encoding, Accept-Language".to_vec(),
    )];
    let names = response_vary_header_names(&headers).expect("no wildcard");
    let stored_request = vec![
        ("accept-encoding".to_owned(), "gzip".to_owned()),
        ("Accept-Language".to_owned(), "en-US".to_owned()),
    ];
    let stored = vary_headers_for_request(&names, &stored_request);
    assert_eq!(stored.len(), 2);

    // Same values, unrelated extra request header: still a match.
    let same_plus_extra = vec![
        ("accept-encoding".to_owned(), "gzip".to_owned()),
        ("accept-language".to_owned(), "en-US".to_owned()),
        ("user-agent".to_owned(), "other".to_owned()),
    ];
    assert!(request_matches_vary(&stored, &same_plus_extra));

    // A different Accept-Encoding is a different variant.
    let different = vec![
        ("accept-encoding".to_owned(), "br".to_owned()),
        ("accept-language".to_owned(), "en-US".to_owned()),
    ];
    assert!(!request_matches_vary(&stored, &different));

    // A stored header the new request omits is a mismatch, not a wildcard.
    let omitted = vec![("accept-encoding".to_owned(), "gzip".to_owned())];
    assert!(!request_matches_vary(&stored, &omitted));
}

#[test]
fn vary_match_treats_absent_request_header_as_its_own_variant() {
    let names = vec!["x-experiment".to_owned()];
    let stored = vary_headers_for_request(&names, &[]);
    assert_eq!(stored[0].value, None);
    assert!(request_matches_vary(&stored, &[]));
    assert!(!request_matches_vary(
        &stored,
        &[("x-experiment".to_owned(), "b".to_owned())]
    ));
}

#[test]
fn streaming_writer_publishes_metadata_after_body() -> Result<()> {
    let root = temp_root("publish");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/cache");
    let headers = vec![
        ("cache-control".to_owned(), b"max-age=60".to_vec()),
        ("x-bytes".to_owned(), b"\xff\x80\xa0".to_vec()),
        ("x-bytes".to_owned(), b"\xc3\xbf".to_vec()),
        ("x-empty".to_owned(), Vec::new()),
    ];

    let mut writer = store.create_body_writer(&key)?;
    writer.write_all(b"hello ")?;
    writer.write_all(b"cache")?;
    writer.finish(test_metadata(
        "http://example.test/cache",
        200,
        headers.clone(),
        1,
        Some(2),
    ))?;

    let cached = load_test_entry(&store, &key)?.expect("entry should be readable");
    assert_eq!(cached.metadata.status, 200);
    assert_eq!(cached.metadata.headers, headers);
    assert_eq!(cached.body, b"hello cache");

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn cached_entry_reader_rejects_oversized_body_before_materialization() -> Result<()> {
    let root = temp_root("reader-limit");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/cache");

    store.store_body(
        &key,
        test_metadata("http://example.test/cache", 200, Vec::new(), 1, Some(2)),
        b"hello cache",
    )?;

    let entry = store
        .load_reader(&key)?
        .expect("entry should be readable as a stream");
    assert!(entry.try_into_bytes(4)?.is_none());

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn dropped_writer_leaves_no_readable_entry() -> Result<()> {
    let root = temp_root("drop");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/cache");
    let entry_dir = store.entry_dir(&key);

    {
        let mut writer = store.create_body_writer(&key)?;
        writer.write_all(b"partial")?;
    }

    assert!(load_test_entry(&store, &key)?.is_none());
    assert!(
        !entry_dir.exists(),
        "dropping an unpublished writer should remove its empty entry dir"
    );

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn writer_rejects_body_larger_than_store_limit_without_publishing() -> Result<()> {
    let root = temp_root("entry-limit");
    let store = HttpCacheStore::with_max_bytes(&root, Some(4));
    let key = HttpCacheStore::key_for_url("http://example.test/cache");
    let entry_dir = store.entry_dir(&key);

    let result = store.store_body(
        &key,
        test_metadata("http://example.test/cache", 200, Vec::new(), 1, Some(2)),
        b"too large",
    );

    assert!(result.is_err());
    assert!(load_test_entry(&store, &key)?.is_none());
    assert!(
        !entry_dir.exists(),
        "oversized unpublished body should be removed when the writer is dropped"
    );

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn metadata_is_not_visible_until_streaming_writer_finishes() -> Result<()> {
    let root = temp_root("metadata-last");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/cache");

    let mut writer = store.create_body_writer(&key)?;
    writer.write_all(b"partial")?;
    assert!(
        load_test_entry(&store, &key)?.is_none(),
        "unpublished body files without metadata must be ignored"
    );
    writer.finish(test_metadata(
        "http://example.test/cache",
        200,
        Vec::new(),
        1,
        Some(2),
    ))?;

    let cached = load_test_entry(&store, &key)?.expect("finished writer should publish metadata");
    assert_eq!(cached.body, b"partial");

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn replacing_entry_removes_old_completed_body_stream() -> Result<()> {
    let root = temp_root("replace");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/cache");

    store.store_body(
        &key,
        test_metadata("http://example.test/cache", 200, Vec::new(), 1, Some(2)),
        b"first",
    )?;
    store.store_body(
        &key,
        test_metadata("http://example.test/cache", 200, Vec::new(), 3, Some(4)),
        b"second",
    )?;

    let cached = load_test_entry(&store, &key)?.expect("entry should be readable");
    assert_eq!(cached.body, b"second");
    let body_files = fs::read_dir(root.join(format!("{key}.entry")))?
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("body."))
        .count();
    assert_eq!(body_files, 1);

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn refresh_loaded_entry_metadata_preserves_cached_body() -> Result<()> {
    let root = temp_root("refresh-metadata");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/cache");

    store.store_body(
        &key,
        test_metadata(
            "http://example.test/cache",
            200,
            vec![
                ("cache-control".to_owned(), b"max-age=0".to_vec()),
                ("etag".to_owned(), b"\"v1\"".to_vec()),
            ],
            1,
            Some(2),
        ),
        b"cached body",
    )?;

    let mut loaded = store.load_reader(&key)?.expect("entry should be readable");
    loaded.metadata.headers = vec![
        ("cache-control".to_owned(), b"max-age=60".to_vec()),
        ("etag".to_owned(), b"\"v1\"".to_vec()),
    ];
    loaded.metadata.stored_at_unix_ms = 3;
    loaded.metadata.last_used_at_unix_ms = 3;
    loaded.metadata.expires_at_unix_ms = Some(63);
    store.refresh_loaded_entry_metadata(&key, &loaded.metadata)?;

    let cached = load_test_entry(&store, &key)?.expect("entry should remain readable");
    assert_eq!(cached.body, b"cached body");
    assert_eq!(
        cached.metadata.headers,
        vec![
            ("cache-control".to_owned(), b"max-age=60".to_vec()),
            ("etag".to_owned(), b"\"v1\"".to_vec()),
        ]
    );
    assert_eq!(cached.metadata.expires_at_unix_ms, Some(63));

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn stale_entry_with_etag_produces_conditional_revalidation_headers() -> Result<()> {
    // webfold: end-to-end chain for a stale hit. The entry expired in the past,
    // so the policy says validate, and the stored ETag becomes If-None-Match.
    let root = temp_root("conditional");
    let store = HttpCacheStore::new(&root);
    let url = "https://example.test/article";
    let key = HttpCacheStore::key_for_url(url);
    let now = unix_now_ms();

    store.store_body(
        &key,
        test_metadata(
            url,
            200,
            vec![
                ("cache-control".to_owned(), b"max-age=60".to_vec()),
                ("etag".to_owned(), b"\"v1\"".to_vec()),
                (
                    "last-modified".to_owned(),
                    b"Wed, 21 Oct 2015 07:28:00 GMT".to_vec(),
                ),
            ],
            now - 120_000,
            Some(now - 60_000),
        ),
        b"<html>cached</html>",
    )?;

    let entry = store.load_reader(&key)?.expect("entry should be readable");
    assert!(
        cached_response_is_stale(entry.metadata.expires_at_unix_ms, false),
        "an entry whose expiry is in the past must not be reused without validation"
    );

    let conditional = validation_headers_from_headers(&entry.metadata.headers);
    assert_eq!(
        conditional,
        vec![
            ("If-None-Match".to_owned(), b"\"v1\"".to_vec()),
            (
                "If-Modified-Since".to_owned(),
                b"Wed, 21 Oct 2015 07:28:00 GMT".to_vec()
            ),
        ]
    );

    // The 304 path: the cached body survives and only the metadata is refreshed.
    let not_modified = vec![
        ("cache-control".to_owned(), b"max-age=60".to_vec()),
        ("etag".to_owned(), b"\"v1\"".to_vec()),
    ];
    let mut refreshed = entry.metadata.clone();
    refreshed.headers = merge_not_modified_headers(&entry.metadata.headers, &not_modified);
    refreshed.expires_at_unix_ms = Some(now + 60_000);
    store.refresh_loaded_entry_metadata(&key, &refreshed)?;

    let cached = load_test_entry(&store, &key)?.expect("entry should remain readable");
    assert_eq!(cached.body, b"<html>cached</html>");
    assert!(!cached_response_is_stale(
        cached.metadata.expires_at_unix_ms,
        false
    ));

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn entry_without_validators_has_no_conditional_headers() {
    let headers = vec![("cache-control".to_owned(), b"max-age=60".to_vec())];
    assert!(validation_headers_from_headers(&headers).is_empty());
}

#[test]
fn stats_and_entries_report_readable_cache_entries() -> Result<()> {
    let root = temp_root("stats");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/stats");
    store.store_body(
        &key,
        test_metadata("http://example.test/stats", 200, Vec::new(), 1, Some(2)),
        b"12345",
    )?;

    let entries = store.entries()?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].key, key);
    assert_eq!(entries[0].body_len, 5);
    let stats = store.stats()?;
    assert_eq!(stats.entry_count, 1);
    assert_eq!(stats.unreadable_entry_count, 0);
    assert_eq!(stats.readable_body_bytes, 5);

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn zero_length_body_is_a_complete_entry() -> Result<()> {
    let root = temp_root("zero");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/empty");
    store.store_body(
        &key,
        test_metadata("http://example.test/empty", 204, Vec::new(), 1, Some(2)),
        b"",
    )?;

    let cached = load_test_entry(&store, &key)?.expect("empty body should be readable");
    assert!(cached.body.is_empty());

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn corrupt_metadata_is_ignored_and_removed() -> Result<()> {
    let root = temp_root("corrupt");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/cache");
    let entry_dir = store.entry_dir(&key);
    fs::create_dir_all(&entry_dir)?;
    let meta_path = entry_dir.join(META_FILE);
    fs::write(&meta_path, b"{not json")?;

    assert!(load_test_entry(&store, &key)?.is_none());
    assert!(!meta_path.exists(), "corrupt metadata should be removed");

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn unsupported_metadata_version_is_ignored_and_removed() -> Result<()> {
    let root = temp_root("unsupported-version");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/cache");
    let entry_dir = store.entry_dir(&key);
    for version in [3, 99] {
        fs::create_dir_all(&entry_dir)?;
        let meta_path = entry_dir.join(META_FILE);
        fs::write(
            &meta_path,
            serde_json::to_vec(&serde_json::json!({
                "version": version,
                "request_url": "http://example.test/cache",
                "final_url": "http://example.test/cache",
                "status": 200,
                "headers": [],
                "stored_at_unix_ms": 1,
                "last_used_at_unix_ms": 1,
                "expires_at_unix_ms": 2,
                "vary_headers": [],
                "body_file": "body.unsupported.bin"
            }))?,
        )?;

        assert!(load_test_entry(&store, &key)?.is_none());
        assert!(
            !meta_path.exists(),
            "unsupported cache metadata version should be removed"
        );
    }

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn legacy_metadata_without_version_is_ignored_and_removed() -> Result<()> {
    let root = temp_root("missing-version");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/cache");
    let entry_dir = store.entry_dir(&key);
    fs::create_dir_all(&entry_dir)?;
    let meta_path = entry_dir.join(META_FILE);
    fs::write(
        &meta_path,
        serde_json::to_vec(&serde_json::json!({
            "request_url": "http://example.test/cache",
            "final_url": "http://example.test/cache",
            "status": 200,
            "headers": [],
            "stored_at_unix_ms": 1,
            "last_used_at_unix_ms": 1,
            "expires_at_unix_ms": 2,
            "vary_headers": [],
            "body_file": "body.legacy.bin"
        }))?,
    )?;

    assert!(load_test_entry(&store, &key)?.is_none());
    assert!(
        !meta_path.exists(),
        "legacy cache metadata without a typed version should be removed"
    );

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn path_traversal_in_body_file_metadata_is_rejected_and_removed() -> Result<()> {
    // webfold: `..` in the untrusted body_file field must not escape the entry directory.
    let root = temp_root("path-traversal");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/cache");
    let entry_dir = store.entry_dir(&key);
    fs::create_dir_all(&entry_dir)?;
    let meta_path = entry_dir.join(META_FILE);
    let metadata = HttpCacheEntryMetadata {
        version: HTTP_CACHE_FORMAT_VERSION,
        request_url: "http://example.test/cache".to_owned(),
        final_url: "http://example.test/cache".to_owned(),
        status: 200,
        status_text: None,
        headers: Vec::new(),
        stored_at_unix_ms: 1,
        last_used_at_unix_ms: 1,
        expires_at_unix_ms: Some(2),
        vary_headers: Vec::new(),
        body_file: "../outside.bin".to_owned(),
    };
    fs::write(&meta_path, serde_json::to_vec(&metadata)?)?;

    assert!(load_test_entry(&store, &key)?.is_none());
    assert!(
        !meta_path.exists(),
        "unsafe metadata should be removed instead of being retried"
    );
    assert!(!root.join("outside.bin").exists());

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn path_safety_rejects_parent_directory_components() {
    assert!(safe_body_file_name("body.123.bin"));
    assert!(!safe_body_file_name("../outside.bin"));
    assert!(!safe_body_file_name("body.parent/../outside.bin"));
    assert!(!safe_body_file_name("body.parent/inside.bin"));
    assert!(!safe_body_file_name("body.parent\\inside.bin"));
    assert!(!safe_body_file_name("/body.absolute.bin"));
    assert!(!safe_body_file_name("body.with-child.bin/extra"));
    assert!(!safe_body_file_name("body...bin/../../x.bin"));

    assert!(!safe_entry_key(".."));
    assert!(!safe_entry_key("../abc"));
    assert!(!safe_entry_key(""));
    assert!(safe_entry_key("00ff12ab"));
}

#[test]
fn public_cache_key_must_not_escape_root() -> Result<()> {
    let root = temp_root("unsafe-key");
    let store = HttpCacheStore::new(&root);
    let unsafe_keys = [
        "..",
        "../outside",
        "abc/def",
        "abc\\def",
        "/absolute",
        "ABCDEF",
    ];

    for key in unsafe_keys {
        assert!(!store.contains_entry_path(key));
        assert!(load_test_entry(&store, key)?.is_none());
        assert!(
            store.create_body_writer(key).is_err(),
            "unsafe public key `{key}` must not create a path"
        );
    }

    assert!(!root.join("outside.entry").exists());
    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn clear_removes_cache_entries_and_preserves_unrelated_root_files() -> Result<()> {
    let root = temp_root("clear");
    let store = HttpCacheStore::new(&root);
    let key = HttpCacheStore::key_for_url("http://example.test/cache");
    store.store_body(
        &key,
        test_metadata("http://example.test/cache", 200, Vec::new(), 1, Some(2)),
        b"body",
    )?;
    fs::write(root.join("keep.txt"), b"unrelated")?;

    store.clear()?;

    assert!(!store.entry_dir(&key).exists());
    assert!(root.join("keep.txt").exists());
    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn store_prunes_oldest_entries_when_quota_is_exceeded() -> Result<()> {
    let root = temp_root("quota");
    let store = HttpCacheStore::with_max_bytes(&root, Some(3_000));
    let first_key = HttpCacheStore::key_for_url("http://example.test/first");
    let second_key = HttpCacheStore::key_for_url("http://example.test/second");
    let third_key = HttpCacheStore::key_for_url("http://example.test/third");
    let body = vec![b'x'; 1024];

    store.store_body(
        &first_key,
        test_metadata("http://example.test/first", 200, Vec::new(), 1, Some(2)),
        &body,
    )?;
    store.store_body(
        &second_key,
        test_metadata("http://example.test/second", 200, Vec::new(), 2, Some(3)),
        &body,
    )?;
    store.store_body(
        &third_key,
        test_metadata("http://example.test/third", 200, Vec::new(), 3, Some(4)),
        &body,
    )?;

    assert!(
        load_test_entry(&store, &first_key)?.is_none(),
        "oldest entry should be evicted first"
    );
    assert!(load_test_entry(&store, &second_key)?.is_some());
    assert!(load_test_entry(&store, &third_key)?.is_some());

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn cache_hit_touches_last_used_for_eviction_order() -> Result<()> {
    let root = temp_root("touch");
    let store = HttpCacheStore::with_max_bytes(&root, Some(3_000));
    let first_key = HttpCacheStore::key_for_url("http://example.test/first");
    let second_key = HttpCacheStore::key_for_url("http://example.test/second");
    let third_key = HttpCacheStore::key_for_url("http://example.test/third");
    let body = vec![b'x'; 1024];

    store.store_body(
        &first_key,
        test_metadata("http://example.test/first", 200, Vec::new(), 1, Some(2)),
        &body,
    )?;
    store.store_body(
        &second_key,
        test_metadata("http://example.test/second", 200, Vec::new(), 2, Some(3)),
        &body,
    )?;
    // Using `first` makes it the most recently used, so `second` is evicted instead.
    let hit = store
        .load_reader(&first_key)?
        .expect("first should be readable");
    store.touch_loaded_entry(&first_key, &hit.metadata)?;
    drop(hit);
    let last_used = read_metadata_file(&store.entry_dir(&first_key).join(META_FILE))
        .map_err(|_| anyhow::anyhow!("metadata should be readable"))?
        .last_used_at_unix_ms;
    assert!(last_used >= 1);

    store.store_body(
        &third_key,
        test_metadata("http://example.test/third", 200, Vec::new(), 3, Some(4)),
        &body,
    )?;

    assert!(load_test_entry(&store, &first_key)?.is_some());
    assert!(load_test_entry(&store, &second_key)?.is_none());

    let _ = fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn remove_entries_for_origin_matches_request_and_final_urls() -> Result<()> {
    let root = temp_root("origin");
    let store = HttpCacheStore::new(&root);
    let kept_key = HttpCacheStore::key_for_url("https://other.test/kept");
    let removed_key = HttpCacheStore::key_for_url("https://example.test/removed");
    store.store_body(
        &kept_key,
        test_metadata("https://other.test/kept", 200, Vec::new(), 1, Some(2)),
        b"kept",
    )?;
    store.store_body(
        &removed_key,
        test_metadata("https://example.test/removed", 200, Vec::new(), 1, Some(2)),
        b"gone",
    )?;

    let origin = Url::parse("https://example.test/")?;
    assert_eq!(store.remove_entries_for_origin(&origin)?, 1);
    assert!(load_test_entry(&store, &removed_key)?.is_none());
    assert!(load_test_entry(&store, &kept_key)?.is_some());

    let _ = fs::remove_dir_all(root);
    Ok(())
}
