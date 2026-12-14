//! `doctor`: check that what is installed, what is on `PATH` and what the agents are told to launch
//! all agree. A check that cannot establish its answer is a failure, never a pass: if the latest
//! release cannot be read, that check fails unless the caller asked to skip it with `offline`.

use crate::install::{latest, reported_version, ReleaseSource};
use crate::pathfix::on_path;
use crate::register::{entries, is_dead, Agent, SERVER, SERVER_BIN};
use std::path::{Path, PathBuf};

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// What was checked.
    pub name: String,
    /// Whether it passed.
    pub ok: bool,
    /// Evidence or the reason for failure.
    pub detail: String,
}

/// Inputs to [`run`].
pub struct Context<'a> {
    /// The home directory whose agent configuration is inspected.
    pub home: &'a Path,
    /// The install directory.
    pub bin_dir: &'a Path,
    /// The `PATH` value to resolve against.
    pub path_env: &'a str,
    /// Where to learn the latest release; `None` means the check is skipped on request.
    pub release: Option<&'a dyn ReleaseSource>,
}

fn check(name: &str, ok: bool, detail: impl Into<String>) -> Check {
    Check {
        name: name.to_string(),
        ok,
        detail: detail.into(),
    }
}

/// Whether `meta` carries the executable bit. Unix checks the mode; Windows has no such bit, so a
/// regular file is executable there.
#[cfg(unix)]
fn is_executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_meta: &std::fs::Metadata) -> bool {
    true
}

/// Whether `path` is a regular file the OS will execute.
fn executable_file(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && is_executable(&m))
}

/// The first executable `name` on `path_env`.
#[must_use]
pub fn which(name: &str, path_env: &str) -> Option<PathBuf> {
    path_env
        .split(':')
        .filter(|d| !d.is_empty())
        .map(|d| Path::new(d).join(name))
        .find(|p| executable_file(p))
}

/// Run every check.
#[must_use]
pub fn run(ctx: &Context<'_>) -> Vec<Check> {
    let mut out = Vec::new();
    let webfold = ctx.bin_dir.join("webfold");
    let mcp = ctx.bin_dir.join(SERVER_BIN);

    let installed = match reported_version(&webfold) {
        Ok(v) => {
            out.push(check(
                "webfold installed",
                true,
                format!("{} reports {v}", webfold.display()),
            ));
            Some(v)
        }
        Err(e) => {
            out.push(check("webfold installed", false, e.to_string()));
            None
        }
    };
    out.push(if executable_file(&mcp) {
        check("webfold-mcp installed", true, mcp.display().to_string())
    } else {
        check(
            "webfold-mcp installed",
            false,
            format!("{} is missing or not executable", mcp.display()),
        )
    });

    out.push(if on_path(ctx.bin_dir, ctx.path_env) {
        check(
            "install dir on PATH",
            true,
            ctx.bin_dir.display().to_string(),
        )
    } else {
        check(
            "install dir on PATH",
            false,
            format!("{} is not in PATH", ctx.bin_dir.display()),
        )
    });

    for name in ["webfold", SERVER_BIN] {
        let want = ctx.bin_dir.join(name);
        out.push(match which(name, ctx.path_env) {
            Some(p) if p == want => check(
                &format!("{name} resolves to the install"),
                true,
                p.display().to_string(),
            ),
            Some(p) => check(
                &format!("{name} resolves to the install"),
                false,
                format!(
                    "PATH finds {} first, not {} (a second copy shadows it)",
                    p.display(),
                    want.display()
                ),
            ),
            None => check(
                &format!("{name} resolves to the install"),
                false,
                "not found on PATH".to_string(),
            ),
        });
    }

    out.push(match (ctx.release, &installed) {
        (None, _) => check("latest release", true, "skipped (offline)"),
        (Some(src), have) => match src.tags() {
            Ok(tags) => match latest(&tags) {
                Some((v, tag)) => match have {
                    Some(h) if *h == v.to_string() => check(
                        "latest release",
                        true,
                        format!("installed {h} is the latest ({tag})"),
                    ),
                    Some(h) => check(
                        "latest release",
                        false,
                        format!("installed {h}, latest is {tag}"),
                    ),
                    None => check(
                        "latest release",
                        false,
                        format!("latest is {tag}, nothing installed"),
                    ),
                },
                None => check("latest release", false, "no stable semver release found"),
            },
            Err(e) => check("latest release", false, format!("cannot establish: {e}")),
        },
    });

    for agent in Agent::ALL {
        let label = agent.name();
        match entries(agent, ctx.home) {
            Err(e) => out.push(check(
                &format!("{label} configuration"),
                false,
                e.to_string(),
            )),
            Ok(list) => {
                let want = mcp.display().to_string();
                out.push(match list.iter().find(|e| e.name == SERVER) {
                    Some(e) if e.command.as_deref() == Some(want.as_str()) => {
                        check(&format!("{label}: webfold registered"), true, want.clone())
                    }
                    Some(e) => check(
                        &format!("{label}: webfold registered"),
                        false,
                        format!("command is {:?}, expected {want}", e.command),
                    ),
                    None => check(
                        &format!("{label}: webfold registered"),
                        false,
                        "no webfold entry".to_string(),
                    ),
                });
                let dead: Vec<String> = list
                    .iter()
                    .filter_map(|e| {
                        e.command
                            .as_deref()
                            .filter(|c| is_dead(c))
                            .map(|c| format!("{} -> {c}", e.name))
                    })
                    .collect();
                out.push(if dead.is_empty() {
                    check(
                        &format!("{label}: no dead entries"),
                        true,
                        format!("{} entries", list.len()),
                    )
                } else {
                    check(
                        &format!("{label}: no dead entries"),
                        false,
                        format!("dead: {}", dead.join(", ")),
                    )
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::register::{claude_file, codex_file, cursor_file, opencode_file, register};
    use std::fs;

    #[test]
    fn doctor_checks_local_registrations_and_does_not_flag_hosted_remote_entries_as_dead() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let bin_dir = home.join(".local/bin");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::write(bin_dir.join("webfold-mcp"), "").unwrap();

        // Pre-existing hosted/remote entries without a local `command` path.
        fs::write(
            claude_file(home),
            r#"{"mcpServers":{"hosted":{"type":"http","url":"https://mcp.example/v1"}}}"#,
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
            register(agent, home, &bin_dir, false, false).unwrap();
        }
        let checks = run(&Context {
            home,
            bin_dir: &bin_dir,
            path_env: &bin_dir.display().to_string(),
            release: None,
        });
        for agent in Agent::ALL {
            let label = agent.name();
            let reg = checks
                .iter()
                .find(|c| c.name == format!("{label}: webfold registered"))
                .unwrap();
            assert!(reg.ok, "{reg:?}");
            let dead = checks
                .iter()
                .find(|c| c.name == format!("{label}: no dead entries"))
                .unwrap();
            assert!(
                dead.ok,
                "hosted remote entry must not be flagged dead: {dead:?}"
            );
        }
    }
}
