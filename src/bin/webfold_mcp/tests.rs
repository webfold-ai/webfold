use super::*;
use std::io::{Read, Write};

/// Serializes every test that mutates the process-wide `services()` registry (the
/// FlareSolverr fallback's service-discovery state). Without this, tests running on
/// different threads could register/clear each other's fake service mid-call and produce
/// flaky cross-talk — `services()` has no per-test namespacing, by design (it mirrors real
/// process-wide service management).
static REGISTRY_LOCK: Mutex<()> = Mutex::new(());

/// Consume whatever the client has sent so far, bounded by a short read timeout (every
/// payload in this test module is well under a kilobyte, sent in one write). Closing a
/// socket with unread bytes still sitting in its receive buffer makes Linux send RST instead
/// of FIN — the client then sees "connection reset by peer" even though the exchange
/// actually completed; draining first avoids that.
fn drain(stream: &mut std::net::TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let mut buf = [0u8; 4096];
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

/// A minimal blocking (non-tokio) HTTP/1.1 mock server: accepts exactly one connection,
/// drains its request, and replies with `status_line`/`content_type`/`body`. Blocking rather
/// than async so it can run from a plain `#[test]` alongside `flaresolverr_solve`'s own
/// `run_fetch` (which blocks on a separate static runtime — nesting two tokio runtimes on
/// one thread panics, so this mock deliberately never enters one). Returns the bare
/// `http://host:port` origin (no trailing slash).
fn spawn_mock_http(status_line: &str, content_type: &str, body: String) -> String {
    // Operator-side test configuration: the mock binds loopback, which the
    // untrusted-caller destination guard refuses by default. The loopback class is
    // authorised here, in process, by a Rust call — nothing a request carries, and
    // no CLI flag or environment variable, participates in that decision.
    webfold::fetch::hop_guard::set_destination_policy(
        webfold::fetch::hop_guard::DestinationPolicy { loopback: true },
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
    let addr = listener.local_addr().expect("mock listener addr");
    let status_line = status_line.to_string();
    let content_type = content_type.to_string();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        drain(&mut stream);
        let resp = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        let _ = stream.write_all(resp.as_bytes());
        let _ = stream.flush();
    });
    format!("http://{addr}")
}

/// Registers `endpoint` as a managed `kind: "flaresolverr"` service, matching what
/// `webfold_flaresolverr_start` would have produced — this is the "already managed" reuse
/// path `ensure_flaresolverr` checks first.
fn register_fake_flaresolverr(endpoint: &str) {
    let child = Command::new("sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn placeholder child for fake service entry");
    services().lock().unwrap().push(ManagedService {
        id: format!("test-flaresolverr-{}", child.id()),
        kind: "flaresolverr".to_string(),
        endpoint: endpoint.to_string(),
        child,
    });
}

fn clear_flaresolverr_services() {
    let mut guard = services().lock().unwrap();
    let mut i = 0;
    while i < guard.len() {
        if guard[i].kind == "flaresolverr" {
            let mut svc = guard.remove(i);
            let _ = svc.child.kill();
        } else {
            i += 1;
        }
    }
}

#[test]
fn has_challenge_markers_matches_known_interstitials() {
    assert!(has_challenge_markers("<title>Just a moment...</title>"));
    assert!(has_challenge_markers("served by ddos-guard protection"));
    assert!(has_challenge_markers(
        "<title>Attention Required! | Cloudflare</title>"
    ));
    assert!(!has_challenge_markers("<h1>Ordinary Article Title</h1>"));
}

#[test]
fn looks_like_challenge_response_requires_both_status_and_marker() {
    assert!(looks_like_challenge_response(
        403,
        "Attention Required! | Cloudflare"
    ));
    assert!(looks_like_challenge_response(503, "Just a moment..."));
    assert!(
        !looks_like_challenge_response(200, "Just a moment..."),
        "a 200 page isn't a bot-block even if it happens to contain the phrase"
    );
    assert!(
        !looks_like_challenge_response(403, "Forbidden: no access for you"),
        "a bare 403 without a recognized marker isn't a recognized challenge"
    );
}

