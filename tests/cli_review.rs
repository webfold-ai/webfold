use std::process::{Command, Output};

fn cli(args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_webfold"));
    command.args(args);
    for proxy in [
        "ALL_PROXY",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "all_proxy",
        "http_proxy",
        "https_proxy",
    ] {
        command.env_remove(proxy);
    }
    command.output().expect("run real webfold CLI")
}

#[test]
fn failed_transport_is_a_cli_failure() {
    for subcommand in ["fetch", "scrape", "convert", "nodesig"] {
        // TCP port zero cannot serve a request. Scrape uses the native library;
        // the other commands retain their real curl acquisition path.
        let output = cli(&[subcommand, "http://127.0.0.1:0/", "--timeout", "1"]);
        assert_eq!(output.status.code(), Some(1), "{subcommand}");
        assert!(output.stdout.is_empty(), "{subcommand}");
        let error = String::from_utf8_lossy(&output.stderr);
        if subcommand == "scrape" {
            assert!(error.contains("fetch error:"), "{subcommand}: {error}");
        } else {
            assert!(error.contains("curl failed"), "{subcommand}: {error}");
        }
    }
}

#[test]
fn quiet_transport_failure_keeps_the_exit_code() {
    let output = cli(&["fetch", "http://127.0.0.1:0/", "--timeout", "1", "--quiet"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

#[test]
fn local_source_still_succeeds() {
    let path = std::env::temp_dir().join(format!("webfold-cli-review-{}.html", std::process::id()));
    std::fs::write(&path, "<p>Local source</p>").unwrap();
    let output = cli(&["fetch", path.to_str().unwrap()]);
    std::fs::remove_file(path).unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "Local source"
    );
}
