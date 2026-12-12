//! End-to-end through the binary, against a throwaway `HOME`.
//!
//! Unix only: the tests install POSIX shell scripts and run them, and the wizard's own
//! paths are `~/.local/bin` plus shell rc files.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const DEAD: &str = "/nonexistent-wizard-cli/gateway";

fn root(name: &str) -> PathBuf {
    let r = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-tests")
        .join(name);
    let _ = fs::remove_dir_all(&r);
    fs::create_dir_all(r.join("home/.local/bin")).unwrap();
    r
}

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn wizard(r: &Path, path_env: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_webfold-wizard"))
        .args(args)
        .arg("--home")
        .arg(r.join("home"))
        .env("PATH", path_env)
        .env_remove("WEBFOLD_WIZARD_GH")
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

fn backups(dir: &Path, prefix: &str) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .count()
}

fn installed(r: &Path) -> PathBuf {
    let bin = r.join("home/.local/bin");
    script(&bin.join("webfold"), "echo 'webfold v0.2.0'");
    script(&bin.join("webfold-mcp"), "exit 0");
    bin
}

#[test]
fn register_is_idempotent_and_backs_up_only_on_change() {
    let r = root("register");
    let home = r.join("home");
    fs::write(
        home.join(".claude.json"),
        r#"{"numStartups":7,"mcpServers":{"other":{"command":"npx"}}}"#,
    )
    .unwrap();
    let first = wizard(&r, "/usr/bin:/bin", &["register", "--agent", "claude"]);
    assert!(first.status.success(), "{}", text(&first));
    assert!(
        text(&first).contains("registered webfold"),
        "{}",
        text(&first)
    );
    assert_eq!(backups(&home, ".claude.json.wizard-bak-"), 1);
    let body = fs::read_to_string(home.join(".claude.json")).unwrap();
    assert!(
        body.contains("\"numStartups\": 7")
            && body.contains("\"other\"")
            && body.contains("webfold-mcp")
    );

    let second = wizard(&r, "/usr/bin:/bin", &["register", "--agent", "claude"]);
    assert!(
        text(&second).contains("already registered"),
        "{}",
        text(&second)
    );
    assert!(
        !text(&second).contains("wrote"),
        "a no-op run must not write: {}",
        text(&second)
    );
    assert_eq!(
        backups(&home, ".claude.json.wizard-bak-"),
        1,
        "a no-op run must not take a backup"
    );
    assert_eq!(fs::read_to_string(home.join(".claude.json")).unwrap(), body);
}

#[test]
fn dry_run_writes_nothing() {
    let r = root("dry");
    let home = r.join("home");
    let out = wizard(&r, "/usr/bin:/bin", &["register", "--dry-run"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!home.join(".claude.json").exists() && !home.join(".codex/config.toml").exists());
    assert!(
        !home.join(".cursor/mcp.json").exists()
            && !home.join(".config/opencode/opencode.json").exists()
    );
}

const CURSOR: &str = ".cursor/mcp.json";
const OPENCODE: &str = ".config/opencode/opencode.json";

/// A throwaway home with the install in place, for the register-then-doctor flows.
fn cursor_ready(name: &str) -> (PathBuf, String) {
    let r = root(name);
    let bin = installed(&r);
    (r, format!("{}:/usr/bin:/bin", bin.display()))
}

#[test]
fn cursor_register_is_idempotent_and_keeps_everything_else() {
    let r = root("cursor-idem");
    let home = r.join("home");
    fs::create_dir_all(home.join(".cursor")).unwrap();
    fs::write(
        home.join(CURSOR),
        r#"{"version":3,"mcpServers":{"other":{"command":"npx","args":["-y","x"]}}}"#,
    )
    .unwrap();
    let first = wizard(&r, "/usr/bin:/bin", &["register", "--agent", "cursor"]);
    assert!(first.status.success(), "{}", text(&first));
    assert!(
        text(&first).contains("registered webfold"),
        "{}",
        text(&first)
    );
    assert_eq!(backups(&home.join(".cursor"), "mcp.json.wizard-bak-"), 1);
    let body = fs::read_to_string(home.join(CURSOR)).unwrap();
    assert!(
        body.contains("\"version\": 3")
            && body.contains("\"other\"")
            && body.contains("\"-y\"")
            && body.contains("webfold-mcp")
    );

    let second = wizard(&r, "/usr/bin:/bin", &["register", "--agent", "cursor"]);
    assert!(
        text(&second).contains("already registered"),
        "{}",
        text(&second)
    );
    assert!(
        !text(&second).contains("wrote"),
        "a no-op run must not write: {}",
        text(&second)
    );
    assert_eq!(
        backups(&home.join(".cursor"), "mcp.json.wizard-bak-"),
        1,
        "a no-op run must not take a backup"
    );
    assert_eq!(fs::read_to_string(home.join(CURSOR)).unwrap(), body);
}

#[test]
fn cursor_prune_removes_only_dead_entries() {
    let r = root("cursor-prune");
    let home = r.join("home");
    fs::create_dir_all(home.join(".cursor")).unwrap();
    fs::write(
        home.join(CURSOR),
        format!(
            r#"{{"mcpServers":{{"gone":{{"command":"{DEAD}"}},"other":{{"command":"npx"}}}}}}"#
        ),
    )
    .unwrap();
    let keep = wizard(&r, "/usr/bin:/bin", &["register", "--agent", "cursor"]);
    assert!(
        fs::read_to_string(home.join(CURSOR))
            .unwrap()
            .contains("gone"),
        "{}",
        text(&keep)
    );
    let pruned = wizard(
        &r,
        "/usr/bin:/bin",
        &["register", "--agent", "cursor", "--prune-dead"],
    );
    assert!(text(&pruned).contains("pruned gone"), "{}", text(&pruned));
    let body = fs::read_to_string(home.join(CURSOR)).unwrap();
    assert!(
        !body.contains("\"gone\"") && body.contains("\"other\"") && body.contains("webfold-mcp")
    );
}

#[test]
fn cursor_dry_run_writes_nothing() {
    let r = root("cursor-dry");
    let home = r.join("home");
    let out = wizard(
        &r,
        "/usr/bin:/bin",
        &["register", "--agent", "cursor", "--dry-run"],
    );
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("would: registered webfold"),
        "{}",
        text(&out)
    );
    assert!(!home.join(CURSOR).exists() && !home.join(".cursor").exists());
}

