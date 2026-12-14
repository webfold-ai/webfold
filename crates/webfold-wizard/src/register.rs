//! Register the `webfold` MCP server with Claude Code (`~/.claude.json`), Codex
//! (`~/.codex/config.toml`), Cursor (`~/.cursor/mcp.json`) and opencode
//! (`~/.config/opencode/opencode.json`, server under `mcp.servers`).
//!
//! Every edit is idempotent: a second run reports nothing and writes nothing, so it takes no new
//! backup. A change takes a timestamped backup next to the file, then replaces it atomically with the
//! original permissions. `--prune-dead` removes only entries whose absolute `command` no longer exists
//! on disk (for example a gateway binary that was deleted); entries that launch through `PATH` are
//! never judged dead. opencode's `command` is an array, and only its first element is the program.

use crate::{jsonterm, Error, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use toml_edit::{value, DocumentMut, Item, Table};
use wirefold::codec::syntax::SyntaxTerm;

/// The MCP server name written into each agent's configuration.
pub const SERVER: &str = "webfold";
/// The binary that serves it.
pub const SERVER_BIN: &str = "webfold-mcp";

/// An agent the wizard can register with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    /// Claude Code, `~/.claude.json`, key `mcpServers`.
    Claude,
    /// Codex, `~/.codex/config.toml`, table `mcp_servers`.
    Codex,
    /// Cursor, `~/.cursor/mcp.json`, key `mcpServers`.
    Cursor,
    /// opencode, `~/.config/opencode/opencode.json`, key `mcp.servers`.
    Opencode,
}

impl Agent {
    /// Every agent, in the order the wizard registers and checks them.
    pub const ALL: [Agent; 4] = [Agent::Claude, Agent::Codex, Agent::Cursor, Agent::Opencode];

    /// Short name used in output.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
            Agent::Cursor => "cursor",
            Agent::Opencode => "opencode",
        }
    }
}

/// What one registration did.
#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    /// Agent name.
    pub agent: &'static str,
    /// The configuration file.
    pub file: PathBuf,
    /// Human-readable actions; empty means nothing needed doing.
    pub actions: Vec<String>,
    /// Whether the file was written (false for a dry run or no change).
    pub wrote: bool,
}

/// A server entry found in an agent's configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Server name.
    pub name: String,
    /// Its `command`, when it has one.
    pub command: Option<String>,
}

/// `~/.claude.json`.
#[must_use]
pub fn claude_file(home: &Path) -> PathBuf {
    home.join(".claude.json")
}

/// `~/.codex/config.toml`.
#[must_use]
pub fn codex_file(home: &Path) -> PathBuf {
    home.join(".codex").join("config.toml")
}

/// `~/.cursor/mcp.json`.
#[must_use]
pub fn cursor_file(home: &Path) -> PathBuf {
    home.join(".cursor").join("mcp.json")
}

/// `~/.config/opencode/opencode.json`.
#[must_use]
pub fn opencode_file(home: &Path) -> PathBuf {
    home.join(".config").join("opencode").join("opencode.json")
}

/// The configuration file `agent` reads.
#[must_use]
pub fn file_of(agent: Agent, home: &Path) -> PathBuf {
    match agent {
        Agent::Claude => claude_file(home),
        Agent::Codex => codex_file(home),
        Agent::Cursor => cursor_file(home),
        Agent::Opencode => opencode_file(home),
    }
}

/// A command is dead when it is an absolute path that does not exist.
#[must_use]
pub fn is_dead(command: &str) -> bool {
    let p = Path::new(command);
    p.is_absolute() && !p.exists()
}

fn read_or(file: &Path, default: &str) -> Result<String> {
    match fs::read_to_string(file) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(default.to_string()),
        Err(e) => Err(Error::io(format!("read {}", file.display()), &e)),
    }
}

fn backup_path(file: &Path) -> PathBuf {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    PathBuf::from(format!("{}.wizard-bak-{secs}", file.display()))
}