#[test]
fn flaresolverr_solve_accepts_a_genuine_solution() {
    let _guard = REGISTRY_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    clear_flaresolverr_services();

    let solved_html = "<html><body><h1>Real content once the challenge was actually \
             solved, with enough alphabetic text to clear the confidence floor for this \
             fixture used only by this test.</h1></body></html>";
    let body = json!({
        "status": "ok",
        "message": "Challenge solved!",
        "solution": {
            "url": "http://example.test/",
            "status": 200,
            "headers": {},
            "response": solved_html,
            "cookies": [],
            "userAgent": "test-agent"
        },
        "startTimestamp": 0,
        "endTimestamp": 0,
        "version": "test"
    })
    .to_string();
    let origin = spawn_mock_http("200 OK", "application/json", body);
    register_fake_flaresolverr(&format!("{origin}/v1"));

    let result = flaresolverr_solve("http://example.test/", 5_000);
    clear_flaresolverr_services();

    let outcome = result
        .expect("solve should not error")
        .expect("a genuine 200 solution must be accepted");
    assert_eq!(outcome.status, 200);
    assert!(outcome.html.contains("Real content"));
    assert_eq!(outcome.final_url, "http://example.test/");
}

#[test]
fn flaresolverr_solve_rejects_when_solution_is_still_a_challenge_403() {
    let _guard = REGISTRY_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    clear_flaresolverr_services();

    // A service that gave up still answers "ok" at the wire-protocol level — the honesty
    // gate lives in inspecting `solution.status`/body, not the outer envelope.
    let body = json!({
        "status": "ok",
        "message": "Challenge solved!",
        "solution": {
            "url": "http://example.test/",
            "status": 403,
            "headers": {},
            "response": "<html><title>Attention Required! | Cloudflare</title></html>",
            "cookies": [],
            "userAgent": "test-agent"
        },
        "startTimestamp": 0,
        "endTimestamp": 0,
        "version": "test"
    })
    .to_string();
    let origin = spawn_mock_http("200 OK", "application/json", body);
    register_fake_flaresolverr(&format!("{origin}/v1"));

    let result = flaresolverr_solve("http://example.test/", 5_000);
    clear_flaresolverr_services();

    assert!(
        matches!(result, Ok(None)),
        "a 403 solution must be reported as unsolved, not fabricated as success: {result:?}"
    );
}

#[test]
fn flaresolverr_solve_rejects_a_200_that_still_carries_challenge_markers() {
    let _guard = REGISTRY_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    clear_flaresolverr_services();

    // Some Turnstile pages come back with a 200 status; the marker check is what catches
    // those when the status alone would look like success.
    let body = json!({
        "status": "ok",
        "message": "Challenge solved!",
        "solution": {
            "url": "http://example.test/",
            "status": 200,
            "headers": {},
            "response": "<html><title>Just a moment...</title></html>",
            "cookies": [],
            "userAgent": "test-agent"
        },
        "startTimestamp": 0,
        "endTimestamp": 0,
        "version": "test"
    })
    .to_string();
    let origin = spawn_mock_http("200 OK", "application/json", body);
    register_fake_flaresolverr(&format!("{origin}/v1"));

    let result = flaresolverr_solve("http://example.test/", 5_000);
    clear_flaresolverr_services();

    assert!(matches!(result, Ok(None)), "got {result:?}");
}

#[test]
fn flaresolverr_solve_errors_when_registered_service_is_unreachable() {
    let _guard = REGISTRY_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    clear_flaresolverr_services();

    // A registered endpoint short-circuits `ensure_flaresolverr`'s spawn/health-check path
    // (see its own doc comment), so this deliberately-unreachable loopback port surfaces a
    // transport error immediately instead of waiting out an 8s spawn timeout.
    register_fake_flaresolverr("http://127.0.0.1:1/v1");

    let result = flaresolverr_solve("http://example.test/", 2_000);
    clear_flaresolverr_services();

    assert!(
        result.is_err(),
        "an unreachable service must surface as an error, not a silent non-solve: {result:?}"
    );
}

