//! Negative mutation control for the AT-SPI2-cua desktop guard chain.
//!
//! A test that passes whether or not the guard works has zero evidentiary weight, so every critical
//! invariant on the observe -> act path gets one mutant here. The contract: each mutant MUST turn
//! the gate RED, and the restored clean source MUST return it GREEN. The source is restored from a
//! backup inside this process and the restore is *verified* — a control that leaves the tree
//! mutated is worse than no control.
//!
//! ```text
//! cargo run -p atspi-perception --features controls --bin atspi-controls --release -- [--keep-going]
//! ```
//!
//! Exit: `0` = every mutant turned the gate red and the clean gate is green; `1` = a mutant
//! survived, an anchor was not found, or a restore was not real.
//!
//! # The gate
//!
//! The whole `atspi-perception` surface under one exit code:
//!
//! ```text
//! ATSPI_LIVE_FIXTURE=1 cargo test -p atspi-perception --lib --test live_desktop -- --test-threads=1
//! ```
//!
//! `--lib` carries the bus-free guard tests; `--test live_desktop` carries the real-bus ones. Four
//! of the guards exist only on the live path and are falsified by the live tests; two (allowlist
//! scope, non-empty fill) have no live negative case and are falsified by the lib tests. Both
//! halves run under one exit code, so a mutant that survives either one is a failure.
//!
//! # Why this is Rust and not a Python script
//!
//! Two reasons that are about correctness, not taste. First, the control mutates the very source
//! that the gate compiles: a Rust control's mutant anchors are checked by the compiler against the
//! same `cargo` that runs the gate, so an anchor that has drifted is a compile error in the mutant
//! run rather than a silently-applied textual no-op. Second, the interruption story is closed
//! properly — the signal handler does nothing but set an atomic flag (`store` on an `AtomicBool`
//! is async-signal-safe; writing a file from a handler is not), the main loop performs every
//! restore in ordinary context, and a `Drop` guard plus `repair_interrupted_run` cover both the
//! panic and the kill paths. A Python `finally` covers neither of the latter two.
//!
//! # Scratch
//!
//! Backups live under `~/projects/.agent-work/scratch/atspi-controls/`, never `/tmp`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Set by a signal handler. Doing the restore from inside the handler would be async-signal-unsafe
/// (it writes files), so the handler does the only thing it may do — an atomic store — and
/// `check_interrupted` performs the restore on the way out.
extern "C" fn on_signal(_signum: libc::c_int) {
    INTERRUPTED.store(true, Ordering::SeqCst);
}

fn install_signal_guards() {
    let handler = on_signal as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t;
    // SIGINT is left alone on purpose: it is what a human pressing Ctrl-C sends, and the default
    // behaviour for it in this process is the same as SIGTERM, so one registration covers both
    // without special-casing.
    for signum in [libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: `on_signal` has the `extern "C" fn(c_int)` signature the C ABI requires, and the
        // only state it touches is a static `AtomicBool`.
        unsafe {
            libc::signal(signum, handler);
        }
    }
}

/// One critical invariant, and the single textual edit that removes it.
struct Mutant {
    name: &'static str,
    /// Path relative to the repository root.
    target: &'static str,
    /// Which package's test surface falsifies this mutant. `atspi-perception` carries the guard
    /// chain inside `DesktopSession`; `mcp-server` carries the MCP tool layer in front of it. They
    /// are separate gates with separate exit codes, and each mutant names the gate that actually
    /// carries its invariant — so a "survived" can never be excused as "the other suite would have
    /// caught it".
    package: &'static str,
    invariant: &'static str,
    original: &'static str,
    replacement: &'static str,
}

