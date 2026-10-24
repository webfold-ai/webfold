//! Driving an OCI runtime from the command line.
//!
//! The contract is the OCI runtime command line (`create`, `start`, `state`, `kill`, `delete`,
//! `exec`, `list`), which `runc`, `crun` and `youki` all implement, and an OCI bundle. There is no
//! daemon and no Docker dependency (`hosting-runtime`'s rule O2). Only `runc` has been run here;
//! the others are supported by the shared command line and are untested in this repository.
//!
//! Every command has a deadline and is killed when it passes, so a wedged runtime cannot wedge the
//! gateway. Container ids are validated (`[A-Za-z0-9_.-]`, no leading dash) before they reach a
//! command line.

use crate::config::RuntimeConfig;
use crate::error::{scrub, OciError};
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Command-line family of the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeKind {
    /// `runc` (verified here).
    Runc,
    /// `crun` (same command line; untested here).
    Crun,
    /// `youki` (same command line; untested here).
    Youki,
}

/// Lifecycle state a runtime reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContainerStatus {
    /// Being created.
    Creating,
    /// Created, init waiting to be started.
    Created,
    /// Running.
    Running,
    /// Exited.
    Stopped,
    /// Frozen.
    Paused,
    /// Anything else the runtime says.
    Other(String),
}

/// What `state` reports.
#[derive(Clone, Debug)]
pub struct ContainerState {
    /// Lifecycle state.
    pub status: ContainerStatus,
    /// Host pid of the init process (0 once it has gone).
    pub pid: u32,
}

/// A handle on one runtime binary and its state directory.
#[derive(Clone, Debug)]
pub struct Runtime {
    bin: PathBuf,
    kind: RuntimeKind,
    root: PathBuf,
    timeout: Duration,
}

struct Output {
    ok: bool,
    stdout: String,
    stderr: String,
}

/// Rejects ids that could be mistaken for options or path components.
pub fn valid_container_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 100
        && !id.starts_with(['-', '.'])
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

impl Runtime {
    /// Builds a handle; `root` is the runtime's private state directory.
    pub fn new(cfg: &RuntimeConfig, root: PathBuf) -> Runtime {
        Runtime {
            bin: cfg.binary.clone(),
            kind: cfg.kind,
            root,
            timeout: cfg.command_timeout,
        }
    }

    /// The command-line family.
    pub fn kind(&self) -> RuntimeKind {
        self.kind
    }