#[test]
fn ordinary_200_fetch_never_touches_flaresolverr_and_stays_fast() {
    let _guard = REGISTRY_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    clear_flaresolverr_services();

    let html = format!(
        "<html><head><title>Ordinary Page</title></head><body><p>{}</p></body></html>",
        "This is an ordinary, unblocked page with plenty of real paragraph text so the \
             native fetch clears the confidence floor on the very first attempt. "
            .repeat(6)
    );
    let origin = spawn_mock_http("200 OK", "text/html", html);

    let url = format!("{origin}/");
    let args = json!({ "url": url, "timeout_seconds": 5, "retries": 0 });

    let started = std::time::Instant::now();
    let result = fetch_json_tool(&args).expect("ordinary fetch should succeed");
    let elapsed = started.elapsed();
    clear_flaresolverr_services();

    let parsed: Value = serde_json::from_str(&result).expect("valid JSON result");
    assert!(
        parsed
            .get("policy")
            .and_then(|p| p.get("flaresolverr"))
            .is_none(),
        "an ordinary 200 fetch must never reach the flaresolverr tier: {parsed}"
    );
    assert!(
        elapsed < Duration::from_secs(3),
        "ordinary fetch took {elapsed:?} — looks like it paid flaresolverr-tier latency \
             (spawn/health-check is bounded at 8s, well above this)"
    );
}

#[test]
fn challenge_response_triggers_flaresolverr_and_returns_solved_content() {
    let _guard = REGISTRY_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    clear_flaresolverr_services();

    // Origin: answers with a Cloudflare-shaped 403 interstitial.
    let block_html = "<html><head><title>Attention Required! | Cloudflare</title></head>\
             <body>blocked</body></html>";
    let origin = spawn_mock_http("403 Forbidden", "text/html", block_html.to_string());

    let solved_html = format!(
        "<html><body><p>{}</p></body></html>",
        "This is the real article content once flaresolverr actually solved the challenge \
             on behalf of the caller and returned the underlying page text in full. "
            .repeat(6)
    );
    let flare_body = json!({
        "status": "ok",
        "message": "Challenge solved!",
        "solution": {
            "url": format!("{origin}/"),
            "status": 200,
            "headers": {},
            "response": solved_html,
            "cookies": [],
            "userAgent": "test-agent"
        },
        "startTimestamp": 0,
        "endTimestamp": 0,
        "version": "test"
    })
    .to_string();
    let flare_origin = spawn_mock_http("200 OK", "application/json", flare_body);
    register_fake_flaresolverr(&format!("{flare_origin}/v1"));

    let url = format!("{origin}/");
    let args = json!({
        "url": url,
        "timeout_seconds": 5,
        "retries": 0,
        "fallback_headless": false
    });
    let result = fetch_json_tool(&args).expect("fetch_json_tool should not hard-error");
    clear_flaresolverr_services();

    let parsed: Value = serde_json::from_str(&result).expect("valid JSON result");
    assert_eq!(
        parsed["policy"]["flaresolverr"],
        json!("solved"),
        "{parsed}"
    );
    assert_eq!(parsed["status"], json!(200));
    assert!(parsed["markdown"]
        .as_str()
        .unwrap_or_default()
        .contains("real article content"));
}

#[test]
fn challenge_not_solved_does_not_claim_success() {
    let _guard = REGISTRY_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    clear_flaresolverr_services();

    let block_html = "<html><head><title>Attention Required! | Cloudflare</title></head>\
             <body>blocked</body></html>";
    let origin = spawn_mock_http("403 Forbidden", "text/html", block_html.to_string());

    // FlareSolverr itself still reports the challenge unsolved (403 solution).
    let flare_body = json!({
        "status": "ok",
        "message": "Challenge solved!",
        "solution": {
            "url": format!("{origin}/"),
            "status": 403,
            "headers": {},
            "response": block_html,
            "cookies": [],
            "userAgent": "test-agent"
        },
        "startTimestamp": 0,
        "endTimestamp": 0,
        "version": "test"
    })
    .to_string();
    let flare_origin = spawn_mock_http("200 OK", "application/json", flare_body);
    register_fake_flaresolverr(&format!("{flare_origin}/v1"));

    let url = format!("{origin}/");
    let args = json!({
        "url": url,
        "timeout_seconds": 5,
        "retries": 0,
        "fallback_headless": false
    });
    let result = fetch_json_tool(&args).expect("fetch_json_tool should not hard-error");
    clear_flaresolverr_services();

    let parsed: Value = serde_json::from_str(&result).expect("valid JSON result");
    assert_eq!(
        parsed["policy"]["flaresolverr"],
        json!("challenge_not_solved"),
        "{parsed}"
    );
    assert_ne!(
        parsed["status"],
        json!(200),
        "must not report success when flaresolverr's own solution is still a 403: {parsed}"
    );
}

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
    assert!(warc_path.extension().map(|e| e == "gz").unwrap_or(false));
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