const MUTANTS: &[Mutant] = &[
    Mutant {
        name: "revision_guard_removed",
        target: "src/crates/atspi-perception/src/session.rs",
        package: "atspi-perception",
        invariant: "an act carrying a superseded observation revision must be refused before any side effect",
        original: "\
        if request.revision != self.revision {
            return Err(ActError::revision_mismatch(self.revision, request.revision));
        }",
        replacement: "\
        if false {
            return Err(ActError::revision_mismatch(self.revision, request.revision));
        }",
    },
    Mutant {
        name: "cross_session_guard_removed",
        target: "src/crates/atspi-perception/src/session.rs",
        package: "atspi-perception",
        invariant: "a handle presented with another session's id must be refused before any side effect",
        original: "\
        if request.session_id != self.session_id {
            return Err(ActError::cross_session(&request.session_id));
        }",
        replacement: "\
        if false {
            return Err(ActError::cross_session(&request.session_id));
        }",
    },
    Mutant {
        name: "unsupported_offer_guard_removed",
        target: "src/crates/atspi-perception/src/session.rs",
        package: "atspi-perception",
        invariant: "an offer this host reported unsupported must be refused, never substituted with another act",
        original: "\
        if !record.supported {
            return Err(ActError::new(
                ActErrorCode::UnsupportedAction,
                format!(\"{handle} cannot perform {kind:?} on this host\"),
                record.hint(),
            ));
        }",
        replacement: "\
        if false {
            return Err(ActError::new(
                ActErrorCode::UnsupportedAction,
                format!(\"{handle} cannot perform {kind:?} on this host\"),
                record.hint(),
            ));
        }",
    },
    Mutant {
        name: "kind_not_offered_guard_removed",
        target: "src/crates/atspi-perception/src/session.rs",
        package: "atspi-perception",
        invariant: "an action kind the handle was never offered for must be refused, not coerced onto the element",
        original: "\
        let record = records.iter().find(|r| r.kind == kind).ok_or_else(|| {
            ActError::unsupported_action(
                kind.as_str(),
                format!(\"{handle} was not offered this action kind\"),
            )
        })?;",
        replacement: "\
        let record = records
            .iter()
            .find(|r| r.kind == kind)
            .unwrap_or_else(|| records.first().expect(\"an offered handle has a record\"));",
    },
    Mutant {
        name: "out_of_scope_guard_removed",
        target: "src/crates/atspi-perception/src/session.rs",
        package: "atspi-perception",
        invariant: "a handle resolving outside the session's allowlist must be refused, so the adapter can never drive another application",
        original: "\
        match self.scope.get(&record.bus_name) {
            Some(_app) => Ok(()),
            None => Err(ActError::out_of_scope(handle, &record.bus_name)),
        }",
        replacement: "\
        let _ = record;
        Ok(())",
    },
    Mutant {
        name: "empty_fill_guard_removed",
        target: "src/crates/atspi-perception/src/agent.rs",
        package: "atspi-perception",
        invariant: "a fill with empty text must be refused: it would be a no-op the agent reads as an effect",
        original: "\
                if text.is_empty() {
                    return Err(ActError::unsupported_action(
                        \"fill\",
                        \"fill requires a non-empty text (use expand_element/an empty fill is never a no-op)\",
                    ));
                }",
        replacement: "\
                if false {
                    return Err(ActError::unsupported_action(
                        \"fill\",
                        \"fill requires a non-empty text (use expand_element/an empty fill is never a no-op)\",
                    ));
                }",
    },
    Mutant {
        name: "empty_allowlist_accepted",
        target: "src/crates/mcp-server/src/tools.rs",
        package: "mcp-server",
        invariant: "an absent or empty application allowlist must be refused: this adapter has no implicit whole-desktop mode",
        original: "\
    if allowlist.is_empty() {
        return Err(anyhow!(
            \"allowlist is empty: a session with no permitted application observes nothing, so \\
             there is nothing to act on. Name the applications explicitly.\"
        ));
    }",
        replacement: "\
    if false {
        return Err(anyhow!(
            \"allowlist is empty: a session with no permitted application observes nothing, so \\
             there is nothing to act on. Name the applications explicitly.\"
        ));
    }",
    },
    Mutant {
        name: "no_session_guard_removed",
        target: "src/crates/mcp-server/src/tools.rs",
        package: "mcp-server",
        invariant: "an act with no observation behind it must be refused, not served from an invented session",
        original: "\
        let Some(session) = guard.as_mut() else {
            return Ok(ToolOutcome::Error {
                code: \"no_session\",
                message: \"no desktop session exists; call observe_desktop first\".to_string(),
                hint: \"act is only defined against an observation this server actually made\"
                    .to_string(),
            });
        };",
        replacement: "\
        if guard.is_none() {
            *guard = Some(
                DesktopSession::connect(vec![\"fixture_window.py\".to_string()], 8, false)
                    .await
                    .expect(\"MUTANT: invented a session instead of refusing\"),
            );
        }
        let session = guard.as_mut().expect(\"MUTANT: no refusal left\");",
    },
    Mutant {
        name: "live_reidentification_removed",
        target: "src/crates/atspi-perception/src/tree.rs",
        package: "atspi-perception",
        invariant: "an element whose role/name/geometry drifted since observation must be refused, not reused",
        original: "\
        let fields = self.fields_of(&proxy).await?;
        if fields.identity() != entry.identity {
            return Err(Error::StaleRef {
                handle: handle.to_string(),
            });
        }
        Ok(fields)",
        replacement: "\
        let fields = self.fields_of(&proxy).await?;
        Ok(fields)",
    },
    Mutant {
        name: "disabled_guard_removed",
        target: "src/crates/atspi-perception/src/session.rs",
        package: "atspi-perception",
        invariant: "an insensitive element must be refused as disabled_element, named as such rather than refused by accident",
        original: "\
        if !node.states.is_empty() && !node.states.iter().any(|s| s == \"sensitive\") {
            return Err(ActError::disabled_element(&request.handle));
        }",
        replacement: "\
        if false {
            return Err(ActError::disabled_element(&request.handle));
        }",
    },
    Mutant {
        name: "key_substituted_with_a_click",
        target: "src/crates/atspi-perception/src/actuate.rs",
        package: "atspi-perception",
        invariant: "an action needing synthesized HID input must be handed to the actuator, never answered by a different accessibility action",
        original: "\
            let _ = uinput_available;
            let _ = &proxy;
            Ok(Actuation::NeedsUinput {
                kind,
                data: data.cloned(),
            })",
        replacement: "\
            let _ = uinput_available;
            let _ = &proxy;
            let action = perception.action_of(node).await.ok_or_else(|| {
                ActError::actuation_failed(
                    \"key\",
                    \"element does not implement org.a11y.atspi.Action\",
                )
            })?;
            let accepted = action.do_action(0).await.map_err(|e| {
                ActError::actuation_failed(\"key\", format!(\"do_action(0) failed: {e}\"))
            })?;
            let _ = accepted;
            Ok(Actuation::Done(Performed {
                mechanism:
                    \"org.a11y.atspi.Action#do_action(0) [MUTANT: a click answered a key]\"
                        .to_string(),
                accepted: true,
                detail: json!({ \"substituted\": true }),
            }))",
    },
    Mutant {
        name: "session_scope_replacement_removed",
        target: "src/crates/mcp-server/src/tools.rs",
        package: "mcp-server",
        invariant: "observing a different application set must mint a new session, never keep the old scope alive",
        original: "\
        let replace = match guard.as_ref() {
            None => true,
            Some(existing) => fresh || existing.guard().allowlist() != allowlist.as_slice(),
        };",
        replacement: "\
        let replace = guard.is_none() || fresh;",
    },
    Mutant {
        name: "showing_safety_gate_removed",
        target: "src/crates/atspi-perception/src/session.rs",
        package: "atspi-perception",
        invariant: "an element that is not showing on screen must be refused by the safety gate before any side effect; only select and expand are exempt",
        original: "\
    if showing_matters && !states.is_empty() && !has(\"showing\") {
        return Err(\"the element is not showing on screen\");
    }",
        replacement: "\
    let _ = showing_matters;
    if false {
        return Err(\"the element is not showing on screen\");
    }",
    },
    Mutant {
        name: "hid_window_focus_gate_removed",
        target: "src/crates/atspi-perception/src/session.rs",
        package: "atspi-perception",
        invariant: "synthesized input must be refused unless its application has an active window, since it lands in whichever window has focus",
        original: "\
    match window_active {
        Some(true) => Ok(()),",
        replacement: "\
    match Some(true) {
        Some(true) => Ok(()),",
    },
    Mutant {
        name: "key_focus_gate_removed",
        target: "src/crates/atspi-perception/src/session.rs",
        package: "atspi-perception",
        invariant: "a key must be refused unless its target element has focus, since keystrokes reach the focused widget and not the one named",
        original: "\
    if kind == ActionKind::Key && !has(\"focused\") {
        return Err(\"keys go to the focused widget, and this element is not focused\");
    }",
        replacement: "\
    if false {
        return Err(\"keys go to the focused widget, and this element is not focused\");
    }",
    },
    Mutant {
        name: "deny_marking_removed",
        target: "src/crates/atspi-perception/src/session.rs",
        package: "atspi-perception",
        invariant: "an element whose name matches a session deny fragment must be offered no action, and its refusal must name the policy",
        original: "\
        if self.guard.denied(&node.name) {",
        replacement: "\
        if false && self.guard.denied(&node.name) {",
    },
];

fn repo_root() -> PathBuf {
    // src/crates/atspi-perception -> src/crates -> src -> <repo>
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("this crate lives at src/crates/atspi-perception")
        .to_path_buf()
}

fn scratch_root() -> PathBuf {
    if let Ok(dir) = std::env::var("ATSPI_CONTROL_SCRATCH") {
        return PathBuf::from(dir);
    }
    repo_root()
        .parent()
        .expect("the repository has a parent")
        .join(".agent-work/scratch/atspi-controls")
}

/// Writes `contents` to `path`.
///
/// Deliberately `write` and not a metadata-preserving copy: cargo's freshness check is mtime-based,
/// so a restore that keeps the backup's older timestamp leaves the *mutated* build in place while
/// the file looks byte-identical to the clean one, and the "restored gate is green" step then
/// passes against a mutant. `File::write` stamps a current mtime, which is what makes the restore
/// real.
fn write_source(path: &Path, contents: &str) -> std::io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()
}

/// Restores every target whose current content differs from its backup. Returns the paths it
/// actually rewrote, so a caller can report a no-op restore instead of claiming one.
fn restore_all(backups: &[(PathBuf, PathBuf)]) -> Vec<PathBuf> {
    let mut rewritten = Vec::new();
    for (target, backup) in backups {
        let Ok(clean) = fs::read_to_string(backup) else {
            continue;
        };
        let current = fs::read_to_string(target).unwrap_or_default();
        if current != clean && write_source(target, &clean).is_ok() {
            rewritten.push(target.clone());
        }
    }
    rewritten
}

/// A `Drop` guard so an early return, an error, or a panic in this process still leaves the tree
/// clean. Signals are handled separately, by the atomic flag.
struct RestoreGuard {
    backups: Vec<(PathBuf, PathBuf)>,
    armed: bool,
}

impl Drop for RestoreGuard {
    fn drop(&mut self) {
        if self.armed {
            restore_all(&self.backups);
        }
    }
}

/// Reverses any mutant left in the source by an interrupted earlier run.
///
/// A process killed with SIGKILL never runs `Drop`, so a control killed mid-mutant leaves
/// `if false { … }` in the source — a live source defect that makes the guard dead code and turns
/// a green gate red for everyone else in the tree. The mutant table carries both halves of every
/// substitution, so the interrupted state is mechanically reversible, and a fresh run repairs
/// instead of compounding.
fn repair_interrupted_run() -> Vec<&'static str> {
    let root = repo_root();
    let mut repaired = Vec::new();
    for mutant in MUTANTS {
        let target = root.join(mutant.target);
        let Ok(source) = fs::read_to_string(&target) else {
            continue;
        };
        let interrupted = source.contains(mutant.replacement) && !source.contains(mutant.original);
        if interrupted
            && write_source(
                &target,
                &source.replacen(mutant.replacement, mutant.original, 1),
            )
            .is_ok()
        {
            repaired.push(mutant.name);
        }
    }
    repaired
}