/// Back the file up (when it exists) and replace it atomically, keeping its permissions.
pub(crate) fn write_with_backup(file: &Path, text: &str) -> Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| Error::io(format!("create {}", parent.display()), &e))?;
    }
    if file.exists() {
        let bak = backup_path(file);
        fs::copy(file, &bak).map_err(|e| {
            Error::io(
                format!("back up {} to {}", file.display(), bak.display()),
                &e,
            )
        })?;
    }
    let tmp = PathBuf::from(format!(
        "{}.wizard-tmp-{}",
        file.display(),
        std::process::id()
    ));
    fs::write(&tmp, text).map_err(|e| Error::io(format!("write {}", tmp.display()), &e))?;
    if let Ok(meta) = fs::metadata(file) {
        fs::set_permissions(&tmp, meta.permissions())
            .map_err(|e| Error::io(format!("set permissions on {}", tmp.display()), &e))?;
    }
    fs::rename(&tmp, file).map_err(|e| Error::io(format!("replace {}", file.display()), &e))
}

/// Edit a parsed Claude Code or Cursor configuration (both key `mcpServers`, same entry shape) in place
/// and return what changed. A file whose `mcpServers` is not an object is refused, not rewritten.
pub fn mcp_servers_edit(doc: &mut SyntaxTerm, command: &str, prune: bool) -> Result<Vec<String>> {
    let mut actions = Vec::new();
    if jsonterm::get(doc, "mcpServers").is_none() {
        jsonterm::set(doc, "mcpServers", SyntaxTerm::Bu(Vec::new()));
        actions.push("created mcpServers".to_string());
    }
    let Some(servers) = jsonterm::get_mut(doc, "mcpServers") else {
        return Err(Error::new("configuration", "mcpServers is missing"));
    };
    if !matches!(servers, SyntaxTerm::Bu(_)) {
        return Err(Error::new(
            "configuration",
            "mcpServers is not an object; left untouched, fix or remove it by hand",
        ));
    }

    let mut handled = false;
    if let Some(entry) = jsonterm::get_mut(servers, SERVER) {
        if matches!(entry, SyntaxTerm::Bu(_)) {
            handled = true;
            let current = jsonterm::get(entry, "command").and_then(jsonterm::as_str);
            if current != Some(command) {
                jsonterm::set(entry, "command", jsonterm::string(command));
                actions.push(format!("updated {SERVER} command -> {command}"));
            }
        }
    }
    if !handled {
        let entry = jsonterm::object(vec![
            ("type", jsonterm::string("stdio")),
            ("command", jsonterm::string(command)),
            ("args", SyntaxTerm::Fourth(Vec::new())),
            ("env", SyntaxTerm::Bu(Vec::new())),
        ]);
        jsonterm::set(servers, SERVER, entry);
        actions.push(format!("registered {SERVER} -> {command}"));
    }

    if prune {
        let dead: Vec<(String, String)> = match &*servers {
            SyntaxTerm::Bu(fields) => fields
                .iter()
                .filter(|(k, _)| k != SERVER)
                .filter_map(|(k, v)| {
                    let c = jsonterm::get(v, "command").and_then(jsonterm::as_str)?;
                    is_dead(c).then(|| (k.clone(), c.to_string()))
                })
                .collect(),
            _ => Vec::new(),
        };
        for (name, c) in dead {
            jsonterm::remove(servers, &name);
            actions.push(format!("pruned {name} (command missing: {c})"));
        }
    }
    Ok(actions)
}

/// The program an opencode entry runs: the first element of its `command` array.
fn opencode_program(entry: &SyntaxTerm) -> Option<String> {
    match jsonterm::get(entry, "command") {
        Some(SyntaxTerm::Fourth(items)) => {
            items.first().and_then(jsonterm::as_str).map(str::to_string)
        }
        _ => None,
    }
}

