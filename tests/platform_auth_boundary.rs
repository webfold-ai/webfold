//! Real CLI and resolved-root-graph checks, not spelling checks of cfg attributes.
//! Run both default and `--features platform-auth` lanes. Cargo tree runs offline
//! after the build has populated its cache; optional source resolution is NOT anonymous proof.
#![cfg(feature = "native")]

use std::path::PathBuf;
use std::process::{Command, Output};

struct LocalHome(PathBuf);
impl LocalHome {
    fn new() -> Self {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target/platform-auth-boundary")
            .join(format!(
                "{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_webfold"))
            .args(args)
            .env_clear()
            .env("HOME", &self.0)
            .env("WEBFOLD_CONFIG_DIR", &self.0)
            // If platform calls leak into a local path they must not reach the real service.
            .env("WEBFOLD_AUTH_ISSUER", "http://127.0.0.1:1")
            .output()
            .unwrap()
    }
}
impl Drop for LocalHome {
    fn drop(&mut self) {
        // Only the files this fixture can create; no recursive cleanup of a shared tree.
        for name in ["page.html", "auth.json", "push.json"] {
            let _ = std::fs::remove_file(self.0.join(name));
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}

#[test]
fn local_extraction_needs_no_platform_state() {
    let home = LocalHome::new();
    let html = home.0.join("page.html");
    std::fs::write(
        &html,
        "<main><h1>Local boundary</h1><p>Account-free extraction stays available.</p></main>",
    )
    .unwrap();
    let output = home.cli(&["md", html.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    let markdown = String::from_utf8(output.stdout).unwrap();
    assert!(markdown.contains("Local boundary"), "{markdown}");
    assert!(markdown.contains("Account-free extraction"), "{markdown}");
    assert!(!home.0.join("auth.json").exists());
}

#[test]
fn platform_commands_follow_the_build_boundary() {
    let home = LocalHome::new();
    #[cfg(not(feature = "platform-auth"))]
    for args in [
        vec!["auth", "login", "--no-browser"],
        vec!["sync", "on"],
        vec!["push", "usage", "--from", "absent.json", "--send"],
    ] {
        let output = home.cli(&args);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("platform_auth_disabled"));
        assert_eq!(std::fs::read_dir(&home.0).unwrap().count(), 0);
    }
    #[cfg(feature = "platform-auth")]
    {
        // Kept functionality, not a stub: the existing local status path still runs.
        let output = home.cli(&["sync", "status"]);
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("sync is off"));
    }
}

#[test]
fn resolved_root_graph_keeps_local_secrets_without_platform_auth() {
    for (features, expected_platform) in [
        ("", false), // The actual default graph, independent of this test binary's features.
        ("native,secrets,osint", false),
        ("native,secrets,osint,platform-auth", true),
    ] {
        let mut command = Command::new(env!("CARGO"));
        command.current_dir(env!("CARGO_MANIFEST_DIR")).args([
            "tree",
            "--offline",
            "--locked",
            "-p",
            "webfold",
            "--edges",
            "normal",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ]);
        if !features.is_empty() {
            command.args(["--no-default-features", "--features", features]);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let graph = String::from_utf8(output.stdout).unwrap();
        let has = |name: &str| graph.lines().any(|line| line.starts_with(name));
        assert!(has("kleis v"), "local sealed secrets disappeared: {graph}");
        assert_eq!(has("webfold-auth v"), expected_platform, "{graph}");
    }
}
