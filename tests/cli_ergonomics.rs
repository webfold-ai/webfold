//! Developer-ergonomics pass on the `webfold` CLI: every wired subcommand is reachable from
//! `--help`, missing-arg failures print a usage line instead of panicking, `doctor` is a cheap
//! diagnostic, and `scrape --json` is safe to pipe into `jq`. Drives the real compiled binary
//! (same pattern as tests/sink_cli.rs) against local fixtures only — no network access.

use std::process::Command;

fn webfold() -> Command {
    Command::new(env!("CARGO_BIN_EXE_webfold"))
}

fn scratch_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "webfold-cli-ergonomics-{tag}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// ── help discoverability ────────────────────────────────────────────────────────────────────

#[test]
fn help_flag_lists_every_wired_subcommand_and_exits_0() {
    for flag in ["--help", "-h", "help"] {
        let out = webfold().arg(flag).output().unwrap();
        assert!(out.status.success(), "`webfold {flag}` did not exit 0");
        let text = String::from_utf8_lossy(&out.stdout);
        // A cross-section spanning every group in USAGE, including subcommands that were wired
        // but undocumented before this pass (index map, job, headless/browser, social, batch,
        // warc, dump, doctor) — the whole point of the audit.
        for needle in [
            "scrape",
            "crawl",
            "md",
            "fetch",
            "convert",
            "chunk",
            "pdf",
            "webmcp",
            "search",
            "serp",
            "index crawl",
            "index search",
            "index map",
            "note",
            "sink",
            "job",
            "workflow",
            "headless",
            "browser",
            "proxy",
            "social",
            "batch",
            "warc",
            "dump",
            "doctor",
            "--version",
            "cli-examples.md",
        ] {
            assert!(
                text.contains(needle),
                "--help output is missing {needle:?}:\n{text}"
            );
        }
        // Stderr should be silent for an explicit, successful help request.
        assert!(
            out.stderr.is_empty(),
            "`webfold {flag}` wrote to stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn bare_invocation_and_unknown_command_exit_2_with_a_hint() {
    let bare = webfold().output().unwrap();
    assert_eq!(bare.status.code(), Some(2));

    let bogus = webfold().arg("not-a-real-subcommand").output().unwrap();
    assert_eq!(bogus.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&bogus.stderr);
    assert!(stderr.contains("not-a-real-subcommand"));
    assert!(
        stderr.contains("--help"),
        "unknown-command error should point at --help: {stderr}"
    );
}

// ── missing-arg failures: usage message + exit 2, never a panic ────────────────────────────

#[test]
fn missing_required_arg_prints_usage_and_exits_2_not_a_panic() {
    for args in [
        &["crawl"][..],
        &["chunk"][..],
        &["pdf"][..],
        &["warc"][..],
        &["dump"][..],
        &["batch"][..],
    ] {
        let out = webfold().args(args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "`webfold {}` with no further args should exit 2 (got {:?}); stderr: {}",
            args.join(" "),
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("usage:"),
            "`webfold {}` should print a usage line, not a panic; stderr: {stderr}",
            args.join(" ")
        );
        assert!(
            !stderr.contains("panicked"),
            "`webfold {}` panicked instead of failing gracefully: {stderr}",
            args.join(" ")
        );
    }
}

#[test]
fn dump_requires_both_input_and_output_paths() {
    let dir = scratch_dir("dump-one-arg");
    let warc = dir.join("x.warc");
    std::fs::write(&warc, b"").unwrap();
    let out = webfold()
        .args(["dump", warc.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("usage: webfold dump"));
    std::fs::remove_dir_all(&dir).ok();
}

// ── file-not-found error quality ────────────────────────────────────────────────────────────

#[test]
fn file_not_found_error_names_the_path_and_suggests_a_remedy() {
    let out = webfold()
        .args(["md", "/nonexistent/path/does-not-exist.html"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("does-not-exist.html"),
        "error should name the failing path: {stderr}"
    );
    assert!(
        stderr.to_lowercase().contains("check")
            || stderr.to_lowercase().contains("readable")
            || stderr.to_lowercase().contains("exists"),
        "error should include a remediation hint: {stderr}"
    );
}

// ── non-HTML input warning ──────────────────────────────────────────────────────────────────

#[test]
fn non_html_input_to_md_gets_a_warning_not_silent_garbage() {
    let dir = scratch_dir("non-html");
    let path = dir.join("not-html.txt");
    std::fs::write(&path, "just plain text, no markup at all").unwrap();
    let out = webfold()
        .args(["md", path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("doesn't look like HTML"),
        "expected a non-HTML warning on stderr: {stderr}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

// ── doctor: cheap, no I/O, both text and --json ─────────────────────────────────────────────

#[test]
fn doctor_reports_build_identity_and_exits_0() {
    let out = webfold().arg("doctor").output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    for needle in ["webfold v", "git HEAD", "apeiron", "SourceId check"] {
        assert!(
            text.contains(needle),
            "doctor output missing {needle:?}:\n{text}"
        );
    }
}

#[test]
fn doctor_json_is_valid_and_carries_the_same_facts() {
    let out = webfold().args(["doctor", "--json"]).output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(
        lines.len(),
        1,
        "doctor --json should print exactly one line: {stdout}"
    );
    let v: serde_json::Value = serde_json::from_str(lines[0]).expect("doctor --json is valid JSON");
    assert!(v["webfold_version"].is_string());
    assert!(v["git_head"].is_string());
    assert!(v["pinned_deps"]["apeiron"].is_string());
    assert!(v["source_id_check"].is_string());
}

// ── scrape --json: clean single-line JSON on stdout, safe to pipe to jq ────────────────────

#[test]
fn scrape_json_emits_exactly_one_json_object_on_stdout() {
    let dir = scratch_dir("scrape-json");
    let path = dir.join("page.html");
    std::fs::write(
        &path,
        "<html><body><h1>Hello</h1><p>World, this is real content.</p></body></html>",
    )
    .unwrap();

    let out = webfold()
        .args(["scrape", path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(
        lines.len(),
        1,
        "scrape --json should print exactly one line on stdout for jq: {stdout}"
    );
    let v: serde_json::Value = serde_json::from_str(lines[0]).expect("scrape --json is valid JSON");
    assert!(v["markdown"].as_str().unwrap().contains("Hello"));
    assert!(v["bytes_html"].as_u64().unwrap() > 0);
    assert!(v["elapsed_ms"].is_number());

    std::fs::remove_dir_all(&dir).ok();
}

// ── docs/cli-examples.md backing proofs: everything below drives the real binary against the
// checked-in examples/fixtures/cli-examples/ corpus, matching a worked example in that doc verbatim. ────

#[test]
fn scrape_file_json_is_single_line_on_stdout() {
    let out = webfold()
        .args([
            "scrape",
            "examples/fixtures/cli-examples/article.html",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(lines.len(), 1);
    let v: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert!(v["markdown"].as_str().unwrap().contains("Streaming Law"));
}

#[test]
fn webmcp_lists_and_plans_declarative_form_tools() {
    let fixture = "examples/fixtures/cli-examples/webmcp.html";
    let out = webfold().args(["webmcp", fixture]).output().unwrap();
    assert!(out.status.success());
    let listed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed["tools"][0]["name"], "search_products");
    assert_eq!(listed["tools"][0]["inputSchema"]["required"][0], "q");

    let out = webfold()
        .args([
            "webmcp",
            fixture,
            "--tool",
            "search_products",
            "--input",
            r#"{"q":"red kettle"}"#,
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let plan: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(plan["submission_url"], "/search?q=red+kettle&sort=price");

    let out = webfold()
        .args([
            "webmcp",
            fixture,
            "--tool",
            "search_products",
            "--input",
            "{}",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("missing required"));
}

#[test]
fn md_reads_file_without_network() {
    let out = webfold()
        .args(["md", "examples/fixtures/cli-examples/article.html"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("# The Streaming Law"));
}

#[test]
fn html_conversion_uses_public_webfold_extraction() {
    let dir = scratch_dir("html-extraction");
    let path = dir.join("source.html");
    std::fs::write(
        &path,
        "<nav>Chrome</nav><main><h1>Title</h1><p>Body</p><pre><code>  x\n</code></pre></main>",
    )
    .unwrap();
    let out = webfold()
        .args(["convert", path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "# Title\n\nBody\n\n```\n  x\n```\n"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn crawl_directory_runs_against_local_fixture() {
    let out = webfold()
        .args(["crawl", "examples/fixtures/cli-examples/site"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("crawl: 2 pages"), "stderr: {stderr}");
}

#[test]
fn pdf_extracts_text_from_real_pdf_fixture() {
    for command in ["pdf", "convert"] {
        let out = webfold()
            .args([command, "examples/fixtures/cli-examples/doc.pdf"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "webfold {command} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        for fact in ["The Streaming Law", "single O(1)", "hundred pages"] {
            assert!(
                stdout.contains(fact),
                "webfold {command} omitted {fact:?}: {stdout}"
            );
        }
    }
}

#[test]
fn sink_parquet_writes_real_parquet_file() {
    let dir = scratch_dir("sink-parquet");
    let out_path = dir.join("out.parquet");
    let mut child = Command::new(env!("CARGO_BIN_EXE_webfold"))
        .args(["sink", "parquet", "--out", out_path.to_str().unwrap()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            b"{\"source\":\"s1\",\"record\":{\"a\":1},\"extracted_at\":\"2026-01-01T00:00:00Z\"}\n",
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = std::fs::read(&out_path).unwrap();
    assert_eq!(
        &bytes[..4],
        b"PAR1",
        "not a valid parquet file (missing PAR1 magic bytes)"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn mcp_server_answers_initialize_over_stdio() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_webfold-mcp"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn webfold-mcp");
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().next().expect("at least one line of stdout");
    let v: serde_json::Value = serde_json::from_str(line).expect("valid JSON-RPC response");
    assert_eq!(v["result"]["serverInfo"]["name"], "webfold-mcp");
}