/// Edit a parsed opencode configuration in place and return what changed.
///
/// The entry is `{"type":"local","command":[command]}`. opencode's schema forbids `enabled` on a
/// server (use `disabled`), so none is written. On update only element 0 of `command` changes; any
/// further arguments are kept. A file whose `mcp` or `mcp.servers` is not an object is refused, not
/// rewritten.
pub fn opencode_edit(doc: &mut SyntaxTerm, command: &str, prune: bool) -> Result<Vec<String>> {
    let mut actions = Vec::new();
    if jsonterm::get(doc, "mcp").is_none() {
        jsonterm::set(doc, "mcp", SyntaxTerm::Bu(Vec::new()));
        actions.push("created mcp".to_string());
    }
    let Some(mcp) = jsonterm::get_mut(doc, "mcp") else {
        return Err(Error::new("opencode configuration", "mcp is missing"));
    };
    if !matches!(mcp, SyntaxTerm::Bu(_)) {
        return Err(Error::new(
            "opencode configuration",
            "mcp is not an object; left untouched",
        ));
    }
    if jsonterm::get(mcp, "servers").is_none() {
        jsonterm::set(mcp, "servers", SyntaxTerm::Bu(Vec::new()));
        actions.push("created mcp.servers".to_string());
    }
    let Some(servers) = jsonterm::get_mut(mcp, "servers") else {
        return Err(Error::new(
            "opencode configuration",
            "mcp.servers is missing",
        ));
    };
    if !matches!(servers, SyntaxTerm::Bu(_)) {
        return Err(Error::new(
            "opencode configuration",
            "mcp.servers is not an object; left untouched",
        ));
    }

    let mut handled = false;
    if let Some(entry) = jsonterm::get_mut(servers, SERVER) {
        if matches!(entry, SyntaxTerm::Bu(_)) {
            handled = true;
            match jsonterm::get_mut(entry, "command") {
                Some(SyntaxTerm::Fourth(items)) => {
                    if items.first().and_then(jsonterm::as_str) != Some(command) {
                        if items.is_empty() {
                            items.push(jsonterm::string(command));
                        } else {
                            items[0] = jsonterm::string(command);
                        }
                        actions.push(format!("updated {SERVER} command -> {command}"));
                    }
                }
                _ => {
                    jsonterm::set(
                        entry,
                        "command",
                        SyntaxTerm::Fourth(vec![jsonterm::string(command)]),
                    );
                    actions.push(format!("updated {SERVER} command -> {command}"));
                }
            }
        }
    }
    if !handled {
        let entry = jsonterm::object(vec![
            ("type", jsonterm::string("local")),
            (
                "command",
                SyntaxTerm::Fourth(vec![jsonterm::string(command)]),
            ),
        ]);
        jsonterm::set(servers, SERVER, entry);
        actions.push(format!("registered {SERVER} -> {command}"));
    }

    if prune {
        let dead: Vec<(String, String)> = match &*servers {
            SyntaxTerm::Bu(fields) => fields
                .iter()
                .filter(|(k, _)| k != SERVER)
                .filter_map(|(k, v)| {
                    let c = opencode_program(v)?;
                    is_dead(&c).then(|| (k.clone(), c))
                })
                .collect(),
            _ => Vec::new(),
        };
        for (name, c) in dead {
            jsonterm::remove(servers, &name);
            actions.push(format!("pruned {name} (command missing: {c})"));
        }
    }
    Ok(actions)
}

/// Edit a parsed Codex configuration in place and return what changed.
pub fn codex_edit(doc: &mut DocumentMut, command: &str, prune: bool) -> Result<Vec<String>> {
    let mut actions = Vec::new();
    let item = doc
        .entry("mcp_servers")
        .or_insert_with(|| Item::Table(Table::new()));
    let Some(servers) = item.as_table_mut() else {
        return Err(Error::new(
            "codex configuration",
            "mcp_servers is not a table; left untouched, fix or remove it by hand",
        ));
    };
    servers.set_implicit(true);

    let mut handled = false;
    if let Some(t) = servers.get_mut(SERVER).and_then(Item::as_table_mut) {
        handled = true;
        if t.get("command").and_then(Item::as_str) != Some(command) {
            t.insert("command", value(command));
            actions.push(format!("updated {SERVER} command -> {command}"));
        }
    }
    if !handled {
        let mut t = Table::new();
        t.insert("command", value(command));
        servers.insert(SERVER, Item::Table(t));
        actions.push(format!("registered {SERVER} -> {command}"));
    }

    if prune {
        let dead: Vec<(String, String)> = servers
            .iter()
            .filter(|(k, _)| *k != SERVER)
            .filter_map(|(k, v)| {
                let c = v.as_table()?.get("command")?.as_str()?;
                is_dead(c).then(|| (k.to_string(), c.to_string()))
            })
            .collect();
        for (name, c) in dead {
            servers.remove(&name);
            actions.push(format!("pruned {name} (command missing: {c})"));
        }
    }
    Ok(actions)
}

