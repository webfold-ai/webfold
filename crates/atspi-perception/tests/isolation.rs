#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Computers do not see each other's accessibility trees.

mod common;
use atspi_perception::{ActionKind, Perception};
use common::*;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_computers_perception_cannot_see_another_computers_tree() {
    require_stack!();
    let stack = Stack::new();
    let a = stack.computer("acme");
    let b = stack.computer("globex");
    assert_ne!(a.a11y_address(), b.a11y_address());
    // Two applications with the SAME name, so only the bus can tell them apart.
    let app_a = stack.start_app(&a, "twin", 0);
    let app_b = stack.start_app(&b, "twin", 0);

    let mut sa = session_for(&a, "twin").await;
    let mut sb = session_for(&b, "twin").await;
    let oa = observe_until(&mut sa, Duration::from_secs(20), "Volume").await;
    let ob = observe_until(&mut sb, Duration::from_secs(20), "Volume").await;
    assert_eq!(oa.page.applications.len(), 1);
    assert_eq!(ob.page.applications.len(), 1);

    // Acting in A changes A's application and not B's.
    sa.act(
        &request(&oa, ActionKind::Perform, "button", "Press Me", None),
        None,
    )
    .await
    .unwrap();
    assert!(app_a.wait_state(Duration::from_secs(5), |v| v["clicks"] == 1));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(app_b.state()["clicks"], 0);
    let ob2 = sb.observe().await.unwrap();
    assert!(ob2.text.contains("clicks: 0"), "{}", ob2.text);

    // A differently named application in B is invisible to a session on A, whatever the allowlist.
    let _only_b = stack.start_app(&b, "onlyb", 0);
    let pa = Perception::connect_address(&a.a11y_address().unwrap(), METHOD_TIMEOUT)
        .await
        .unwrap();
    let pb = Perception::connect_address(&b.a11y_address().unwrap(), METHOD_TIMEOUT)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let names = |apps: Vec<atspi_perception::ApplicationEntry>| {
        let mut n: Vec<String> = apps.into_iter().map(|a| a.name).collect();
        n.sort();
        n
    };
    assert_eq!(names(pa.applications().await.unwrap()), vec!["twin"]);
    assert_eq!(
        names(pb.applications().await.unwrap()),
        vec!["onlyb", "twin"]
    );
    assert!(
        pa.find_by_name("Press Me", Some("button"))
            .await
            .unwrap()
            .len()
            == 1
    );
    let mut s_wrong = session_for(&a, "onlyb").await;
    let o = s_wrong.observe().await.unwrap();
    assert!(o.page.applications.is_empty() && o.actions.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_workload_cannot_be_pointed_at_another_computers_bus_through_its_spec() {
    require_stack!();
    let stack = Stack::new();
    let a = stack.computer("acme");
    let b = stack.computer("globex");
    let b_a11y = b.a11y_address().unwrap();
    let b_session = format!("unix:path={}", bus_dir(&b).join("s").display());
    // A caller tries to aim A's workload at B's buses (and to switch accessibility off).
    let app = stack.start_app_env(
        &a,
        "aimed",
        &[
            ("AT_SPI_BUS_ADDRESS", &b_a11y),
            ("DBUS_SESSION_BUS_ADDRESS", &b_session),
            ("NO_AT_BRIDGE", "1"),
        ],
    );
    let env = std::fs::read(format!("/proc/{}/environ", app.pid())).unwrap();
    let env = String::from_utf8_lossy(&env).to_string();
    let get = |k: &str| {
        env.split('\0')
            .find_map(|kv| kv.strip_prefix(&format!("{k}=")))
            .map(str::to_string)
    };
    // `AT_SPI_BUS_ADDRESS` is deliberately not exported (Qt 6 then skips the session bus and never
    // registers); a caller's value is stripped, and the address travels on the display instead.
    assert_eq!(get("AT_SPI_BUS_ADDRESS"), None);
    assert_eq!(
        root_property(&a, "AT_SPI_BUS").as_deref(),
        a.a11y_address().as_deref()
    );
    assert_eq!(
        get("DBUS_SESSION_BUS_ADDRESS").as_deref(),
        Some(format!("unix:path={}", bus_dir(&a).join("s").display()).as_str())
    );
    assert_eq!(get("NO_AT_BRIDGE").as_deref(), Some("0"));
    assert!(!env.contains(&bus_dir(&b).to_string_lossy().to_string()));

    // And it registered on A's bus, not B's.
    let mut sa = session_for(&a, "aimed").await;
    observe_until(&mut sa, Duration::from_secs(20), "Volume").await;
    let mut sb = session_for(&b, "aimed").await;
    assert!(sb.observe().await.unwrap().page.applications.is_empty());
}

/// A STRING property of the root window of `c`'s display.
fn root_property(c: &computer_session::Computer, name: &str) -> Option<String> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    let (conn, sn) = c.x11_addr()?.connect().ok()?;
    let root = conn.setup().roots[sn].root;
    let atom = conn
        .intern_atom(true, name.as_bytes())
        .ok()?
        .reply()
        .ok()?
        .atom;
    let reply = conn
        .get_property(false, root, atom, AtomEnum::STRING, 0, 1024)
        .ok()?
        .reply()
        .ok()?;
    String::from_utf8(reply.value).ok()
}

/// What a confined workload can reach of another Computer. The first two are enforced by Landlock
/// where the kernel has it; connecting to another Computer's socket is *not* stopped by Landlock
/// before ABI 9 and is only prevented here by the path being unguessable (128-bit id) and
/// unlistable. The result is printed so the document's claim can be checked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_confined_workload_can_reach_of_another_computers_bus() {
    require_stack!();
    let stack = Stack::new();
    let a = stack.computer("acme");
    let b = stack.computer("globex");
    let landlock = format!("{:?}", a.status().hardening.landlock);
    let b_dir = bus_dir(&b);
    let b_sock = b_dir.join("run").join("at-spi").join("bus");
    let script = format!(
        r#"
import json, os, socket, sys
out = {{}}
def attempt(name, fn):
    try:
        out[name] = fn()
    except Exception as e:
        out[name] = "ERR " + type(e).__name__
attempt("listdir", lambda: sorted(os.listdir({dir:?})))
attempt("read_conf", lambda: len(open({dir:?} + "/session.conf").read()))
attempt("list_root", lambda: len(os.listdir({root:?})))
attempt("write_dir", lambda: open({dir:?} + "/planted", "w").write("x"))
attempt("read_proc", lambda: open("/proc/{pid}/cmdline").read()[:20])
def conn():
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(3)
    s.connect({sock:?})
    s.sendall(b"\0AUTH EXTERNAL " + str(os.getuid()).encode().hex().encode() + b"\r\n")
    return s.recv(64).decode().strip()[:2]
attempt("connect", conn)
with open(sys.argv[1], "w") as f:
    json.dump(out, f)
"#,
        dir = b_dir.to_string_lossy(),
        root = stack.root.to_string_lossy(),
        sock = b_sock.to_string_lossy(),
        pid = a11y_daemon_pid(&b),
    );
    let sd = stack.session_dir(&a);
    let script_path = sd.join("home").join("probe.py");
    std::fs::write(&script_path, script).unwrap();
    let result = sd.join("tmp").join("probe.json");
    a.exec(&computer_session::WorkloadSpec::new(
        PYTHON,
        &[script_path.to_str().unwrap(), result.to_str().unwrap()],
    ))
    .unwrap();
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while !result.exists() {
        assert!(std::time::Instant::now() < end, "the probe did not finish");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let r: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&result).unwrap()).unwrap();
    eprintln!("Landlock: {landlock}\nprobe from Computer A against Computer B: {r}");
    if landlock.contains("Enforced") {
        for k in [
            "listdir",
            "read_conf",
            "list_root",
            "read_proc",
            "write_dir",
        ] {
            assert!(
                r[k].as_str()
                    .is_some_and(|s| s.starts_with("ERR PermissionError")),
                "{k} should be denied by Landlock, got {}",
                r[k]
            );
        }
    } else {
        eprintln!("Landlock is not enforced on this kernel; filesystem reach is not asserted");
    }
}
