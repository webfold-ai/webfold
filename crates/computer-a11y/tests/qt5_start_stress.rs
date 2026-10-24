#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Qt 5 on Wayland: 200 consecutive starts under CPU load, each one must end registered on the
//! accessibility bus. The backend's registration check (`exec_until_registered`) restarts a start
//! that does not register; this test counts the first-try misses and the restarts, and requires
//! that no start ends unregistered. It is ignored by default (it takes minutes):
//!
//!     cargo test -p computer-a11y --test qt5_start_stress -- --ignored --nocapture

mod common;
use common::toolkit::Toolkit;
use common::*;
use computer_session::a11y::{exec_until_registered, RegistrationPolicy};
use std::process::{Child, Command, Stdio};

/// Starts per phase: 200 unless `QT5_STRESS_STARTS` says otherwise (a shorter run for a partial measurement).
fn starts() -> usize {
    std::env::var("QT5_STRESS_STARTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200)
}

/// Busy processes that keep every CPU at work for the duration of the test.
struct Load(Vec<Child>);

impl Load {
    fn start() -> Load {
        let n = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        let kids = (0..n)
            .filter_map(|_| {
                Command::new("/bin/sh")
                    .args(["-c", "while :; do :; done"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok()
            })
            .collect();
        Load(kids)
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        for k in &mut self.0 {
            let _ = k.kill();
            let _ = k.wait();
        }
    }
}

/// One phase: `STARTS` fresh Computers, each started with `policy`. Returns the starts that did not
/// register on the first try, the restarts the backend made, and the starts that never registered.
fn phase(policy: RegistrationPolicy, label: &str) -> (usize, usize, Vec<String>) {
    let mut first_try_misses = 0usize;
    let mut restarts = 0usize;
    let mut unregistered = Vec::new();
    for i in 1..=starts() {
        let stack = Stack::with_sway();
        let c = stack.computer_for(Toolkit::Qt5, "acme");
        let spec = qt5_spec(&stack, &c);
        match exec_until_registered(&c, &spec, "tkapp", policy) {
            Ok((_, 1)) => {}
            Ok((_, starts)) => {
                first_try_misses += 1;
                restarts += usize::try_from(starts - 1).unwrap();
            }
            Err(e) => {
                first_try_misses += 1;
                unregistered.push(format!("start {i}: {e}"));
            }
        }
        c.close("test");
        if i % 5 == 0 {
            eprintln!(
                "{label} {i}/{}: first-try misses {first_try_misses}, restarts {restarts}, never registered {}",
                starts(),
                unregistered.len()
            );
        }
    }
    (first_try_misses, restarts, unregistered)
}

/// Two phases under the same CPU load: without the restart loop (one start each, a miss is final),
/// then with the backend's bounded restart loop. The loop is a mitigation (see
/// docs/computers/a11y.md); the test requires that every start ends registered within its bound.
#[test]
#[ignore = "takes many minutes; run with --ignored"]
fn qt5_on_wayland_registers_on_every_one_of_200_starts_under_load() {
    if let Err(why) = Toolkit::Qt5.available() {
        eprintln!("SKIPPED: {why}");
        return;
    }
    if !std::path::Path::new("/usr/bin/sway").is_file() {
        eprintln!("SKIPPED: sway is not installed");
        return;
    }
    let _load = Load::start();
    let no_loop = RegistrationPolicy {
        attempts: 1,
        ..RegistrationPolicy::default()
    };
    if std::env::var("QT5_STRESS_ONLY_LOOP").is_err() {
        let (miss_no_loop, _, lost) = phase(no_loop, "without the loop");
        eprintln!(
            "WITHOUT the restart loop: {} starts, {miss_no_loop} did not register on the first start ({} never did)",
            starts(),
            lost.len()
        );
    }
    let (misses, restarts, unregistered) = phase(RegistrationPolicy::default(), "with the loop");
    eprintln!(
        "WITH the restart loop: {} starts, {misses} first-try misses, {restarts} restarts, {} never registered",
        starts(),
        unregistered.len()
    );
    assert!(unregistered.is_empty(), "{unregistered:#?}");
}

/// The Qt 5 fixture started the way the toolkit scenario starts it.
fn qt5_spec(stack: &Stack, c: &computer_session::Computer) -> computer_session::WorkloadSpec {
    let sd = stack.session_dir(c);
    let home = sd.join("home");
    let script = home.join("qt_fixture.py");
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/qt_fixture.py"),
        &script,
    )
    .unwrap();
    let state = sd.join("tmp").join("tkapp.json");
    let args = [
        script.to_str().unwrap(),
        "--qt",
        "5",
        "--name",
        "tkapp",
        "--state",
        state.to_str().unwrap(),
    ];
    let mut w = computer_session::WorkloadSpec::new(PYTHON, &args);
    w.env = vec![
        (
            "XDG_RUNTIME_DIR".into(),
            computer_session::wm::wayland_runtime_dir(&stack.root, c.id())
                .to_string_lossy()
                .into_owned(),
        ),
        (
            "WAYLAND_DISPLAY".into(),
            computer_session::wm::WAYLAND_SOCKET.into(),
        ),
        ("QT_QPA_PLATFORM".into(), "wayland".into()),
    ];
    w
}
