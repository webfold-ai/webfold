#![cfg(feature = "native")]

use std::process::{Command, Output};

fn cli(extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_webfold"))
        .args(["scrape", "https://example.com/document"])
        .args(extra)
        .output()
        .expect("actual CLI process")
}

fn refused(output: Output, message: &str) {
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(message),
        "assertion: expected CLI error {message}; actual: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn zero_actions_refuse_before_the_browser_is_contacted() {
    refused(
        cli(&[
            "--render",
            "--scroll-document",
            "--action-budget",
            "0",
            "--browser",
            "ws://127.0.0.1:1/devtools/browser/none",
        ]),
        "action budget exhausted",
    );
}

#[test]
fn browser_options_and_readiness_require_rendering() {
    for flag in [
        "--wait-for",
        "--wait-selector",
        "--browser",
        "--expand-disclosures",
        "--document-selector",
        "--scroll-document",
        "--include-link-labels",
    ] {
        refused(cli(&[flag, "content"]), "requires --render");
    }
    for flag in [
        "--wait-for",
        "--wait-selector",
        "--browser",
        "--expand-disclosures",
        "--document-selector",
    ] {
        refused(cli(&["--render", flag]), "missing value");
        refused(cli(&["--render", flag, "--recovery-json"]), "missing value");
    }
}

#[test]
fn invalid_browser_deadline_refuses_before_navigation() {
    refused(
        cli(&["--render", "--timeout", "61", "--recovery-json"]),
        "invalid browser bounds",
    );
    refused(
        cli(&["--render", "--timeout", "0"]),
        "timeout must be positive",
    );
}

#[test]
fn recovery_json_is_an_intact_single_receipt() {
    for flag in ["--chunk", "--jsonl"] {
        refused(
            cli(&["--render", "--recovery-json", flag, "10"]),
            "cannot be combined",
        );
    }
}

#[test]
fn native_recovery_json_preserves_budget_and_single_output_constraints() {
    refused(
        cli(&["--recovery-json", "--action-budget", "0"]),
        "budget exhausted",
    );
    for flag in ["--chunk", "--jsonl"] {
        refused(cli(&["--recovery-json", flag, "10"]), "cannot be combined");
    }
}