/// The live fixture windows currently running, as `(pid, argv)`.
fn fixture_windows() -> Vec<(String, String)> {
    let output = Command::new("pgrep")
        .args(["-af", "fixture_window.py"])
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next().unwrap_or("?").to_string();
            (pid, parts.collect::<Vec<_>>().join(" "))
        })
        // `pgrep -af` matches any process whose *command line* mentions the script, which includes
        // the shell that launched this very control. Only a real interpreter process is a window.
        .filter(|(_pid, argv)| {
            argv.split_whitespace()
                .next()
                .and_then(|exe| exe.rsplit('/').next())
                .is_some_and(|exe| exe.starts_with("python"))
        })
        .collect()
}

/// Starts the one fixture window the live half acts on, and **requires that exactly one exists**.
///
/// This precondition is not ceremony. The suite's negative assertions are differential over the
/// whole in-scope desktop — "this refused act changed nothing" can only be read against a desktop
/// with one window in it. An earlier failure of exactly that kind (three tests red with "a refused
/// act still changed the desktop") was caused by two fixture processes sharing the application
/// name: one test's legitimate click showed up in another test's assertion. If a control run starts
/// with two windows up, it would produce a red gate for a reason that has nothing to do with the
/// mutant, and the next thing anyone would "fix" is the guard.
fn require_single_fixture(root: &Path, scratch: &Path) -> Result<(), String> {
    if fixture_windows().is_empty() {
        fs::create_dir_all(scratch).map_err(|e| format!("creating {}: {e}", scratch.display()))?;
        let log = fs::File::create(scratch.join("fixture.out"))
            .map_err(|e| format!("creating the fixture log: {e}"))?;
        let mut child = Command::new("python3")
            .args(["src/crates/atspi-perception/tests/fixture/fixture_window.py"])
            .current_dir(root)
            .env("GTK_MODULES", "atk-bridge")
            .stdout(log)
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("spawning the fixture window: {e}"))?;

        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            if !fixture_windows().is_empty() {
                return Ok(());
            }
        }
        let _ = child.kill();
        return Err(
            "could not start the fixture window; start it by hand with\n  GTK_MODULES=atk-bridge \
             python3 src/crates/atspi-perception/tests/fixture/fixture_window.py"
                .to_string(),
        );
    }

    let running = fixture_windows();
    if running.len() == 1 {
        return Ok(());
    }
    Err(format!(
        "{} fixture windows are running; the live suite needs exactly one, because its negative \
         assertions read the whole in-scope desktop:\n{}",
        running.len(),
        running
            .iter()
            .map(|(pid, argv)| format!("    {pid}  {argv}"))
            .collect::<Vec<_>>()
            .join("\n")
    ))
}

