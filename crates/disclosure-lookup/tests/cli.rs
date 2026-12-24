//! The binary, end to end, with nothing that could reach the network: every input here is one
//! the contract says is never sent, so the run proves the privacy boundary and the exit codes
//! without a single request. The request path itself is covered by the unit tests in `run.rs`
//! on synthetic responses.

use std::io::Write;
use std::process::{Command, Stdio};

const EXE: &str = env!("CARGO_BIN_EXE_disclosure-lookup");

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str], stdin: &str) -> Run {
    let mut child = Command::new(EXE)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("stdin writes");
    let out = child.wait_with_output().expect("the binary finishes");
    Run {
        code: out.status.code().expect("an exit code"),
        stdout: String::from_utf8(out.stdout).expect("utf-8 stdout"),
        stderr: String::from_utf8(out.stderr).expect("utf-8 stderr"),
    }
}

fn rows(stdout: &str) -> Vec<serde_json::Value> {
    stdout
        .lines()
        .map(|l| serde_json::from_str(l).expect("one JSON object per line"))
        .collect()
}

#[test]
fn help_exits_zero_and_carries_the_privacy_contract() {
    let r = run(&["--help"], "");
    assert_eq!(r.code, 0, "{}", r.stderr);
    // Compared with the line wrapping flattened, as a reader reads it.
    let help = r.stdout.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(help.contains("no offline mode"));
    assert!(help.contains("If your target list is confidential, do not use this tool on it."));
    assert!(help.contains("Never an IP address, never an internal name"));
    assert!(help.contains("never a subdomain"));
    assert!(help.contains("A reporting route is not permission to test."));
    assert!(help.contains("TLS certificate is always verified"));
    assert!(help.contains("disclosure-lookup/0.1.0"));
    assert_eq!(run(&["-h"], "").code, 0);
}

#[test]
fn version_and_usage_errors() {
    let r = run(&["--version"], "");
    assert_eq!(r.code, 0);
    assert_eq!(r.stdout.trim(), "disclosure-lookup 0.1.0");
    for bad in [
        vec!["--nope"],
        vec!["--endpoint", "http://lookup.disclose.io/api/lookup"],
        vec!["--rate-limit", "0"],
        vec!["--timeout"],
    ] {
        let r = run(&bad, "");
        assert_eq!(r.code, 2, "{bad:?}: {} {}", r.stdout, r.stderr);
        assert!(r.stderr.contains("disclosure-lookup:"), "{bad:?}");
    }
}

#[test]
fn what_is_never_sent_is_skipped_without_a_request() {
    // IPs, internal names, bare public suffixes and non-hosts: exit 1, one row each, and no
    // request can have been made because none of these is ever put into one.
    let r = run(
        &[
            "10.0.0.1",
            "192.168.1.1",
            "vpn.corp.internal",
            "printer.local",
            "co.uk",
            "github.io",
            "localhost",
            "[2001:db8::1]:443/x",
        ],
        "",
    );
    assert_eq!(r.code, 1, "{}", r.stderr);
    let rows = rows(&r.stdout);
    assert_eq!(rows.len(), 8);
    for row in &rows {
        assert_eq!(row["status"], "skipped", "{row}");
        assert_eq!(row["domain"], serde_json::Value::Null, "{row}");
        assert_eq!(row["routes"], serde_json::json!([]), "{row}");
        assert!(row["reason"]
            .as_str()
            .unwrap()
            .starts_with("not a public registered domain"));
        assert_eq!(row["note"], "A reporting route is not permission to test.");
    }
    assert_eq!(rows[0]["input"], "10.0.0.1");
    assert_eq!(rows[7]["input"], "2001:db8::1");
    assert!(r
        .stderr
        .contains("8 inputs, 0 answered, 8 skipped, 0 errors, 0 requests"));
}

#[test]
fn stdin_lines_are_inputs_and_empty_ones_are_skipped() {
    let r = run(
        &[],
        "  https://intranet.corp.internal/ \n\nrouter.home.arpa\nexample.test\n",
    );
    assert_eq!(r.code, 1);
    let rows = rows(&r.stdout);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["input"], "intranet.corp.internal");
    assert_eq!(rows[1]["input"], "");
    assert_eq!(rows[1]["reason"], "not a host name");
    assert_eq!(rows[2]["input"], "router.home.arpa");
    assert_eq!(rows[3]["input"], "example.test");
    assert!(r
        .stderr
        .contains("4 inputs, 0 answered, 4 skipped, 0 errors, 0 requests"));
}

#[test]
fn a_double_dash_ends_the_options() {
    let r = run(&["--", "--not-an-option.internal"], "");
    assert_eq!(r.code, 1);
    let rows = rows(&r.stdout);
    assert_eq!(rows.len(), 1);
    // The input is echoed as normalised (a leading `--` is kept); the name is not public.
    assert_eq!(rows[0]["input"], "--not-an-option.internal");
    assert_eq!(rows[0]["status"], "skipped");
}
