//! webfold_capture — write a WARC from MCP, mirroring the CLI's
//! `webfold capture`.
//!
//! Split out of `webfold_mcp.rs` into its own file because that binary is
//! already over the repository's file-length ceiling (see `exempt.txt`); this
//! code must not make that debt worse.
//!
//! # Path authority
//!
//! A capture ALWAYS lands inside one configured archive root —
//! `$WEBFOLD_ARCHIVE_DIR`, else `<work_dir>/archive`. The caller supplies at
//! most ONE path segment (the `collection`, recorded as `isPartOf`); a segment
//! that is absolute, `.`/`..`, contains a separator or a NUL is refused before
//! any filesystem call, and the filename itself is a digest of the URL rather
//! than the URL, so a hostile URL cannot steer the write.

use super::{
    json, opt_str, opt_u64, pack_value, required, run_fetch, work_dir, FetchBackend, FetchOptions,
    Value,
};

// ─────────────────────────────────────────────────────────────────────────────
// webfold_capture — write a WARC from MCP, mirroring `webfold capture`.
// ─────────────────────────────────────────────────────────────────────────────

/// Root the capture tool writes into: `$WEBFOLD_ARCHIVE_DIR` if set, else
/// `<work_dir>/archive`. Every capture lands under this root; a caller-supplied
/// path is NEVER honoured.
pub(crate) fn archive_dir() -> std::path::PathBuf {
    match std::env::var("WEBFOLD_ARCHIVE_DIR") {
        Ok(dir) if !dir.trim().is_empty() => std::path::PathBuf::from(dir),
        _ => std::path::PathBuf::from(work_dir("archive")),
    }
}

/// The capture tool's entry point: arguments in, citation JSON out.
pub(crate) fn capture_tool(args: &Value) -> Result<String, String> {
    let url = required(args, "url")?.to_string();
    let timeout = opt_u64(args, "timeout_seconds").unwrap_or(60);
    let tlp = opt_str(args, "tlp").map(str::to_string);
    let retention = opt_u64(args, "retention_days").map(|n| n as u32);
    let collection = opt_str(args, "collection").map(str::to_string);
    let root = archive_dir();
    let out = capture_to_warc(
        &root,
        &url,
        &CaptureOptions {
            collection: collection.as_deref(),
            tlp,
            retention_days: retention,
        },
        fetch_live(timeout),
    )
    .map_err(|e| format!("capture failed: {e}"))?;
    Ok(pack_value("webfold_capture", &out))
}

/// The production fetcher: a real request through the native backend, bounded
/// by `timeout_seconds`. Split from [`capture_to_warc`] so the handler logic is
/// testable with a fixture fetch and zero network.
pub(crate) fn fetch_live(
    timeout: u64,
) -> impl FnOnce(&str, &FetchOptions) -> Result<webfold::fetch::FetchResponse, String> {
    move |url: &str, opts: &FetchOptions| {
        let opts = FetchOptions {
            timeout_ms: opts.timeout_ms.min(timeout.saturating_mul(1000)),
            ..opts.clone()
        };
        run_fetch(async {
            let fetcher = webfold::fetch::native::NativeFetcher::new();
            fetcher.fetch(url, &opts).await.map_err(|e: String| e)
        })
    }
}

/// Reject anything that is not a single, safe path segment, then return
/// `root/<segment>`. This is the whole path-safety story for the tool: the
/// caller supplies at most ONE segment name, never a path, and a segment that
/// is absolute, `.`/`..`, or carries a separator or a NUL is refused outright.
fn archive_segment(root: &std::path::Path, segment: &str) -> Result<std::path::PathBuf, String> {
    if segment.is_empty()
        || segment == "."
        || segment == ".."
        || segment.contains('/')
        || segment.contains('\\')
        || segment.contains('\0')
        || segment.starts_with('-')
    {
        return Err(format!(
            "collection must be a single path segment (no separators, no `..`); got {segment:?}"
        ));
    }
    Ok(root.join(segment))
}

/// Filename for one capture: `<UTC timestamp>-<sanitized host+path hash>.warc.gz`
/// plus the `isPartOf` collection segment. The URL never becomes a path
/// component verbatim — only a hex digest of it — so a hostile URL cannot steer
/// the write.
fn archive_file_path(
    root: &std::path::Path,
    collection: Option<&str>,
    url: &str,
    fetched_at: chrono::DateTime<chrono::Utc>,
) -> Result<std::path::PathBuf, String> {
    let dir = match collection {
        Some(name) => archive_segment(root, name)?,
        None => root.to_path_buf(),
    };
    let digest = webfold::warc::payload_digest(url.as_bytes());
    let slug = digest.trim_start_matches("sha256:");
    let name = format!(
        "{}-{}.warc.gz",
        fetched_at.format("%Y%m%dT%H%M%SZ"),
        &slug[..16.min(slug.len())]
    );
    Ok(dir.join(name))
}

