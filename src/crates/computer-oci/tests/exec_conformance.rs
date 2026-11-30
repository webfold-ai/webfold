#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The headless container exec tier against a real runtime: the `computer-exec` conformance suite, plus the
//! properties that only a real container can show (nothing left behind, limits enforced by the kernel).
//!
//! Needs root, cgroups and `runc` like the rest of the container tier. `COMPUTER_OCI_REQUIRE=1` makes a skip a
//! failure. Run with `--test-threads=1`: every test builds its own backend, and two backends do not share
//! an id-range allocator.

mod support;

use computer_exec::conformance::Fixtures;
use computer_exec::{
    EventLog, ExecBackend, ExecContext, ExecEventBody, ExecId, ExecRequest, LogConfig,
};
use computer_oci::{HostClosure, OciBackend, OciConfig, OciExecBackend};
use std::sync::Arc;
use std::time::Duration;
use support::*;

/// What a headless exec needs inside the rootfs, beside what `support::closure()` already carries.
fn exec_closure() -> HostClosure {
    closure()
        .binary("/bin/cat", "/bin/cat")
        .binary("/bin/sleep", "/bin/sleep")
        .binary("/usr/bin/yes", "/usr/bin/yes")
        .binary("/usr/bin/tail", "/usr/bin/tail")
        .binary("/usr/bin/head", "/usr/bin/head")
        .binary("/usr/bin/tr", "/usr/bin/tr")
        .binary("/usr/bin/cut", "/usr/bin/cut")
        .binary("/usr/bin/grep", "/usr/bin/grep")
        .binary("/usr/bin/id", "/usr/bin/id")
        .binary("/usr/bin/ls", "/usr/bin/ls")
}

fn config_for(base: &std::path::Path) -> OciConfig {
    let mut cfg = OciConfig::new(base.to_path_buf(), Arc::new(exec_closure()));
    cfg.rootfs_cache = Some(rootfs_cache());
    runtime_from_env(&mut cfg);
    cfg
}

/// A backend over a fresh base directory, or `None` (with the reason printed) where the host cannot run it.
/// The directory lives under cargo's own target tmp, not a system temp directory.
fn backend(test: &str) -> Option<(OciExecBackend, tempfile::TempDir)> {
    if !can_run(test) {
        return None;
    }
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(&root).unwrap();
    let base = tempfile::Builder::new()
        .prefix("tx")
        .tempdir_in(root)
        .unwrap();
    let b = OciBackend::new(config_for(&base.path().join("s"))).unwrap();
    Some((b.exec_backend(), base))
}

/// argv for a container: `/bin/sh -c` scripts and a few coreutils.
struct ContainerFixtures;

fn sh(script: &str) -> ExecRequest {
    ExecRequest::new(&["/bin/sh", "-c", script])
}

impl Fixtures for ContainerFixtures {
    fn echo(&self, input: &[u8]) -> Option<ExecRequest> {
        let mut r = ExecRequest::new(&["/bin/cat"]);
        r.stdin = input.to_vec();
        Some(r)
    }
    fn exit_code(&self, code: i32) -> Option<ExecRequest> {
        Some(sh(&format!("exit {code}")))
    }
    fn mixed(&self) -> Option<ExecRequest> {
        // Two pipes carry no timestamps, so the writes are separated in time (see the module docs of
        // `backend::exec`: between streams the order is the order observed).
        Some(sh(
            "printf one; /bin/sleep 0.2; printf two >&2; /bin/sleep 0.2; printf three",
        ))
    }
    fn spin(&self) -> Option<ExecRequest> {
        Some(ExecRequest::new(&["/bin/sleep", "3600"]))
    }
    fn flood(&self) -> Option<ExecRequest> {
        Some(ExecRequest::new(&["/usr/bin/yes"]))
    }
    fn memory_hog(&self, limit_mib: u32) -> Option<ExecRequest> {
        // `tail` on a file with no newlines buffers without bound.
        let mut r = ExecRequest::new(&["/usr/bin/tail", "/dev/zero"]);
        r.limits.memory_mib = Some(limit_mib);
        Some(r)
    }
    fn state_probe(&self, tag: &str) -> Option<ExecRequest> {
        // `/scratch` is the exec's writable scratch; it must not outlive the exec.
        Some(ExecRequest::new(&[
            "/bin/sh",
            "-c",
            "if [ -f /scratch/tag ]; then cat /scratch/tag; else printf none; fi; printf %s \"$0\" > /scratch/tag",
            tag,
        ]))
    }
}