/// Register `webfold-mcp` from `bin_dir` with `agent`.
///
/// `prune` removes entries whose absolute command is missing; `dry_run` reports without writing.
pub fn register(
    agent: Agent,
    home: &Path,
    bin_dir: &Path,
    prune: bool,
    dry_run: bool,
) -> Result<Report> {
    let command = bin_dir.join(SERVER_BIN).display().to_string();
    let file = file_of(agent, home);
    match agent {
        Agent::Codex => {
            let text = read_or(&file, "")?;
            let mut doc: DocumentMut = text
                .parse()
                .map_err(|e| Error::new(format!("parse {}", file.display()), e))?;
            let actions = codex_edit(&mut doc, &command, prune)?;
            let wrote = finish(&file, &doc.to_string(), !actions.is_empty(), dry_run)?;
            Ok(Report {
                agent: agent.name(),
                file,
                actions,
                wrote,
            })
        }
        Agent::Claude | Agent::Cursor | Agent::Opencode => {
            let text = read_or(&file, "{}")?;
            let mut doc = jsonterm::parse(&text)
                .map_err(|e| Error::new(format!("parse {}", file.display()), e))?;
            if !matches!(doc, SyntaxTerm::Bu(_)) {
                return Err(Error::new(
                    format!("parse {}", file.display()),
                    "top level is not an object",
                ));
            }
            let actions = match agent {
                Agent::Opencode => opencode_edit(&mut doc, &command, prune)?,
                _ => mcp_servers_edit(&mut doc, &command, prune)?,
            };
            let wrote = finish(&file, &jsonterm::pretty(&doc), !actions.is_empty(), dry_run)?;
            Ok(Report {
                agent: agent.name(),
                file,
                actions,
                wrote,
            })
        }
    }
}

fn finish(file: &Path, text: &str, changed: bool, dry_run: bool) -> Result<bool> {
    if !changed || dry_run {
        return Ok(false);
    }
    write_with_backup(file, text)?;
    Ok(true)
}