/// `path` when nothing is there, else the first of `<stem>-1.warc.gz`, `<stem>-2.warc.gz`, ... that is free (a WARC is never overwritten).
fn unused_path(path: std::path::PathBuf) -> std::path::PathBuf {
    if !path.exists() {
        return path;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = name.strip_suffix(".warc.gz").unwrap_or(&name).to_string();
    let mut n = 1_u64;
    loop {
        let candidate = path.with_file_name(format!("{stem}-{n}.warc.gz"));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

/// Caller-controlled capture settings. `collection` names the archive
/// subdirectory (`isPartOf` in the warcinfo record); the rest are the same
/// layered-policy fields the CLI's `--tlp` / `--retention-days` set.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct CaptureOptions<'a> {
    pub(crate) collection: Option<&'a str>,
    pub(crate) tlp: Option<String>,
    pub(crate) retention_days: Option<u32>,
}

/// Fetch one URL through `fetch` and write it as a WARC under `root`.
///
/// Returns the citation identity as JSON — `url`, `final_url`, `status`,
/// `fetched_at`, `warc_file`, `record_id`, `offset`, `length`,
/// `payload_digest`, `content_sha`. These exact field names are what a
/// citation later points at (record id + byte range + digests), so they are
/// part of this tool's contract, not incidental output.
pub(crate) fn capture_to_warc<F>(
    root: &std::path::Path,
    url: &str,
    options: &CaptureOptions<'_>,
    fetch: F,
) -> Result<Value, String>
where
    F: FnOnce(&str, &FetchOptions) -> Result<webfold::fetch::FetchResponse, String>,
{
    use webfold::warc::{WarcMeta, WarcRecord, WarcWriter};
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!("webfold_capture needs an http(s) URL; got {url:?}"));
    }
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: 60_000,
        ..Default::default()
    };
    let response = fetch(url, &opts)?;
    let fetched_at = chrono::Utc::now();

    // The name is a timestamp (to the second) and a hash of the URL: capturing one URL twice in a second would name the same file and
    // `WarcWriter::new_gz` would truncate it, destroying the earlier record and every citation (offset, length, record id) that points at it.
    let path = unused_path(archive_file_path(
        root,
        options.collection,
        url,
        fetched_at,
    )?);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create archive dir {}: {e}", parent.display()))?;
    }
    let mut meta = WarcMeta::new();
    meta.fetched_at = fetched_at;
    meta.fetch_backend = "NativeFetcher";
    meta.is_part_of = options.collection.map(str::to_string);
    meta.tlp.clone_from(&options.tlp);
    meta.retention_days = options.retention_days;
    let rec = WarcRecord {
        response: &response,
        target_uri: url,
        meta: &meta,
    };
    let mut writer =
        WarcWriter::new_gz(&path).map_err(|e| format!("open {} for write: {e}", path.display()))?;
    let placement = writer
        .write_response(&rec)
        .map_err(|e| format!("write record: {e}"))?;
    let summary = writer
        .finish_with_trailer()
        .map_err(|e| format!("finish WARC: {e}"))?;

    Ok(json!({
        "url": url,
        "final_url": url,
        "status": response.status,
        "fetched_at": fetched_at.to_rfc3339(),
        "warc_file": summary.warc_path.display().to_string(),
        "record_id": placement.record_id,
        "offset": placement.offset,
        "length": placement.length,
        "payload_digest": placement.payload_digest,
        "content_sha": placement.content_sha,
        "cdx_file": summary.cdx_path.display().to_string(),
        "index_file": summary.idx_path.display().to_string(),
        "records_written": summary.records_written,
    }))
}

#[cfg(test)]
mod tests {
    use super::capture_to_warc;
    use super::unused_path;