    fn command(&self) -> Command {
        let mut c = Command::new(&self.bin);
        c.env_clear()
            .env(
                "PATH",
                "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            )
            .arg("--root")
            .arg(&self.root)
            .stdin(Stdio::null());
        c
    }

    fn run(&self, mut cmd: Command, what: &'static str) -> Result<Output, OciError> {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| OciError::Runtime {
            op: what,
            detail: format!("cannot start {}: {e}", self.bin.display()),
        })?;
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(OciError::Runtime {
                        op: what,
                        detail: format!("timed out after {:?}", self.timeout),
                    });
                }
                Err(e) => {
                    return Err(OciError::Runtime {
                        op: what,
                        detail: e.to_string(),
                    })
                }
            }
        };
        let mut so = Vec::new();
        let mut se = Vec::new();
        if let Some(mut s) = child.stdout.take() {
            let _ = (&mut s).take(1 << 20).read_to_end(&mut so);
        }
        if let Some(mut s) = child.stderr.take() {
            let _ = (&mut s).take(1 << 16).read_to_end(&mut se);
        }
        Ok(Output {
            ok: status.success(),
            stdout: String::from_utf8_lossy(&so).into_owned(),
            stderr: String::from_utf8_lossy(&se).into_owned(),
        })
    }

    fn check(&self, id: &str) -> Result<(), OciError> {
        if valid_container_id(id) {
            Ok(())
        } else {
            Err(OciError::Invalid(format!(
                "container id {id:?} is not valid"
            )))
        }
    }

    /// First line of `--version`.
    pub fn version(&self) -> Result<String, OciError> {
        let mut c = Command::new(&self.bin);
        c.arg("--version");
        let o = self.run(c, "version")?;
        if !o.ok {
            return Err(OciError::Runtime {
                op: "version",
                detail: scrub(&o.stderr),
            });
        }
        Ok(o.stdout.lines().next().unwrap_or("").trim().to_string())
    }

    /// `create`: builds the namespaces and cgroup and leaves init waiting. The container's stdio
    /// is `log`, which is where init's capped diagnostics land.
    pub fn create(
        &self,
        id: &str,
        bundle: &Path,
        pid_file: &Path,
        log: &Path,
    ) -> Result<(), OciError> {
        self.check(id)?;
        let logf = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .map_err(|e| OciError::Io(format!("{}: {e}", log.display())))?;
        let logf2 = logf.try_clone()?;
        let mut c = self.command();
        c.arg("create")
            .arg("--bundle")
            .arg(bundle)
            .arg("--pid-file")
            .arg(pid_file)
            .arg(id);
        // The container inherits these descriptors, so run() must not replace them with pipes.
        let mut child = c
            .stdout(Stdio::from(logf))
            .stderr(Stdio::from(logf2))
            .spawn()
            .map_err(|e| OciError::Runtime {
                op: "create",
                detail: format!("cannot start {}: {e}", self.bin.display()),
            })?;
        let deadline = Instant::now() + self.timeout;
        let st = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(OciError::Runtime {
                        op: "create",
                        detail: "timed out".into(),
                    });
                }
            }
        };
        if st.success() {
            Ok(())
        } else {
            Err(OciError::Runtime {
                op: "create",
                detail: scrub(&tail(log, 1024)),
            })
        }
    }

    /// `start`.
    pub fn start(&self, id: &str) -> Result<(), OciError> {
        self.check(id)?;
        let mut c = self.command();
        c.arg("start").arg(id);
        let o = self.run(c, "start")?;
        if o.ok {
            Ok(())
        } else {
            Err(OciError::Runtime {
                op: "start",
                detail: scrub(&o.stderr),
            })
        }
    }

    /// `state`; `None` when the runtime does not know the container.
    pub fn state(&self, id: &str) -> Result<Option<ContainerState>, OciError> {
        self.check(id)?;
        let mut c = self.command();
        c.arg("state").arg(id);
        let o = self.run(c, "state")?;
        if !o.ok {
            let e = o.stderr.to_lowercase();
            if e.contains("does not exist") || e.contains("not found") || e.contains("no such") {
                return Ok(None);
            }
            return Err(OciError::Runtime {
                op: "state",
                detail: scrub(&o.stderr),
            });
        }
        let v: serde_json::Value =
            serde_json::from_str(&o.stdout).map_err(|e| OciError::Runtime {
                op: "state",
                detail: format!("unparseable output: {e}"),
            })?;
        let status = match v["status"].as_str().unwrap_or("") {
            "creating" => ContainerStatus::Creating,
            "created" => ContainerStatus::Created,
            "running" => ContainerStatus::Running,
            "stopped" => ContainerStatus::Stopped,
            "paused" => ContainerStatus::Paused,
            other => ContainerStatus::Other(scrub(other)),
        };
        Ok(Some(ContainerState {
            status,
            pid: v["pid"]
                .as_u64()
                .and_then(|p| u32::try_from(p).ok())
                .unwrap_or(0),
        }))
    }

    /// Sends SIGKILL to every process in the container, including ones the init did not start.
    pub fn kill_all(&self, id: &str) -> Result<(), OciError> {
        self.check(id)?;
        let mut c = self.command();
        c.args(["kill", "--all"]).arg(id).arg("KILL");
        let o = self.run(c, "kill")?;
        if o.ok {
            Ok(())
        } else {
            Err(OciError::Runtime {
                op: "kill",
                detail: scrub(&o.stderr),
            })
        }
    }

    /// `delete --force`: stops anything left and removes the runtime's state and the cgroup.
    pub fn delete(&self, id: &str) -> Result<(), OciError> {
        self.check(id)?;
        let mut c = self.command();
        c.args(["delete", "--force"]).arg(id);
        let o = self.run(c, "delete")?;
        if o.ok {
            return Ok(());
        }
        let e = o.stderr.to_lowercase();
        if e.contains("does not exist") || e.contains("not found") {
            Ok(())
        } else {
            Err(OciError::Runtime {
                op: "delete",
                detail: scrub(&o.stderr),
            })
        }
    }

    /// The command that runs a process definition inside a running container. Its exit status is
    /// the process's. The caller spawns and owns it.
    pub fn exec_command(&self, id: &str, process_json: &Path) -> Result<Command, OciError> {
        self.check(id)?;
        let mut c = self.command();
        c.arg("exec").arg("--process").arg(process_json).arg(id);
        c.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(c)
    }

    /// Ids of every container the runtime knows.
    pub fn list(&self) -> Result<Vec<String>, OciError> {
        let mut c = self.command();
        c.args(["list", "--format", "json"]);
        let o = self.run(c, "list")?;
        if !o.ok {
            return Err(OciError::Runtime {
                op: "list",
                detail: scrub(&o.stderr),
            });
        }
        let t = o.stdout.trim();
        if t.is_empty() || t == "null" {
            return Ok(Vec::new());
        }
        let v: serde_json::Value = serde_json::from_str(t).map_err(|e| OciError::Runtime {
            op: "list",
            detail: format!("unparseable output: {e}"),
        })?;
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c["id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// The same runtime with a shorter command deadline (for the kill path, which must not wait).
    #[must_use]
    pub fn with_timeout(&self, t: Duration) -> Runtime {
        Runtime {
            timeout: self.timeout.min(t),
            ..self.clone()
        }
    }
}

/// Spawns a prepared `exec` command in its own process group.
pub fn spawn_exec(mut cmd: Command) -> Result<Child, OciError> {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
    cmd.spawn().map_err(|e| OciError::Runtime {
        op: "exec",
        detail: e.to_string(),
    })
}

fn tail(path: &Path, n: usize) -> String {
    let b = fs::read(path).unwrap_or_default();
    let start = b.len().saturating_sub(n);
    String::from_utf8_lossy(&b[start..]).into_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn container_ids_cannot_be_options_or_paths() {
        assert!(valid_container_id("cmp_00112233445566778899aabbccddeeff"));
        for bad in [
            "", "-f", "--root", ".hidden", "a/b", "a b", "a;b", "a\nb", "../x",
        ] {
            assert!(!valid_container_id(bad), "{bad:?}");
        }
        assert!(!valid_container_id(&"a".repeat(101)));
    }

    #[test]
    fn a_missing_binary_is_an_error_not_a_panic() {
        let cfg = RuntimeConfig {
            binary: PathBuf::from("/nonexistent/runc"),
            kind: RuntimeKind::Runc,
            command_timeout: Duration::from_secs(1),
        };
        let rt = Runtime::new(&cfg, PathBuf::from("/tmp/none"));
        assert!(rt.version().is_err());
        assert!(rt.state("cmp_a").is_err());
        assert!(rt.state("-bad").is_err());
    }

    #[test]
    fn a_runtime_that_hangs_is_killed_at_the_deadline() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("slow");
        fs::write(&script, "#!/bin/sh\nsleep 30\n").unwrap();
        fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let cfg = RuntimeConfig {
            binary: script,
            kind: RuntimeKind::Runc,
            command_timeout: Duration::from_millis(300),
        };
        let rt = Runtime::new(&cfg, d.path().join("root"));
        let t = Instant::now();
        let e = rt.start("cmp_a").unwrap_err().to_string();
        assert!(e.contains("timed out"), "{e}");
        assert!(t.elapsed() < Duration::from_secs(5));
    }
}