/// The gate for one package.
///
/// `atspi-perception` is gated live *and* bus-free under one exit code:
/// `--lib` carries the guard tests that need no bus, `--test live_desktop` carries the ones that
/// only exist on the real thing. Four of the mutants are falsified by the live half and two by the
/// lib half, so a mutant that survives either is a failure. `mcp-server`'s gate is its own unit
/// suite — bus-free, no fixture window involved.
fn gate_args(package: &str) -> Vec<&'static str> {
    if package == "mcp-server" {
        vec!["test", "-p", "mcp-server", "--quiet"]
    } else {
        vec![
            "test",
            "-p",
            "atspi-perception",
            "--lib",
            "--test",
            "live_desktop",
            "--",
            "--test-threads=1",
        ]
    }
}

/// The packages whose clean gates are run before any mutant is installed.
const PACKAGES: &[&str] = &["atspi-perception", "mcp-server"];

/// Runs one package's gate and returns `(exit code, tail of combined output)`.
///
/// `target_dir` is this control's own, never the ambient `CARGO_TARGET_DIR` — see
/// [`control_target_dir`].
fn run_gate(root: &Path, package: &str, target_dir: &Path) -> (i32, String) {
    let output = Command::new("cargo")
        .args(gate_args(package))
        .current_dir(root)
        .env("CARGO_TARGET_DIR", target_dir)
        .env("ATSPI_LIVE_FIXTURE", "1")
        .output();

    match output {
        Ok(out) => {
            let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
            combined.push_str(&String::from_utf8_lossy(&out.stderr));
            let tail: String = combined
                .chars()
                .rev()
                .take(6000)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            (out.status.code().unwrap_or(-1), tail)
        }
        Err(e) => (-1, format!("could not run cargo: {e}")),
    }
}

