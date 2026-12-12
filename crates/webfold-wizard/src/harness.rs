//! Cut a host over from `syndesi` + a repo-root `.harness/` slot to the keyed
//! per-task harness (`telos-hook`).
//!
//! `legacy-syndesi/` in this repository installed the old wiring: a `syndesi` MCP
//! entry served by the gateway, a `PreToolUse` hook, and `~/.claude/hooks/harness-gate.sh`
//! behind a `syndesi-claude-hook` shim. That wiring is what this command replaces,
//! and what `legacy-syndesi/` no longer holds.
//!
//! What is installed instead:
//!
//! * the MCP server `telos` → `telos-hook harness-mcp` (a stdio server; `conduit`
//!   federates it as the upstream `telos`, so a federated runtime sees
//!   `telos_harness_state` and its siblings);
//! * the `PreToolUse` gate → `telos-hook gate` — the engine's own decision, exit 0
//!   allows and exit 2 refuses, replacing the bash re-implementation;
//! * the retired entries removed: every `syndesi-claude-hook … pre-tool-use` and
//!   every `harness-gate.sh` hook, and the `Bash(syndesi harness *)` permission,
//!   which becomes `Bash(telos-hook *)`.
//!
//! The harness itself is keyed by `(task_id | session_id, repo)` and stored in
//! `iotadb-log` outside every repository, so there is nothing for a hook to hide
//! from `git status` any more — which is why the old `harness-isolate-post.sh`
//! (`skip-worktree` on `.harness/`) is retired with the rest.

use crate::{jsonterm, Error, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use wirefold::codec::syntax::SyntaxTerm;

/// The MCP server name written into the agent configuration.
pub const SERVER: &str = "telos";
/// The binary that serves it and answers the gate.
pub const BIN: &str = "telos-hook";
/// The argument that starts the harness MCP server on stdio.
pub const SERVE_ARG: &str = "harness-mcp";
/// The argument that answers a `PreToolUse` payload on stdin.
pub const GATE_ARG: &str = "gate";
/// The hook matcher: the gate authorises edits and shell commands, and abstains
/// on everything else.
pub const MATCHER: &str = "Bash|Edit|Write|NotebookEdit";

/// `<home>/.local/bin/telos-hook` — where `telos` installs it.
#[must_use]
pub fn bin_path(home: &Path) -> PathBuf {
    home.join(".local").join("bin").join(BIN)
}

/// `~/.claude.json` (Claude Code's MCP servers).
#[must_use]
pub fn claude_mcp_file(home: &Path) -> PathBuf {
    home.join(".claude.json")
}

/// `~/.claude/settings.json` (Claude Code's hooks and permissions).
#[must_use]
pub fn claude_settings_file(home: &Path) -> PathBuf {
    home.join(".claude").join("settings.json")
}

/// Whether a hook command belongs to the wiring this replaces.
///
/// Deliberately narrow: it names the retired engine and the retired script, so a
/// hook that merely mentions `harness` in some other sense is left alone.
#[must_use]
pub fn is_retired_hook_command(command: &str) -> bool {
    let c = command.trim();
    c.contains("syndesi-claude-hook pre-tool-use")
        || c.contains("syndesi-claude-hook harness")
        || c.contains("hooks/harness-gate.sh")
        || c.contains("harness-isolate-post.sh")
}

fn array<'a>(term: &'a mut SyntaxTerm, key: &str) -> Option<&'a mut Vec<SyntaxTerm>> {
    match jsonterm::get_mut(term, key) {
        Some(SyntaxTerm::Fourth(items)) => Some(items),
        _ => None,
    }
}

fn ensure_object(term: &mut SyntaxTerm, key: &str, actions: &mut Vec<String>) -> Result<()> {
    if jsonterm::get(term, key).is_none() {
        jsonterm::set(term, key, jsonterm::object(Vec::new()));
        actions.push(format!("created {key}"));
    }
    if !matches!(jsonterm::get(term, key), Some(SyntaxTerm::Bu(_))) {
        return Err(Error::new(
            "configuration",
            format!("{key} is not an object; left untouched, fix or remove it by hand"),
        ));
    }
    Ok(())
}