#[test]
fn opencode_register_is_idempotent_and_keeps_everything_else() {
    let r = root("opencode-idem");
    let home = r.join("home");
    fs::create_dir_all(home.join(".config/opencode")).unwrap();
    fs::write(
        home.join(OPENCODE),
        r#"{"model":"a/b","mcp":{"servers":{"other":{"type":"remote","url":"https://x.example/mcp","timeout":1.50}}}}"#,
    )
    .unwrap();
    let first = wizard(&r, "/usr/bin:/bin", &["register", "--agent", "opencode"]);
    assert!(first.status.success(), "{}", text(&first));
    assert!(
        text(&first).contains("registered webfold"),
        "{}",
        text(&first)
    );
    assert_eq!(
        backups(&home.join(".config/opencode"), "opencode.json.wizard-bak-"),
        1
    );
    let body = fs::read_to_string(home.join(OPENCODE)).unwrap();
    assert!(
        body.contains("\"model\": \"a/b\"") && body.contains("1.50") && body.contains("\"url\"")
    );
    assert!(
        body.contains("webfold-mcp") && body.contains("\"local\"") && !body.contains("enabled"),
        "{body}"
    );

    let second = wizard(&r, "/usr/bin:/bin", &["register", "--agent", "opencode"]);
    assert!(
        text(&second).contains("already registered"),
        "{}",
        text(&second)
    );
    assert!(
        !text(&second).contains("wrote"),
        "a no-op run must not write: {}",
        text(&second)
    );
    assert_eq!(
        backups(&home.join(".config/opencode"), "opencode.json.wizard-bak-"),
        1,
        "a no-op run must not take a backup"
    );
    assert_eq!(fs::read_to_string(home.join(OPENCODE)).unwrap(), body);
}

#[test]
fn opencode_prune_judges_only_the_first_element_of_command() {
    let r = root("opencode-prune");
    let home = r.join("home");
    fs::create_dir_all(home.join(".config/opencode")).unwrap();
    let live = env!("CARGO_BIN_EXE_webfold-wizard");
    fs::write(
        home.join(OPENCODE),
        format!(
            r#"{{"mcp":{{"servers":{{"gone":{{"type":"local","command":["{DEAD}"]}},"argdead":{{"type":"local","command":["npx","{DEAD}"]}},"remote":{{"type":"remote","url":"https://x.example/mcp"}},"live":{{"type":"local","command":["{live}"]}}}}}}}}"#
        ),
    )
    .unwrap();
    let pruned = wizard(
        &r,
        "/usr/bin:/bin",
        &["register", "--agent", "opencode", "--prune-dead"],
    );
    assert!(pruned.status.success(), "{}", text(&pruned));
    assert!(text(&pruned).contains("pruned gone"), "{}", text(&pruned));
    assert_eq!(
        text(&pruned).matches("pruned ").count(),
        1,
        "{}",
        text(&pruned)
    );
    let body = fs::read_to_string(home.join(OPENCODE)).unwrap();
    assert!(
        !body.contains("\"gone\"")
            && body.contains("argdead")
            && body.contains("remote")
            && body.contains("\"live\"")
    );
}