macro_rules! conformance_test {
    ($name:ident, $check:path) => {
        #[test]
        fn $name() {
            let Some((b, _base)) = backend(stringify!($name)) else {
                return;
            };
            match $check(
                &b,
                &ContainerFixtures,
                computer_exec::conformance::Patience::default(),
            ) {
                Ok(_) => {}
                Err(e) => panic!("{e}"),
            }
        }
    };
}

conformance_test!(ordering, computer_exec::conformance::check_ordering);
conformance_test!(
    io_and_exit_codes,
    computer_exec::conformance::check_io_and_exit_codes
);
conformance_test!(output_cap, computer_exec::conformance::check_output_cap);
conformance_test!(cancellation, computer_exec::conformance::check_cancellation);
conformance_test!(timeout, computer_exec::conformance::check_timeout);
conformance_test!(memory_limit, computer_exec::conformance::check_memory_limit);
conformance_test!(
    no_state_bleed,
    computer_exec::conformance::check_no_state_bleed
);
conformance_test!(
    hostile_inputs,
    computer_exec::conformance::check_hostile_inputs
);
conformance_test!(
    concurrency_isolation,
    computer_exec::conformance::check_concurrency_isolation
);
conformance_test!(
    no_head_of_line_blocking,
    computer_exec::conformance::check_no_head_of_line_blocking
);

fn ctx() -> ExecContext {
    ExecContext {
        tenant: "t".into(),
        exec_id: ExecId::random().unwrap(),
        token_id: "tok".into(),
        computer: None,
        epoch: 0,
    }
}

fn run_to_end(b: &OciExecBackend, req: ExecRequest) -> Vec<ExecEventBody> {
    let log = EventLog::new(LogConfig::default());
    let h = b.start(&ctx(), req, log.clone()).unwrap();
    log.wait_done(Duration::from_secs(30))
        .expect("the exec finished");
    assert!(h.wait(Duration::from_secs(15)), "resources were released");
    let mut out = Vec::new();
    let mut seq = 0;
    loop {
        let r = log.read_from(seq, 64);
        if r.events.is_empty() {
            break;
        }
        for e in r.events {
            seq = e.seq + 1;
            out.push(e.body);
        }
    }
    out
}

fn stdout_of(ev: &[ExecEventBody]) -> String {
    let mut s = Vec::new();
    for e in ev {
        if let ExecEventBody::Stdout { data } = e {
            s.extend_from_slice(data);
        }
    }
    String::from_utf8_lossy(&s).into_owned()
}

#[test]
fn what_the_program_sees_is_a_hardened_headless_container() {
    let Some((b, _base)) = backend("what_the_program_sees") else {
        return;
    };
    let script = "id -u; grep -E '^(CapEff|NoNewPrivs|Seccomp):' /proc/self/status | tr '\\t' ' '; \
                  printf 'net:'; tail -n +3 /proc/net/dev | cut -d: -f1 | tr -d ' ' | tr '\\n' ','; echo";
    let ev = run_to_end(&b, sh(script));
    let out = stdout_of(&ev);
    assert!(
        out.starts_with("65532"),
        "runs as the unprivileged id: {out}"
    );
    assert!(
        out.contains("CapEff: 0000000000000000"),
        "no capabilities: {out}"
    );
    assert!(out.contains("NoNewPrivs: 1"), "no_new_privs: {out}");
    assert!(out.contains("Seccomp: 2"), "seccomp filter active: {out}");
    assert!(
        out.contains("net:lo,"),
        "default-deny egress: loopback only: {out}"
    );
    assert!(!out.contains("eth0"), "{out}");
}