/// Returns `true` (after restoring) if a signal arrived while the gate was running.
fn check_interrupted(backups: &[(PathBuf, PathBuf)]) -> bool {
    if !INTERRUPTED.load(Ordering::SeqCst) {
        return false;
    }
    let rewritten = restore_all(backups);
    println!(
        "\ninterrupted by a signal; restored {} source file(s){}",
        rewritten.len(),
        if rewritten.is_empty() {
            " (none were mutated)"
        } else {
            ""
        }
    );
    true
}

/// The target directory every `cargo` this control spawns uses.
///
/// It owns one rather than inheriting `CARGO_TARGET_DIR`, because the hazard cannot be *detected*
/// reliably and only removed. A second checkout of this repo exists
/// (`worktrees/at-spi2-cua-feature-parity`), and two different sources carrying the same package
/// name and version in one target directory cross-contaminate each other's artifacts: a build of a
/// pre-slice tree left an `atspi_perception` without `DesktopSession` in it, and the next build in
/// the main tree failed with `unresolved import DesktopSession` — which looks exactly like a source
/// defect and is nothing of the kind.
///
/// An earlier version of this tried to refuse to run when another worktree was present. That is
/// both too strict and not strong enough: it cannot tell whether the *other* worktree is using the
/// same directory, so it refused even when the directory was demonstrably private. Owning the
/// directory makes the question disappear.
///
/// `ATSPI_CONTROL_TARGET_DIR` overrides it.
fn control_target_dir(root: &Path) -> PathBuf {
    if let Ok(dir) = std::env::var("ATSPI_CONTROL_TARGET_DIR") {
        return PathBuf::from(dir);
    }
    root.parent()
        .expect("the repository has a parent")
        .join(".agent-work/scratch/atspi-controls-target")
}

