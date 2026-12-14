//! `webfold-wizard harness-install` end to end, against a throwaway `HOME`.
//!
//! The cutover this command performs: the keyed per-task harness (webfold-ai/telos#34)
//! replaces `syndesi harness` plus the repo-root `.harness/` slot, so the host needs
//! the `telos` MCP server and a `PreToolUse` gate that is the engine rather than the
//! 418-line bash re-implementation.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root(name: &str) -> PathBuf {
    let r = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("harness-install-tests")
        .join(name);
    let _ = fs::remove_dir_all(&r);
    fs::create_dir_all(r.join("home/.local/bin")).unwrap();
    fs::create_dir_all(r.join("home/.claude")).unwrap();
    r
}

fn wizard(r: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_webfold-wizard"))
        .arg("harness-install")
        .args(args)
        .arg("--home")
        .arg(r.join("home"))
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn the_host_is_cut_over_to_the_engine_and_the_retired_wiring_is_removed() {
    let r = root("cutover");
    let home = r.join("home");
    fs::write(
        home.join(".claude/settings.json"),
        r#"{"hooks":{"PreToolUse":[{"matcher":"*","hooks":[{"type":"command","command":"/old/.local/bin/syndesi-claude-hook pre-tool-use","timeout":30}]}]},"permissions":{"allow":["Bash(syndesi harness *)","Bash(cargo test *)"]}}
"#,
    )
    .unwrap();

    let o = wizard(&r, &[]);
    assert!(o.status.success(), "{}", text(&o));

    let mcp = fs::read_to_string(home.join(".claude.json")).unwrap();
    assert!(mcp.contains("\"telos\""), "{mcp}");
    assert!(mcp.contains("harness-mcp"), "{mcp}");
    assert!(mcp.contains(".local/bin/telos-hook"), "{mcp}");

    let settings = fs::read_to_string(home.join(".claude/settings.json")).unwrap();
    assert!(settings.contains("telos-hook gate"), "{settings}");
    assert!(
        !settings.contains("syndesi-claude-hook pre-tool-use"),
        "{settings}"
    );
    assert!(!settings.contains("Bash(syndesi harness *)"), "{settings}");
    assert!(settings.contains("Bash(telos-hook *)"), "{settings}");
    assert!(
        settings.contains("Bash(cargo test *)"),
        "an unrelated permission is kept: {settings}"
    );
    // The note about the binary is honest: the test HOME has no telos-hook in it.
    assert!(text(&o).contains("does not exist yet"), "{}", text(&o));

    // Every change took a backup, so a human can undo it.
    let backups: Vec<String> = fs::read_dir(home.join(".claude"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.contains("wizard-bak-"))
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
}

#[test]
fn a_second_run_writes_nothing_and_a_dry_run_writes_nothing_at_all() {
    let r = root("idempotent");
    let home = r.join("home");
    assert!(wizard(&r, &["--dry-run"]).status.success());
    assert!(
        !home.join(".claude.json").exists(),
        "a dry run creates nothing"
    );
    assert!(
        !home.join(".claude/settings.json").exists(),
        "a dry run creates nothing"
    );

    assert!(wizard(&r, &[]).status.success());
    let first = fs::read_to_string(home.join(".claude/settings.json")).unwrap();
    let o = wizard(&r, &[]);
    assert!(o.status.success());
    assert!(text(&o).contains("already cut over"), "{}", text(&o));
    assert_eq!(
        first,
        fs::read_to_string(home.join(".claude/settings.json")).unwrap()
    );
}