/// Every server entry in `agent`'s configuration. A missing file has no entries.
pub fn entries(agent: Agent, home: &Path) -> Result<Vec<Entry>> {
    match agent {
        Agent::Claude | Agent::Cursor => {
            let file = file_of(agent, home);
            let doc = jsonterm::parse(&read_or(&file, "{}")?)
                .map_err(|e| Error::new(format!("parse {}", file.display()), e))?;
            Ok(match jsonterm::get(&doc, "mcpServers") {
                Some(SyntaxTerm::Bu(fields)) => fields
                    .iter()
                    .map(|(k, v)| Entry {
                        name: k.clone(),
                        command: jsonterm::get(v, "command")
                            .and_then(jsonterm::as_str)
                            .map(str::to_string),
                    })
                    .collect(),
                _ => Vec::new(),
            })
        }
        Agent::Opencode => {
            let file = opencode_file(home);
            let doc = jsonterm::parse(&read_or(&file, "{}")?)
                .map_err(|e| Error::new(format!("parse {}", file.display()), e))?;
            let servers = jsonterm::get(&doc, "mcp").and_then(|m| jsonterm::get(m, "servers"));
            Ok(match servers {
                Some(SyntaxTerm::Bu(fields)) => fields
                    .iter()
                    .map(|(k, v)| Entry {
                        name: k.clone(),
                        command: opencode_program(v),
                    })
                    .collect(),
                _ => Vec::new(),
            })
        }
        Agent::Codex => {
            let file = codex_file(home);
            let doc: DocumentMut = read_or(&file, "")?
                .parse()
                .map_err(|e| Error::new(format!("parse {}", file.display()), e))?;
            Ok(doc
                .get("mcp_servers")
                .and_then(Item::as_table)
                .map(|t| {
                    t.iter()
                        .map(|(k, v)| Entry {
                            name: k.to_string(),
                            command: v
                                .as_table()
                                .and_then(|t| t.get("command"))
                                .and_then(Item::as_str)
                                .map(str::to_string),
                        })
                        .collect()
                })
                .unwrap_or_default())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alive() -> String {
        std::env::current_exe().unwrap().display().to_string()
    }

    const DEAD: &str = "/nonexistent-wizard-test/gateway";

    #[test]
    fn claude_registers_then_is_idempotent_and_keeps_everything_else() {
        let mut doc = jsonterm::parse(
            r#"{"numStartups":42,"mcpServers":{"other":{"type":"stdio","command":"npx","env":{"K":"v"}}}}"#,
        )
        .unwrap();
        let first = mcp_servers_edit(&mut doc, "/bin/true", false).unwrap();
        assert_eq!(first.len(), 1, "{first:?}");
        let snapshot = doc.clone();
        assert!(mcp_servers_edit(&mut doc, "/bin/true", false)
            .unwrap()
            .is_empty());
        assert_eq!(doc, snapshot);
        // the unrelated entry and key are untouched
        let out = jsonterm::pretty(&doc);
        assert!(out.contains("\"numStartups\": 42") && out.contains("\"K\": \"v\""));
    }

    #[test]
    fn claude_update_changes_only_command_and_keeps_env() {
        let mut doc = jsonterm::parse(
            r#"{"mcpServers":{"webfold":{"type":"stdio","command":"/old","args":["x"],"env":{"A":"1"}}}}"#,
        )
        .unwrap();
        let a = mcp_servers_edit(&mut doc, "/new", false).unwrap();
        assert_eq!(a.len(), 1);
        let out = jsonterm::pretty(&doc);
        assert!(out.contains("\"/new\"") && out.contains("\"A\": \"1\"") && out.contains("\"x\""));
    }

    #[test]
    fn claude_prune_removes_dead_absolute_only() {
        let live = alive();
        let src = format!(
            r#"{{"mcpServers":{{"syndesi":{{"command":"{DEAD}"}},"keep":{{"command":"{live}"}},"npx":{{"command":"npx"}}}}}}"#
        );
        let mut doc = jsonterm::parse(&src).unwrap();
        let a = mcp_servers_edit(&mut doc, "/bin/true", true).unwrap();
        assert!(a.iter().any(|x| x.starts_with("pruned syndesi")), "{a:?}");
        let out = jsonterm::pretty(&doc);
        assert!(out.contains("\"keep\"") && out.contains("\"npx\"") && !out.contains("syndesi"));
        // without --prune nothing is removed (mutation control: the flag is what removes it)
        let mut doc2 = jsonterm::parse(&src).unwrap();
        mcp_servers_edit(&mut doc2, "/bin/true", false).unwrap();
        assert!(jsonterm::pretty(&doc2).contains("syndesi"));
    }

    #[test]
    fn codex_registers_updates_prunes_and_is_idempotent() {
        let live = alive();
        let src = format!(
            "model = \"x\"\n[mcp_servers.webfold]\ncommand = \"/old\"\n[mcp_servers.webfold.env]\nA = \"1\"\n[mcp_servers.gone]\ncommand = \"{DEAD}\"\n[mcp_servers.keep]\ncommand = \"{live}\"\n"
        );
        let mut doc: DocumentMut = src.parse().unwrap();
        let a = codex_edit(&mut doc, "/new", true).unwrap();
        assert_eq!(a.len(), 2, "{a:?}");
        let out = doc.to_string();
        assert!(
            out.contains("command = \"/new\"")
                && out.contains("A = \"1\"")
                && out.contains("model = \"x\"")
        );
        assert!(!out.contains("gone") && out.contains("keep"));
        assert!(codex_edit(&mut doc, "/new", true).unwrap().is_empty());
    }

    #[test]
    fn codex_fresh_file_gets_one_table() {
        let mut doc: DocumentMut = "".parse().unwrap();
        assert_eq!(
            codex_edit(&mut doc, "/x/webfold-mcp", false).unwrap().len(),
            1
        );
        assert!(doc.to_string().contains("[mcp_servers.webfold]"));
    }

    #[test]
    fn opencode_registers_under_mcp_servers_and_is_idempotent() {
        let mut doc = jsonterm::parse(
            r#"{"model":"a/b","mcp":{"servers":{"other":{"type":"remote","url":"https://x"}}}}"#,
        )
        .unwrap();
        let first = opencode_edit(&mut doc, "/bin/webfold-mcp", false).unwrap();
        assert_eq!(first.len(), 1, "{first:?}");
        let snapshot = doc.clone();
        assert!(opencode_edit(&mut doc, "/bin/webfold-mcp", false)
            .unwrap()
            .is_empty());
        assert_eq!(doc, snapshot);
        let out = jsonterm::pretty(&doc);
        assert!(out.contains("\"model\": \"a/b\"") && out.contains("\"url\": \"https://x\""));
        assert!(out.contains("\"type\": \"local\"") && out.contains("\"/bin/webfold-mcp\""));
        assert!(
            !out.contains("enabled"),
            "opencode rejects enabled on a server: {out}"
        );
    }

    #[test]
    fn opencode_update_replaces_only_the_program_and_keeps_arguments() {
        let mut doc = jsonterm::parse(
            r#"{"mcp":{"servers":{"webfold":{"type":"local","command":["/old","--flag"]}}}}"#,
        )
        .unwrap();
        assert_eq!(opencode_edit(&mut doc, "/new", false).unwrap().len(), 1);
        let webfold = jsonterm::get(&doc, "mcp")
            .and_then(|m| jsonterm::get(m, "servers"))
            .and_then(|s| jsonterm::get(s, SERVER))
            .unwrap();
        assert_eq!(opencode_program(webfold).as_deref(), Some("/new"));
        let out = jsonterm::pretty(&doc);
        assert!(out.contains("\"--flag\"") && !out.contains("/old"), "{out}");
    }

    #[test]
    fn opencode_prune_judges_only_the_first_element() {
        let live = alive();
        let src = format!(
            r#"{{"mcp":{{"servers":{{"gone":{{"type":"local","command":["{DEAD}"]}},"argdead":{{"type":"local","command":["npx","{DEAD}"]}},"remote":{{"type":"remote","url":"https://x"}},"keep":{{"type":"local","command":["{live}"]}}}}}}}}"#
        );
        let mut doc = jsonterm::parse(&src).unwrap();
        let a = opencode_edit(&mut doc, "/bin/true", true).unwrap();
        assert!(a.iter().any(|x| x.starts_with("pruned gone")), "{a:?}");
        assert_eq!(
            a.iter().filter(|x| x.starts_with("pruned")).count(),
            1,
            "{a:?}"
        );
        let out = jsonterm::pretty(&doc);
        assert!(
            !out.contains("\"gone\"")
                && out.contains("argdead")
                && out.contains("remote")
                && out.contains("keep")
        );
    }

    #[test]
    fn control_claude_and_cursor_refuse_an_mcp_servers_that_is_not_an_object() {
        for bad in [
            r#"{"mcpServers":"oops"}"#,
            r#"{"mcpServers":[1]}"#,
            r#"{"mcpServers":null}"#,
        ] {
            let mut doc = jsonterm::parse(bad).unwrap();
            let before = doc.clone();
            let err = mcp_servers_edit(&mut doc, "/bin/true", false).unwrap_err();
            assert!(
                err.to_string().contains("mcpServers is not an object"),
                "{bad}: {err}"
            );
            assert_eq!(doc, before, "{bad}: the document must not change");
        }
    }

    #[test]
    fn control_codex_refuses_an_mcp_servers_that_is_not_a_table() {
        let mut doc: DocumentMut = "mcp_servers = \"oops\"\n".parse().unwrap();
        let err = codex_edit(&mut doc, "/bin/true", false).unwrap_err();
        assert!(
            err.to_string().contains("mcp_servers is not a table"),
            "{err}"
        );
        assert_eq!(doc.to_string(), "mcp_servers = \"oops\"\n");
    }

    #[test]
    fn control_opencode_refuses_an_mcp_that_is_not_an_object() {
        let mut doc = jsonterm::parse(r#"{"mcp":"oops"}"#).unwrap();
        let err = opencode_edit(&mut doc, "/bin/true", false).unwrap_err();
        assert!(err.to_string().contains("mcp is not an object"), "{err}");
        assert_eq!(jsonterm::pretty(&doc), "{\n  \"mcp\": \"oops\"\n}\n");
    }

    #[test]
    fn agent_files_are_the_documented_paths() {
        let home = Path::new("/h");
        assert_eq!(
            file_of(Agent::Cursor, home),
            Path::new("/h/.cursor/mcp.json")
        );
        assert_eq!(
            file_of(Agent::Opencode, home),
            Path::new("/h/.config/opencode/opencode.json")
        );
        assert_eq!(Agent::ALL.len(), 4);
    }

    #[test]
    fn self_hosted_registration_writes_local_stdio_without_url_or_token_and_preserves_hosted_entries(
    ) {
        let bin_dir = Path::new("/opt/webfold/bin");
        let want_cmd = "/opt/webfold/bin/webfold-mcp";
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();

        // Pre-populate each client config with a remote/hosted MCP server carrying a URL and auth
        // header/token; the self-hosted wizard must neither synthesize remote fields for `webfold`
        // nor overwrite or prune existing hosted entries (even with `prune = true`).
        fs::write(
            claude_file(home),
            r#"{"mcpServers":{"hosted":{"type":"http","url":"https://mcp.example/v1","headers":{"Authorization":"Bearer tok"}}}}"#,
        )
        .unwrap();
        fs::create_dir_all(cursor_file(home).parent().unwrap()).unwrap();
        fs::write(
            cursor_file(home),
            r#"{"mcpServers":{"hosted":{"url":"https://mcp.example/v1"}}}"#,
        )
        .unwrap();
        fs::create_dir_all(opencode_file(home).parent().unwrap()).unwrap();
        fs::write(
            opencode_file(home),
            r#"{"mcp":{"servers":{"hosted":{"type":"remote","url":"https://mcp.example/v1"}}}}"#,
        )
        .unwrap();
        fs::create_dir_all(codex_file(home).parent().unwrap()).unwrap();
        fs::write(
            codex_file(home),
            "[mcp_servers.hosted]\nurl = \"https://mcp.example/v1\"\n",
        )
        .unwrap();

        for agent in Agent::ALL {
            let report = register(agent, home, bin_dir, true, false).unwrap();
            assert!(report.wrote, "{}: expected write", agent.name());
            let body = fs::read_to_string(&report.file).unwrap();
            assert!(body.contains(want_cmd), "{}: {body}", agent.name());
            assert!(
                body.contains("https://mcp.example/v1"),
                "{}: existing hosted entry must survive: {body}",
                agent.name()
            );
            // The `webfold` entry itself carries only the local command, never a remote URL or token.
            match agent {
                Agent::Claude | Agent::Cursor => {
                    let doc = jsonterm::parse(&body).unwrap();
                    let wf = jsonterm::get(&doc, "mcpServers")
                        .and_then(|s| jsonterm::get(s, SERVER))
                        .unwrap();
                    assert_eq!(
                        jsonterm::get(wf, "type").and_then(jsonterm::as_str),
                        Some("stdio")
                    );
                    assert_eq!(
                        jsonterm::get(wf, "command").and_then(jsonterm::as_str),
                        Some(want_cmd)
                    );
                    assert!(jsonterm::get(wf, "url").is_none());
                    assert!(jsonterm::get(wf, "headers").is_none());
                }
                Agent::Opencode => {
                    let doc = jsonterm::parse(&body).unwrap();
                    let wf = jsonterm::get(&doc, "mcp")
                        .and_then(|m| jsonterm::get(m, "servers"))
                        .and_then(|s| jsonterm::get(s, SERVER))
                        .unwrap();
                    assert_eq!(
                        jsonterm::get(wf, "type").and_then(jsonterm::as_str),
                        Some("local")
                    );
                    assert!(jsonterm::get(wf, "url").is_none());
                    assert!(jsonterm::get(wf, "headers").is_none());
                }
                Agent::Codex => {
                    let doc: DocumentMut = body.parse().unwrap();
                    let wf = doc["mcp_servers"][SERVER].as_table().unwrap();
                    assert_eq!(wf.get("command").and_then(Item::as_str), Some(want_cmd));
                    assert!(wf.get("url").is_none());
                    assert!(wf.get("bearer_token_env_var").is_none());
                }
            }
        }
    }
}