#[test]
fn opencode_dry_run_writes_nothing() {
    let r = root("opencode-dry");
    let home = r.join("home");
    let out = wizard(
        &r,
        "/usr/bin:/bin",
        &["register", "--agent", "opencode", "--dry-run"],
    );
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("would: registered webfold"),
        "{}",
        text(&out)
    );
    assert!(!home.join(OPENCODE).exists() && !home.join(".config/opencode").exists());
}

#[test]
fn control_register_refuses_invalid_json_for_cursor_and_opencode() {
    for (agent, file) in [("cursor", CURSOR), ("opencode", OPENCODE)] {
        let r = root(&format!("control-badjson-{agent}"));
        let home = r.join("home");
        fs::create_dir_all(home.join(file).parent().unwrap()).unwrap();
        let bad = "{ not json,\n";
        fs::write(home.join(file), bad).unwrap();
        let out = wizard(&r, "/usr/bin:/bin", &["register", "--agent", agent]);
        assert_eq!(out.status.code(), Some(2), "{}", text(&out));
        assert!(text(&out).contains("parse"), "{}", text(&out));
        assert_eq!(
            fs::read_to_string(home.join(file)).unwrap(),
            bad,
            "{agent} file must be untouched"
        );
        let dir = home.join(file).parent().unwrap().to_path_buf();
        assert_eq!(
            backups(&dir, ""),
            1,
            "only the bad file itself, no backup or temp copy in {}",
            dir.display()
        );
    }
}