fn ensure_array<'a>(
    term: &'a mut SyntaxTerm,
    key: &str,
    actions: &mut Vec<String>,
) -> &'a mut Vec<SyntaxTerm> {
    if jsonterm::get(term, key).is_none() {
        jsonterm::set(term, key, SyntaxTerm::Fourth(Vec::new()));
        actions.push(format!("created {key}"));
    }
    if !matches!(jsonterm::get(term, key), Some(SyntaxTerm::Fourth(_))) {
        jsonterm::set(term, key, SyntaxTerm::Fourth(Vec::new()));
        actions.push(format!("replaced {key} (it was not an array)"));
    }
    array(term, key).expect("just ensured")
}

/// Register `telos` in a Claude Code / Cursor `mcpServers` document.
///
/// The entry is `{"type":"stdio","command":…,"args":["harness-mcp"],"env":{}}`. A
/// second run reports nothing and changes nothing.
pub fn mcp_edit(doc: &mut SyntaxTerm, bin: &str) -> Result<Vec<String>> {
    let mut actions = Vec::new();
    ensure_object(doc, "mcpServers", &mut actions)?;
    let servers = jsonterm::get_mut(doc, "mcpServers")
        .ok_or_else(|| Error::new("configuration", "mcpServers is missing"))?;
    let want_args = vec![jsonterm::string(SERVE_ARG)];

    if let Some(entry) = jsonterm::get_mut(servers, SERVER) {
        if !matches!(entry, SyntaxTerm::Bu(_)) {
            return Err(Error::new(
                "configuration",
                format!("mcpServers.{SERVER} is not an object; left untouched"),
            ));
        }
        let current = jsonterm::get(entry, "command").and_then(jsonterm::as_str);
        if current != Some(bin) {
            jsonterm::set(entry, "command", jsonterm::string(bin));
            actions.push(format!("updated {SERVER} command -> {bin}"));
        }
        let args_ok =
            matches!(jsonterm::get(entry, "args"), Some(SyntaxTerm::Fourth(a)) if *a == want_args);
        if !args_ok {
            jsonterm::set(entry, "args", SyntaxTerm::Fourth(want_args));
            actions.push(format!("set {SERVER} args -> [\"{SERVE_ARG}\"]"));
        }
    } else {
        let entry = jsonterm::object(vec![
            ("type", jsonterm::string("stdio")),
            ("command", jsonterm::string(bin)),
            ("args", SyntaxTerm::Fourth(want_args)),
            ("env", SyntaxTerm::Bu(Vec::new())),
        ]);
        jsonterm::set(servers, SERVER, entry);
        actions.push(format!("registered {SERVER} -> {bin} {SERVE_ARG}"));
    }
    Ok(actions)
}

/// Install the gate hook and retire the old wiring in a Claude Code
/// `settings.json` document.
pub fn settings_edit(doc: &mut SyntaxTerm, bin: &str) -> Result<Vec<String>> {
    let mut actions = Vec::new();
    if jsonterm::get(doc, "hooks").is_none() {
        jsonterm::set(doc, "hooks", jsonterm::object(Vec::new()));
        actions.push("created hooks".to_string());
    }
    let hooks = jsonterm::get_mut(doc, "hooks")
        .ok_or_else(|| Error::new("configuration", "hooks is missing"))?;
    if !matches!(hooks, SyntaxTerm::Bu(_)) {
        return Err(Error::new(
            "configuration",
            "hooks is not an object; left untouched",
        ));
    }
    ensure_array(hooks, "PreToolUse", &mut actions);
    let entries = array(hooks, "PreToolUse").expect("just ensured");

    // Remove the retired wiring, whichever event it was on.
    for entry in entries.iter_mut() {
        if let Some(inner) = array(entry, "hooks") {
            let before = inner.len();
            inner.retain(|h| {
                let cmd = jsonterm::get(h, "command")
                    .and_then(jsonterm::as_str)
                    .unwrap_or("");
                !is_retired_hook_command(cmd)
            });
            if inner.len() != before {
                actions.push("removed a retired syndesi harness hook".to_string());
            }
        }
    }
    entries.retain(|entry| match array_ref(entry, "hooks") {
        Some(inner) => !inner.is_empty(),
        None => true,
    });

    let gate = format!("{bin} {GATE_ARG}");
    let present = entries.iter().any(|e| {
        array_ref(e, "hooks")
            .map(|inner| {
                inner.iter().any(|h| {
                    jsonterm::get(h, "command").and_then(jsonterm::as_str) == Some(gate.as_str())
                })
            })
            .unwrap_or(false)
    });
    if !present {
        let entry = jsonterm::object(vec![
            ("matcher", jsonterm::string(MATCHER)),
            (
                "hooks",
                SyntaxTerm::Fourth(vec![jsonterm::object(vec![
                    ("type", jsonterm::string("command")),
                    ("command", jsonterm::string(&gate)),
                    (
                        "timeout",
                        SyntaxTerm::B(wirefold::codec::syntax::Atom::Num("10".into())),
                    ),
                ])]),
            ),
        ]);
        entries.push(entry);
        actions.push(format!("installed the PreToolUse gate -> {gate}"));
    }

    // The retired engine's permission, replaced by the one the gate needs.
    if jsonterm::get(doc, "permissions").is_none() {
        jsonterm::set(doc, "permissions", jsonterm::object(Vec::new()));
    }
    if let Some(permissions) = jsonterm::get_mut(doc, "permissions") {
        ensure_array(permissions, "allow", &mut actions);
        if let Some(allow) = array(permissions, "allow") {
            let before = allow.len();
            allow.retain(|p| jsonterm::as_str(p) != Some("Bash(syndesi harness *)"));
            if allow.len() != before {
                actions.push("removed permission Bash(syndesi harness *)".to_string());
            }
            let want = jsonterm::string("Bash(telos-hook *)");
            if !allow.iter().any(|p| p == &want) {
                allow.push(want);
                actions.push("added permission Bash(telos-hook *)".to_string());
            }
        }
    }
    Ok(actions)
}