    #[test]
    fn an_existing_archive_file_is_never_reused_for_a_new_capture() {
        let dir = std::env::temp_dir().join(format!("webfold-unused-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = dir.join("20261113T123257Z-ABCDEF.warc.gz");
        assert_eq!(unused_path(first.clone()), first, "a free name is kept");
        std::fs::write(&first, b"earlier record").unwrap();
        let second = unused_path(first.clone());
        assert_ne!(second, first);
        assert_eq!(
            second.file_name().unwrap(),
            "20261113T123257Z-ABCDEF-1.warc.gz"
        );
        std::fs::write(&second, b"x").unwrap();
        assert_eq!(
            unused_path(first).file_name().unwrap(),
            "20261113T123257Z-ABCDEF-2.warc.gz"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
    use super::CaptureOptions;
    use crate::{call_tool, tools, FetchOptions, Value};
    use serde_json::json;

    // ── webfold_capture: handler logic with a fixture fetch, zero network ──

    /// A capture fixture fetch: returns a canned `FetchResponse` and records
    /// the URL it was asked for, so a test can assert the handler passed the
    /// caller's URL through untouched.
    fn fixture_fetch(
        status: u16,
        content_type: &'static str,
        body: &'static str,
    ) -> impl FnOnce(&str, &FetchOptions) -> Result<webfold::fetch::FetchResponse, String> {
        move |url: &str, _opts: &FetchOptions| {
            let mut headers = vec![("content-type".to_string(), content_type.to_string())];
            if !url.starts_with("http") {
                headers.push(("x-webfold-bad-url".to_string(), "1".to_string()));
            }
            Ok(webfold::fetch::FetchResponse {
                status,
                headers,
                body: body.as_bytes().to_vec(),
            })
        }
    }

    fn capture_root(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("webfold-mcp-capture-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The whole handler contract, offline: a capture writes a real WARC under
    /// the configured archive root and returns the citation identity, and the
    /// returned `record_id` / `offset` / `length` really do address the record
    /// on disk (seek + decode one gzip member, compare the payload digest).
    #[test]
    fn capture_writes_a_warc_and_returns_a_resolvable_citation() {
        let root = capture_root("citation");
        let url = "https://example.com/article?utm=1";
        let out = capture_to_warc(
            &root,
            url,
            &CaptureOptions::default(),
            fixture_fetch(
                200,
                "text/html; charset=utf-8",
                "<html><body>captured</body></html>",
            ),
        )
        .expect("capture");

        for field in [
            "url",
            "final_url",
            "status",
            "fetched_at",
            "warc_file",
            "record_id",
            "offset",
            "length",
            "payload_digest",
            "content_sha",
        ] {
            assert!(
                out.get(field).is_some(),
                "citation JSON must carry `{field}`: {out}"
            );
        }
        assert_eq!(out["url"], json!(url));
        assert_eq!(out["final_url"], json!(url));
        assert_eq!(out["status"], json!(200));

        let warc_file = out["warc_file"].as_str().expect("warc_file");
        // The path is inside the configured archive root — never elsewhere.
        let warc_path = std::path::Path::new(warc_file);
        assert!(
            warc_path.starts_with(&root),
            "capture must land under the archive root {root:?}, got {warc_file:?}"
        );
        assert!(warc_path.extension().is_some_and(|e| e == "gz"));
        assert!(warc_path.exists(), "{warc_file} must exist");

        // The returned identity really addresses the record: seek to the
        // recorded offset, decode exactly one gzip member, verify digests.
        let offset = out["offset"].as_u64().expect("offset");
        let length = out["length"].as_u64().expect("length");
        assert!(offset > 0, "the warcinfo record precedes the response");
        let record = webfold::warc::read_record_at(warc_path, offset, length).expect("seek+decode");
        assert_eq!(record.warc_type, "response");
        assert_eq!(record.target_uri, url);
        assert_eq!(
            webfold::warc::random::record_id_of(&record),
            Some(out["record_id"].as_str().expect("record_id")),
            "the returned record id must be the id of the record at that offset"
        );
        assert_eq!(record.body, b"<html><body>captured</body></html>");
        assert_eq!(
            webfold::warc::verify_payload_digest(&record.headers, &record.body)
                .expect("payload digest verifies"),
            (),
            "the record on disk verifies its own digest"
        );
        assert_eq!(
            out["payload_digest"].as_str(),
            Some(webfold::warc::payload_digest(&record.body).as_str()),
            "the returned payload_digest must be the record's"
        );
        let content_sha = out["content_sha"].as_str().expect("content_sha");
        assert_eq!(
            record
                .headers
                .iter()
                .find(|(k, _)| k == "Webfold-Body-SHA256-B64")
                .map(|(_, v)| v.as_str()),
            Some(content_sha),
            "content_sha is the legacy Webfold-Body-SHA256-B64 value"
        );
        // And the CDX sidecar agrees with what was returned.
        let cdx = webfold::warc::index::read_cdx(std::path::Path::new(
            out["cdx_file"].as_str().expect("cdx_file"),
        ))
        .expect("cdx");
        assert_eq!(cdx.len(), 1);
        assert_eq!(cdx[0].offset, offset);
        assert_eq!(cdx[0].length, length);
        assert_eq!(cdx[0].url, url);
    }

    /// TLP / retention / collection reach the WARC as the CLI's flags do.
    #[test]
    fn capture_records_policy_metadata_and_the_is_part_of_collection() {
        let root = capture_root("policy");
        let out = capture_to_warc(
            &root,
            "https://example.com/private",
            &CaptureOptions {
                collection: Some("case-42"),
                tlp: Some("AMBER".to_string()),
                retention_days: Some(30),
            },
            fixture_fetch(200, "text/html", "secret"),
        )
        .expect("capture");
        let warc_path = std::path::PathBuf::from(out["warc_file"].as_str().unwrap());
        assert_eq!(warc_path.parent().unwrap(), root.join("case-42"));

        let bytes = std::fs::read(&warc_path).unwrap();
        let mut decoded = Vec::new();
        {
            use std::io::Read as _;
            flate2::read::MultiGzDecoder::new(&bytes[..])
                .read_to_end(&mut decoded)
                .unwrap();
        }
        let records = webfold::warc::read_all(&decoded[..]).expect("read_all");
        let types: Vec<&str> = records.iter().map(|r| r.warc_type.as_str()).collect();
        assert_eq!(types, vec!["warcinfo", "request", "response", "metadata"]);
        let header = |r: &webfold::warc::ReadRecord, name: &str| {
            r.headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.clone())
        };
        assert_eq!(header(&records[0], "isPartOf").as_deref(), Some("case-42"));
        assert_eq!(header(&records[2], "Webfold-TLP").as_deref(), Some("AMBER"));
        assert_eq!(
            header(&records[2], "Webfold-Retention-Days").as_deref(),
            Some("30")
        );
        let metadata = String::from_utf8(records[3].body.clone()).unwrap();
        assert!(metadata.contains("status: 200"), "{metadata}");
    }

    /// Path safety: a caller-supplied `collection` is ONE segment or nothing.
    /// Traversal, separators, absolute paths and NULs are refused before any
    /// filesystem call — a mutant that drops the guard turns this RED.
    #[test]
    fn capture_refuses_path_traversal_in_the_collection_name() {
        let root = capture_root("traversal");
        for hostile in [
            "../escape",
            "..",
            ".",
            "a/b",
            "a\\b",
            "/etc",
            "with\0nul",
            "",
        ] {
            let attempt = capture_to_warc(
                &root,
                "https://example.com/x",
                &CaptureOptions {
                    collection: Some(hostile),
                    ..Default::default()
                },
                fixture_fetch(200, "text/html", "x"),
            );
            assert!(
                attempt.is_err(),
                "collection {hostile:?} must be refused, got {:?}",
                attempt.map(|v| v["warc_file"].to_string())
            );
        }
        // A hostile URL cannot steer the filename either: the name is a digest
        // of the URL, not the URL.
        let out = capture_to_warc(
            &root,
            "https://example.com/../../etc/passwd",
            &CaptureOptions::default(),
            fixture_fetch(200, "text/html", "x"),
        )
        .expect("capture");
        let name = std::path::Path::new(out["warc_file"].as_str().unwrap())
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(
            !name.contains("..") && !name.contains("passwd"),
            "filename must be digest-derived, got {name}"
        );
        assert!(std::path::Path::new(out["warc_file"].as_str().unwrap()).starts_with(&root));
    }

    /// Non-http URLs are refused before any fetch or write.
    #[test]
    fn capture_refuses_non_http_urls_without_calling_the_fetch() {
        let root = capture_root("scheme");
        let result = capture_to_warc(
            &root,
            "file:///etc/passwd",
            &CaptureOptions::default(),
            |_url: &str, _opts: &FetchOptions| {
                panic!("the fetcher must not run for a non-http URL");
            },
        );
        assert!(result.is_err());
        assert!(std::fs::read_dir(&root).unwrap().next().is_none());
    }

    /// A fetch failure surfaces as a tool error and writes nothing.
    #[test]
    fn capture_reports_fetch_failures_without_writing_a_warc() {
        let root = capture_root("fetchfail");
        let err = capture_to_warc(
            &root,
            "https://example.com/gone",
            &CaptureOptions::default(),
            |_url: &str, _opts: &FetchOptions| Err("connection refused".to_string()),
        )
        .expect_err("fetch failure must surface");
        assert!(err.contains("connection refused"), "{err}");
        assert!(
            std::fs::read_dir(&root).unwrap().next().is_none(),
            "a failed fetch must not leave a WARC behind"
        );
    }

    /// The tool is discoverable: it is listed with its schema and dispatched.
    #[test]
    fn webfold_capture_is_advertised_and_dispatched() {
        let listed = tools();
        let names: Vec<&str> = listed
            .as_array()
            .expect("tools is an array")
            .iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str))
            .collect();
        assert!(
            names.contains(&"webfold_capture"),
            "tools/list must expose it"
        );
        let entry = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t.get("name").and_then(Value::as_str) == Some("webfold_capture"))
            .unwrap();
        assert_eq!(entry["inputSchema"]["required"], json!(["url"]));

        // Dispatch reaches the handler: a non-http URL fails inside the handler,
        // not with "unknown tool".
        let err = call_tool("webfold_capture", &json!({ "url": "file:///etc/passwd" }))
            .expect_err("file:// must be refused");
        assert!(err.contains("http"), "{err}");
    }
}