#[test]
fn control_doctor_fails_when_opencode_entry_points_at_a_missing_binary() {
    let (r, path) = cursor_ready("control-doctor-opencode-dead");
    let home = r.join("home");
    assert!(wizard(&r, &path, &["register", "--agent", "opencode"])
        .status
        .success());
    fs::write(
        home.join(OPENCODE),
        format!(r#"{{"mcp":{{"servers":{{"webfold":{{"type":"local","command":["{DEAD}"]}}}}}}}}"#),
    )
    .unwrap();
    let out = wizard(&r, &path, &["doctor", "--offline"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(
        text(&out).contains("FAIL opencode: no dead entries"),
        "{}",
        text(&out)
    );
    assert!(
        text(&out).contains("FAIL opencode: webfold registered"),
        "{}",
        text(&out)
    );
}

#[test]
fn control_doctor_fails_when_cursor_is_not_registered() {
    let (r, path) = cursor_ready("control-doctor-cursor-missing");
    assert!(wizard(&r, &path, &["register", "--agent", "claude"])
        .status
        .success());
    assert!(wizard(&r, &path, &["register", "--agent", "codex"])
        .status
        .success());
    let out = wizard(&r, &path, &["doctor", "--offline"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(
        text(&out).contains("FAIL cursor: webfold registered"),
        "{}",
        text(&out)
    );
}

#[test]
fn prune_dead_removes_only_dead_entries() {
    let r = root("prune");
    let home = r.join("home");
    fs::write(
        home.join(".claude.json"),
        format!(
            r#"{{"mcpServers":{{"syndesi":{{"command":"{DEAD}"}},"other":{{"command":"npx"}}}}}}"#
        ),
    )
    .unwrap();
    let keep = wizard(&r, "/usr/bin:/bin", &["register", "--agent", "claude"]);
    assert!(
        fs::read_to_string(home.join(".claude.json"))
            .unwrap()
            .contains("syndesi"),
        "{}",
        text(&keep)
    );
    let pruned = wizard(
        &r,
        "/usr/bin:/bin",
        &["register", "--agent", "claude", "--prune-dead"],
    );
    assert!(
        text(&pruned).contains("pruned syndesi"),
        "{}",
        text(&pruned)
    );
    let body = fs::read_to_string(home.join(".claude.json")).unwrap();
    assert!(!body.contains("syndesi") && body.contains("\"other\""));
}

#[test]
fn doctor_passes_when_everything_agrees() {
    let r = root("doctor-ok");
    let bin = installed(&r);
    let path = format!("{}:/usr/bin:/bin", bin.display());
    assert!(wizard(&r, &path, &["register"]).status.success());
    let out = wizard(&r, &path, &["doctor", "--offline"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!text(&out).contains("FAIL"), "{}", text(&out));
}

#[test]
fn control_doctor_fails_when_the_mcp_binary_is_missing() {
    let r = root("doctor-nomcp");
    let bin = installed(&r);
    let path = format!("{}:/usr/bin:/bin", bin.display());
    assert!(wizard(&r, &path, &["register"]).status.success());
    fs::remove_file(bin.join("webfold-mcp")).unwrap();
    let out = wizard(&r, &path, &["doctor", "--offline"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(
        text(&out).contains("FAIL webfold-mcp installed"),
        "{}",
        text(&out)
    );
}

#[test]
fn control_doctor_fails_when_a_second_copy_shadows_the_install() {
    let r = root("doctor-shadow");
    let bin = installed(&r);
    let other = r.join("other");
    fs::create_dir_all(&other).unwrap();
    script(&other.join("webfold"), "echo 'webfold v0.1.0'");
    let path = format!("{}:{}:/usr/bin:/bin", other.display(), bin.display());
    assert!(wizard(&r, &path, &["register"]).status.success());
    let out = wizard(&r, &path, &["doctor", "--offline"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(text(&out).contains("shadows"), "{}", text(&out));
}

#[test]
fn control_doctor_fails_on_a_dead_entry_until_it_is_pruned() {
    let r = root("doctor-dead");
    let bin = installed(&r);
    let home = r.join("home");
    let path = format!("{}:/usr/bin:/bin", bin.display());
    fs::write(
        home.join(".claude.json"),
        format!(r#"{{"mcpServers":{{"syndesi":{{"command":"{DEAD}"}}}}}}"#),
    )
    .unwrap();
    assert!(wizard(&r, &path, &["register"]).status.success());
    let bad = wizard(&r, &path, &["doctor", "--offline"]);
    assert!(
        text(&bad).contains("FAIL claude: no dead entries"),
        "{}",
        text(&bad)
    );
    assert!(wizard(&r, &path, &["register", "--prune-dead"])
        .status
        .success());
    let good = wizard(&r, &path, &["doctor", "--offline"]);
    assert!(good.status.success(), "{}", text(&good));
}

#[test]
fn control_doctor_cannot_establish_latest_release_without_gh() {
    let r = root("doctor-nogh");
    let bin = installed(&r);
    let path = format!("{}:/usr/bin:/bin", bin.display());
    assert!(wizard(&r, &path, &["register"]).status.success());
    let out = Command::new(env!("CARGO_BIN_EXE_webfold-wizard"))
        .args(["doctor", "--home"])
        .arg(r.join("home"))
        .env("PATH", &path)
        .env("WEBFOLD_WIZARD_GH", "/nonexistent/gh")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(
        text(&out).contains("FAIL latest release: cannot establish"),
        "{}",
        text(&out)
    );
}

#[test]
fn path_command_is_idempotent() {
    let r = root("path");
    let home = r.join("home");
    fs::write(home.join(".bashrc"), "alias x=y\n").unwrap();
    assert!(wizard(&r, "/usr/bin:/bin", &["path"]).status.success());
    let once = fs::read_to_string(home.join(".bashrc")).unwrap();
    assert!(once.starts_with("alias x=y\n") && once.contains("# >>> webfold-wizard >>>"));
    let again = wizard(&r, "/usr/bin:/bin", &["path"]);
    assert!(text(&again).contains("already set"), "{}", text(&again));
    assert_eq!(fs::read_to_string(home.join(".bashrc")).unwrap(), once);
}

#[test]
fn control_a_malformed_server_table_is_refused_and_the_file_is_not_rewritten() {
    for (agent, rel, body) in [
        (
            "claude",
            ".claude.json",
            r#"{"mcpServers":"oops","numStartups":7}"#,
        ),
        ("cursor", ".cursor/mcp.json", r#"{"mcpServers":[1,2]}"#),
        ("codex", ".codex/config.toml", "mcp_servers = \"oops\"\n"),
    ] {
        let r = root(&format!("malformed-{agent}"));
        let home = r.join("home");
        let file = home.join(rel);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, body).unwrap();
        let out = wizard(&r, "/usr/bin:/bin", &["register", "--agent", agent]);
        assert_eq!(out.status.code(), Some(2), "{agent}: {}", text(&out));
        assert!(
            text(&out).contains("left untouched"),
            "{agent}: {}",
            text(&out)
        );
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            body,
            "{agent}: bytes must be unchanged"
        );
        let dir = file.parent().unwrap();
        assert_eq!(
            backups(
                dir,
                &format!(
                    "{}.wizard-bak-",
                    file.file_name().unwrap().to_string_lossy()
                )
            ),
            0,
            "{agent}: no backup for a refused edit"
        );
    }
}