fn array_ref<'a>(term: &'a SyntaxTerm, key: &str) -> Option<&'a Vec<SyntaxTerm>> {
    match jsonterm::get(term, key) {
        Some(SyntaxTerm::Fourth(items)) => Some(items),
        _ => None,
    }
}

/// What a cutover did to one file.
#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub file: PathBuf,
    pub actions: Vec<String>,
    pub wrote: bool,
}

fn read_or_empty(path: &Path, empty: &str) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(empty.to_string()),
        Err(e) => Err(Error::io(format!("read {}", path.display()), &e)),
    }
}

/// Write `text` to `file` atomically, keeping a timestamped backup of the old file.
fn write_atomic(file: &Path, text: &str) -> Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| Error::io(format!("create {}", dir.display()), &e))?;
    }
    if file.exists() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let backup = PathBuf::from(format!("{}.wizard-bak-{stamp}", file.display()));
        fs::copy(file, &backup)
            .map_err(|e| Error::io(format!("back up {}", file.display()), &e))?;
    }
    let tmp = PathBuf::from(format!("{}.tmp", file.display()));
    fs::write(&tmp, text).map_err(|e| Error::io(format!("write {}", tmp.display()), &e))?;
    if let Ok(meta) = fs::metadata(file) {
        fs::set_permissions(&tmp, meta.permissions())
            .map_err(|e| Error::io(format!("set permissions on {}", tmp.display()), &e))?;
    }
    fs::rename(&tmp, file).map_err(|e| Error::io(format!("replace {}", file.display()), &e))
}

fn apply(
    file: &Path,
    empty: &str,
    dry_run: bool,
    edit: impl Fn(&mut SyntaxTerm) -> Result<Vec<String>>,
) -> Result<Report> {
    let text = read_or_empty(file, empty)?;
    let mut doc = jsonterm::parse(&text)?;
    let actions = edit(&mut doc)?;
    let wrote = !actions.is_empty() && !dry_run;
    if wrote {
        write_atomic(file, &jsonterm::pretty(&doc))?;
    }
    Ok(Report {
        file: file.to_path_buf(),
        actions,
        wrote,
    })
}