#[test]
fn request_env_and_stdin_reach_the_program_and_nothing_is_left_behind() {
    let Some((b, base)) = backend("request_env_and_stdin") else {
        return;
    };
    let mut req = sh("printf '%s|%s|' \"$GREETING\" \"$(cat)\"");
    req.env.insert("GREETING".into(), "hello".into());
    req.stdin = b"from stdin".to_vec();
    let ev = run_to_end(&b, req);
    assert_eq!(stdout_of(&ev), "hello|from stdin|");
    assert!(
        matches!(ev.last(), Some(ExecEventBody::Exit { code: Some(0), .. })),
        "{ev:?}"
    );
    // The session directory and the container are gone once the exec has ended.
    let s = base.path().join("s");
    let left: Vec<String> = std::fs::read_dir(&s)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("cmp_"))
        .collect();
    assert!(left.is_empty(), "session directories left behind: {left:?}");
    let live = std::process::Command::new("runc")
        .args(["--root"])
        .arg(s.join("runtime"))
        .args(["list", "-q"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&live.stdout).trim().is_empty(),
        "containers left behind"
    );
}

#[test]
fn unsupported_requests_are_refused_up_front_without_starting_anything() {
    let Some((b, base)) = backend("unsupported_requests") else {
        return;
    };
    let log = EventLog::new(LogConfig::default());
    let mut display = ExecRequest::new(&["/bin/cat"]);
    display.display = true;
    let mut cwd = ExecRequest::new(&["/bin/cat"]);
    cwd.cwd = Some("/scratch".into());
    let mut profile = ExecRequest::new(&["/bin/cat"]);
    profile.profile = Some("net".into());
    let mut too_much = ExecRequest::new(&["/bin/cat"]);
    too_much.limits.memory_mib = Some(u32::MAX);
    for (what, r) in [
        ("display", display),
        ("cwd", cwd),
        ("profile", profile),
        ("memory above the ceiling", too_much),
    ] {
        assert!(
            b.start(&ctx(), r, log.clone()).is_err(),
            "{what} must be refused"
        );
    }
    assert!(
        log.read_from(0, 8).events.is_empty(),
        "a refused request emits nothing"
    );
    drop(base);
}

#[test]
fn an_exec_gets_exactly_the_egress_the_policy_names() {
    if !can_run("exec egress") {
        return;
    }
    let far = FarNet::start(&[8080, 9090]);
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(&root).unwrap();
    let base = tempfile::Builder::new()
        .prefix("tx")
        .tempdir_in(root)
        .unwrap();
    let mut cfg = config_for(&base.path().join("s"));
    cfg.egress.policy = serde_json::from_str(
        r#"{"mode":"allow_list","rules":[{"destination":"198.51.100.7","ports":[8080]}]}"#,
    )
    .unwrap();
    let b = OciBackend::new(cfg).unwrap().exec_backend();
    let ip = far.far_ip;
    let script = format!(
        "{PROBE} net --tcp {ip}:8080 --tcp {ip}:9090 --tcp 169.254.169.254:80 >/dev/null 2>&1; cat \"$HOME/probe-net.json\""
    );
    let ev = run_to_end(&b, sh(&script));
    let v: serde_json::Value = serde_json::from_str(&stdout_of(&ev))
        .unwrap_or_else(|e| panic!("the probe left no result ({e}): {ev:?}"));
    let allowed = &v[format!("tcp {ip}:8080")];
    assert_eq!(allowed["result"], "connected", "{v:#}");
    assert!(
        allowed["banner"].as_str().unwrap().starts_with("FAR-8080"),
        "{v:#}"
    );
    for blocked in [
        format!("tcp {ip}:9090"),
        "tcp 169.254.169.254:80".to_string(),
    ] {
        assert_eq!(v[&blocked]["result"], "failed", "{blocked}: {v:#}");
    }
    // Nothing of the plumbing outlives the exec.
    assert!(
        our_links().is_empty(),
        "veth left behind: {:?}",
        our_links()
    );
    assert!(
        our_tables().is_empty(),
        "nft table left behind: {:?}",
        our_tables()
    );
    drop(far);
}
