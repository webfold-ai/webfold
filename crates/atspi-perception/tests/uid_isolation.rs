#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Same-uid isolation: a workload in Computer A cannot `connect` to Computer B's display or
//! accessibility bus, because each Computer runs under a uid of its own. Landlock does not mediate
//! unix-socket connects, so the kernel's permission check on the socket is what refuses here.
//!
//! The probe is a real process inside A (python, under A's hardening and uid). It tries to connect
//! to B's X socket and B's accessibility bus socket, and to its own, and writes what the kernel said.
//! The gateway side (perception of A and B) is checked too: the gateway is root and still reaches both.

mod common;
use common::*;
use std::os::unix::fs::MetadataExt;
use std::time::Duration;

/// Connects to each path and records the errno (0 when the connect succeeded), then writes the
/// probe's uid and the results into `$HOME/probe.json`.
const PROBE: &str = r#"
import json, os, socket, sys
res = {}
for path in sys.argv[1:]:
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        s.connect(path)
        res[path] = 0
    except OSError as e:
        res[path] = e.errno
    finally:
        s.close()
with open(os.path.join(os.environ["HOME"], "probe.json"), "w") as f:
    json.dump({"uid": os.getuid(), "gid": os.getgid(), "res": res}, f)
"#;

fn bus_socket(c: &computer_session::Computer) -> String {
    c.a11y_address()
        .expect("the Computer has an accessibility bus")
        .strip_prefix("unix:path=")
        .expect("unix socket address")
        .to_string()
}

fn display_socket(c: &computer_session::Computer) -> String {
    c.x11_addr()
        .expect("the Computer has a display")
        .socket_path()
        .display()
        .to_string()
}

fn run_probe(
    stack: &Stack,
    a: &computer_session::Computer,
    targets: &[String],
) -> serde_json::Value {
    let mut args: Vec<String> = vec!["-c".into(), PROBE.into()];
    args.extend(targets.iter().cloned());
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let spec = computer_session::WorkloadSpec::new("/usr/bin/python3.12", &argv);
    a.exec(&spec).expect("the probe starts");
    let out = stack.session_dir(a).join("home").join("probe.json");
    let end = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(text) = std::fs::read_to_string(&out) {
            return serde_json::from_str(&text).expect("the probe wrote JSON");
        }
        assert!(std::time::Instant::now() < end, "the probe never reported");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_workload_cannot_connect_to_another_computers_display_or_bus() {
    require_stack!();
    let stack = Stack::new();
    let a = stack.computer("acme");
    let b = stack.computer("acme");

    // Per-Computer uids are in force (this test runs as the gateway's root). If the host cannot
    // switch uids, the report says so and the test skips with the reason.
    let uid_state = a.status().enforcement.uid.state;
    if uid_state != computer_session::enforcement::EnforcementState::Enforced {
        let why = a
            .status()
            .enforcement
            .uid
            .gaps
            .iter()
            .map(|g| g.to_string())
            .collect::<Vec<_>>()
            .join("; ");
        eprintln!("SKIPPED: uid isolation is {uid_state:?} on this host: {why}");
        return;
    }
    let a_uid = std::fs::metadata(stack.session_dir(&a)).unwrap().uid();
    let b_uid = std::fs::metadata(stack.session_dir(&b)).unwrap().uid();
    assert_ne!(a_uid, b_uid, "two Computers must not share a uid");
    assert_ne!(a_uid, 0, "a Computer must not run as root");

    let targets = vec![
        display_socket(&b),
        bus_socket(&b),
        display_socket(&a),
        bus_socket(&a),
    ];
    let v = run_probe(&stack, &a, &targets);

    eprintln!("probe report with private uids: {v}");
    assert_eq!(
        v["uid"].as_u64().unwrap(),
        u64::from(a_uid),
        "the probe runs as A's uid"
    );
    let res = &v["res"];
    let errno = |path: &str| res[path].as_i64().unwrap();
    // EACCES: the kernel refused the connect on the socket's permissions.
    let eacces = 13;
    assert_eq!(
        errno(&targets[0]),
        eacces,
        "A reached B's display socket: {v}"
    );
    assert_eq!(
        errno(&targets[1]),
        eacces,
        "A reached B's accessibility bus socket: {v}"
    );
    assert_eq!(
        errno(&targets[2]),
        0,
        "A could not reach its own display socket: {v}"
    );
    assert_eq!(
        errno(&targets[3]),
        0,
        "A could not reach its own bus socket: {v}"
    );

    // The gateway (root) still perceives both Computers' applications.
    let _app_a = stack.start_app(&a, "tkapp", 0);
    let _app_b = stack.start_app(&b, "tkapp", 0);
    for c in [&a, &b] {
        let p = atspi_perception::Perception::connect_address(
            &c.a11y_address().unwrap(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        let end = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let names: Vec<String> = p
                .applications()
                .await
                .unwrap()
                .into_iter()
                .map(|a| a.name)
                .collect();
            if names.iter().any(|n| n == "tkapp") {
                break;
            }
            assert!(
                std::time::Instant::now() < end,
                "gateway cannot see the application: {names:?}"
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    a.close("test");
    b.close("test");
}

/// The control: with private uids switched off, the same probe reaches B's sockets. So the refusal
/// above is the uid, not the paths, the cookie or Landlock.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_private_uids_the_same_connects_succeed() {
    require_stack!();
    let stack = Stack::new();
    let mut spec = stack.spec(true);
    spec.hardening.private_uid = computer_session::PrivateUid::Off;
    let a = stack.mgr.create(&tenant("acme"), &spec, None).unwrap();
    let b = stack.mgr.create(&tenant("acme"), &spec, None).unwrap();
    let targets = vec![display_socket(&b), bus_socket(&b)];
    let v = run_probe(&stack, &a, &targets);
    eprintln!("probe report without private uids: {v}");
    assert_eq!(v["res"][&targets[0]].as_i64().unwrap(), 0, "{v}");
    assert_eq!(v["res"][&targets[1]].as_i64().unwrap(), 0, "{v}");
    a.close("test");
    b.close("test");
}