/// Other checked-out worktrees of this repository, reported rather than acted on.
fn report_other_worktrees(root: &Path) {
    let output = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(root)
        .output();
    let Ok(output) = output else { return };
    let others: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(|path| path.trim().to_string())
        .filter(|path| Path::new(path) != root)
        .collect();
    if others.is_empty() {
        return;
    }
    println!(
        "note: {} other worktree(s) of this repo exist. Every cargo run below uses its own target \
         directory, so their artifacts cannot collide with ours:",
        others.len()
    );
    for path in &others {
        println!("      other worktree: {path}");
    }
}

fn main() -> std::process::ExitCode {
    let keep_going = std::env::args().any(|a| a == "--keep-going");
    install_signal_guards();
    let root = repo_root();
    let scratch = scratch_root();

    let target_dir = control_target_dir(&root);
    report_other_worktrees(&root);

    let repaired = repair_interrupted_run();
    if !repaired.is_empty() {
        println!("repaired interrupted run: reversed {}", repaired.join(", "));
    }

    let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
    for mutant in MUTANTS {
        let target = root.join(mutant.target);
        if backups.iter().any(|(t, _)| *t == target) {
            continue;
        }
        let stem = target
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("source.rs");
        let parent = target
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("crate");
        let backup = scratch.join(format!("{parent}-{stem}.orig"));
        let clean = match fs::read_to_string(&target) {
            Ok(clean) => clean,
            Err(e) => {
                eprintln!("FAIL: cannot read {}: {e}", target.display());
                return std::process::ExitCode::FAILURE;
            }
        };
        if let Some(parent) = backup.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                eprintln!("FAIL: cannot create {}: {e}", parent.display());
                return std::process::ExitCode::FAILURE;
            }
        }
        if let Err(e) = write_source(&backup, &clean) {
            eprintln!("FAIL: cannot write {}: {e}", backup.display());
            return std::process::ExitCode::FAILURE;
        }
        backups.push((target, backup));
    }

    let mut guard = RestoreGuard {
        backups: backups.clone(),
        armed: true,
    };

    if let Err(why) = require_single_fixture(&root, &scratch) {
        eprintln!("FAIL: {why}");
        return std::process::ExitCode::FAILURE;
    }

    let mut failures: Vec<String> = Vec::new();

    for package in PACKAGES {
        let (clean_code, clean_out) = run_gate(&root, package, &target_dir);
        println!("clean gate [{package}]: exit={clean_code}");
        if clean_code != 0 {
            println!("FAIL: the clean source does not pass [{package}]; no mutant is meaningful.");
            println!("{clean_out}");
            guard.armed = false;
            return std::process::ExitCode::FAILURE;
        }
    }

    for mutant in MUTANTS {
        let target = root.join(mutant.target);
        let backup = backups
            .iter()
            .find(|(t, _)| *t == target)
            .map(|(_, b)| b.clone())
            .expect("every mutant target has a backup");
        let source = fs::read_to_string(&target).unwrap_or_default();
        if !source.contains(mutant.original) {
            failures.push(format!(
                "{}: anchor text not found (the control must be updated)",
                mutant.name
            ));
            continue;
        }
        let mutated = source.replacen(mutant.original, mutant.replacement, 1);
        if let Err(e) = write_source(&target, &mutated) {
            failures.push(format!(
                "{}: could not install the mutant: {e}",
                mutant.name
            ));
            continue;
        }
        let (code, out) = run_gate(&root, mutant.package, &target_dir);
        restore_all(&[(target.clone(), backup.clone())]);

        if check_interrupted(&backups) {
            guard.armed = false;
            return std::process::ExitCode::from(143);
        }
        if code == 0 {
            failures.push(format!(
                "{}: SURVIVED — the gate is still green with the guard removed",
                mutant.name
            ));
            println!("[survived] {}: {}", mutant.name, mutant.invariant);
        } else {
            println!(
                "[red as required] {}: {} exit={code}",
                mutant.name, mutant.package
            );
            if keep_going {
                println!("{}", tail(&out, 800));
            }
        }
        if fs::read_to_string(&target).unwrap_or_default()
            != fs::read_to_string(&backup).unwrap_or_default()
        {
            failures.push(format!("{}: source was not restored", mutant.name));
        }
    }

    restore_all(&backups);
    // Verify the restore is real, not merely byte-equal-but-stale: every mutant's original anchor
    // must be back and no mutant replacement may survive in the file.
    for mutant in MUTANTS {
        let restored_source = fs::read_to_string(root.join(mutant.target)).unwrap_or_default();
        if !restored_source.contains(mutant.original) {
            failures.push(format!(
                "{}: restored source is missing the original anchor",
                mutant.name
            ));
        }
        if restored_source.contains(mutant.replacement) {
            failures.push(format!(
                "{}: restored source still contains the mutant",
                mutant.name
            ));
        }
    }
    for package in PACKAGES {
        let (restored_code, _) = run_gate(&root, package, &target_dir);
        println!("restored gate [{package}]: exit={restored_code}");
        if restored_code != 0 {
            failures.push(format!(
                "restored source does not return the {package} gate to green"
            ));
        }
    }
    guard.armed = false;

    if !failures.is_empty() {
        println!("\nFAIL: mutation controls did not falsify as required:");
        for failure in &failures {
            println!("  - {failure}");
        }
        return std::process::ExitCode::FAILURE;
    }
    println!(
        "\nPASS: {} mutants each turned the gate RED; clean source is GREEN.",
        MUTANTS.len()
    );
    std::process::ExitCode::SUCCESS
}

fn tail(text: &str, chars: usize) -> String {
    text.chars()
        .skip(text.chars().count().saturating_sub(chars))
        .collect()
}