/// Cut this host over: the MCP server in `~/.claude.json`, the gate in
/// `~/.claude/settings.json`.
pub fn install(home: &Path, bin: &Path, dry_run: bool) -> Result<Vec<Report>> {
    let bin = bin.display().to_string();
    let mut reports = Vec::new();
    let mcp = claude_mcp_file(home);
    reports.push(apply(&mcp, "{}\n", dry_run, |doc| mcp_edit(doc, &bin))?);
    let settings = claude_settings_file(home);
    reports.push(apply(&settings, "{}\n", dry_run, |doc| {
        settings_edit(doc, &bin)
    })?);
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> SyntaxTerm {
        jsonterm::parse(text).expect("valid json")
    }

    #[test]
    fn the_mcp_entry_is_the_telos_harness_server_with_its_argument() {
        let mut doc = parse("{}");
        let actions = mcp_edit(&mut doc, "/bin/telos-hook").unwrap();
        assert!(
            actions.iter().any(|a| a.contains("registered telos")),
            "{actions:?}"
        );
        let text = jsonterm::pretty(&doc);
        assert!(text.contains("\"telos\""), "{text}");
        assert!(text.contains("\"/bin/telos-hook\""), "{text}");
        assert!(text.contains("\"harness-mcp\""), "{text}");
        assert!(text.contains("\"stdio\""), "{text}");
    }

    #[test]
    fn a_second_run_writes_nothing() {
        let mut doc = parse("{}");
        mcp_edit(&mut doc, "/bin/telos-hook").unwrap();
        let again = mcp_edit(&mut doc, "/bin/telos-hook").unwrap();
        assert!(again.is_empty(), "idempotent: {again:?}");
    }

    #[test]
    fn the_gate_is_installed_and_the_retired_wiring_is_removed() {
        let mut doc = parse(
            r#"{"hooks":{"PreToolUse":[{"matcher":"*","hooks":[{"type":"command","command":"/home/x/.local/bin/syndesi-claude-hook pre-tool-use","timeout":30}]},{"matcher":"*","hooks":[{"type":"command","command":"/home/x/.claude/hooks/harness-isolate-post.sh"}]},{"matcher":"Bash","hooks":[{"type":"command","command":"/home/x/.claude/hooks/guard-file-locations.py"}]}],"PostToolUse":[{"matcher":"*","hooks":[{"type":"command","command":"/home/x/.local/bin/syndesi-claude-hook post-tool-use"}]}]},"permissions":{"allow":["Bash(syndesi harness *)","Bash(cargo test *)"]}}"#,
        );
        let actions = settings_edit(&mut doc, "/bin/telos-hook").unwrap();
        let text = jsonterm::pretty(&doc);

        assert!(
            !text.contains("syndesi-claude-hook pre-tool-use"),
            "the retired gate is gone: {text}"
        );
        assert!(
            !text.contains("harness-isolate-post.sh"),
            "the .harness/ hider is gone: {text}"
        );
        assert!(
            !text.contains("Bash(syndesi harness *)"),
            "the retired permission is gone: {text}"
        );
        assert!(
            text.contains("\"/bin/telos-hook gate\""),
            "the engine is the gate: {text}"
        );
        assert!(text.contains("Bash(telos-hook *)"), "{text}");
        // An unrelated hook on the same event survives, and so does the other event.
        assert!(
            text.contains("guard-file-locations.py"),
            "an unrelated PreToolUse hook was removed: {text}"
        );
        assert!(
            text.contains("syndesi-claude-hook post-tool-use"),
            "a different event is not ours to touch: {text}"
        );
        assert!(
            actions.iter().any(|a| a.contains("removed a retired")),
            "{actions:?}"
        );
    }

    #[test]
    fn the_gate_is_installed_once() {
        let mut doc = parse("{}");
        settings_edit(&mut doc, "/bin/telos-hook").unwrap();
        let again = settings_edit(&mut doc, "/bin/telos-hook").unwrap();
        let text = jsonterm::pretty(&doc);
        assert_eq!(text.matches("/bin/telos-hook gate").count(), 1, "{text}");
        assert!(again.is_empty(), "idempotent: {again:?}");
    }

    #[test]
    fn the_retirement_matcher_is_narrow() {
        assert!(is_retired_hook_command(
            "/home/x/.local/bin/syndesi-claude-hook pre-tool-use"
        ));
        assert!(is_retired_hook_command(
            "/home/x/.claude/hooks/harness-gate.sh"
        ));
        assert!(!is_retired_hook_command(
            "/home/x/.local/bin/syndesi-claude-hook post-tool-use"
        ));
        assert!(!is_retired_hook_command(
            "/home/x/.claude/hooks/session-rules.sh"
        ));
        assert!(!is_retired_hook_command("/bin/telos-hook gate"));
    }

    #[test]
    fn a_dry_run_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::write(claude_settings_file(home), "{}\n").unwrap();
        let reports = install(home, Path::new("/bin/telos-hook"), true).unwrap();
        assert!(reports.iter().all(|r| !r.wrote));
        assert_eq!(
            fs::read_to_string(claude_settings_file(home)).unwrap(),
            "{}\n"
        );
        assert!(!claude_mcp_file(home).exists(), "a dry run creates nothing");
    }
}
