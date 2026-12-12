//! Paired stdin -> sink test for `webfold sink` (W1.5,
//! `docs/REFINERY-PARITY-AND-MIGRATION.md` wave W1). Drives the real compiled binary: pipes
//! NDJSON in on stdin, reads the sink's output file back, and checks it matches what went in.
//!
//! The `sink` command is behind the `sink` feature (Orca item 422), so this target is too.
#![cfg(feature = "sink")]

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn sink_jsonl_reads_ndjson_from_stdin_and_writes_matching_file() {
    let dir = std::env::temp_dir().join(format!("webfold-sink-cli-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out_path = dir.join("out.jsonl");

    let input: String = (0..10)
        .map(|i| {
            format!(
                "{{\"source\":\"src-{i}\",\"record\":{{\"i\":{i}}},\"extracted_at\":\"2026-01-01T00:00:00Z\"}}\n"
            )
        })
        .collect();

    let mut child = Command::new(env!("CARGO_BIN_EXE_webfold"))
        .args(["sink", "jsonl", "--out", out_path.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn webfold sink jsonl");

    child
        .stdin
        .take()
        .expect("child stdin")
        .write_all(input.as_bytes())
        .unwrap();

    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "exit {:?}, stderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );

    let written = std::fs::read_to_string(&out_path).unwrap();
    let written_lines: Vec<&str> = written.lines().collect();
    assert_eq!(
        written_lines.len(),
        10,
        "line count must match records sent"
    );

    for (i, line) in written_lines.iter().enumerate() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(v["source"], format!("src-{i}"));
        assert_eq!(v["record"]["i"], i);
        assert_eq!(v["extracted_at"], "2026-01-01T00:00:00Z");
    }

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sink_rejects_unknown_kind() {
    let output = Command::new(env!("CARGO_BIN_EXE_webfold"))
        .args(["sink", "yaml", "--out", "/dev/null"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown sink kind"));
}
