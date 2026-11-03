#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The per-Computer accessibility bus on its own: privacy, authentication, other users, teardown,
//! stale-bus reaping. Needs `dbus-daemon`, `at-spi-bus-launcher` and `at-spi2-registryd` (no X).

mod common;
use common::*;
use atspi_perception::private_bus::{reap_stale, A11yBus, A11yConfig, A11yError};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

fn cfg(root: &Path) -> A11yConfig {
    A11yConfig::new(root.to_path_buf())
}

fn private_root() -> tempfile::TempDir {
    tempfile::Builder::new().prefix("bus").tempdir().unwrap()
}

fn sock_path(addr: &str) -> PathBuf {
    PathBuf::from(addr.strip_prefix("unix:path=").unwrap())
}

fn marker(bus: &A11yBus) -> String {
    format!("XDG_RUNTIME_DIR={}", bus.dir().join("run").display())
}

/// Sends one raw authentication line and returns the daemon's first reply line.
fn auth_reply(sock: &Path, line: &str) -> String {
    let mut s = UnixStream::connect(sock).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(b"\0").unwrap();
    s.write_all(format!("{line}\r\n").as_bytes()).unwrap();
    let mut buf = [0u8; 256];
    let n = s.read(&mut buf).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).trim().to_string()
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn a_bus_lives_in_a_private_directory_with_private_sockets() {
    require_stack!();
    let root = private_root();
    let bus = A11yBus::start(&cfg(root.path()), "one").unwrap();
    let dir = bus.dir().to_path_buf();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("run")), 0o700);
    assert_eq!(mode(&dir.join("home")), 0o700);
    assert_eq!(mode(&root.path().join(".a11y")), 0o700);
    for addr in [bus.session_address(), bus.a11y_address()] {
        let p = sock_path(addr);
        assert!(
            p.starts_with(&dir),
            "{} is outside {}",
            p.display(),
            dir.display()
        );
        assert_eq!(mode(&p), 0o600, "{}", p.display());
        assert_eq!(
            std::fs::metadata(&p).unwrap().uid(),
            rustix::process::geteuid().as_raw()
        );
    }
    assert_eq!(mode(&dir.join("session.conf")), 0o600);
    assert_eq!(mode(&dir.join("log")), 0o600);
    // The accessibility bus is not on the default `unix:dir=/tmp` the stock configuration names.
    assert!(!bus.a11y_address().contains("/tmp/dbus-"));
}

#[test]
fn the_helpers_listen_on_unix_paths_inside_the_directory_and_nowhere_else() {
    require_stack!();
    let root = private_root();
    let bus = A11yBus::start(&cfg(root.path()), "net").unwrap();
    let mut pids = bus.pids();
    pids.extend(procs_with_env(&marker(&bus)));
    pids.sort_unstable();
    pids.dedup();
    assert!(
        pids.len() >= 3,
        "expected session bus, launcher, accessibility bus and registry: {pids:?}"
    );
    let inet = inet_inodes();
    let unix = unix_sockets();
    let dir = bus.dir().to_string_lossy().to_string();
    let mut listening_paths = Vec::new();
    for pid in &pids {
        for inode in socket_inodes(*pid) {
            assert!(
                !inet.contains(&inode),
                "pid {pid} holds an inet socket ({inode})"
            );
            if let Some((_, listening, path)) = unix.iter().find(|(i, _, _)| *i == inode) {
                if *listening {
                    listening_paths.push(path.clone());
                }
            }
        }
    }
    assert_eq!(listening_paths.len(), 2, "{listening_paths:?}");
    for p in &listening_paths {
        assert!(
            p.starts_with(&dir),
            "listening outside the private directory: {p}"
        );
        assert!(!p.starts_with('@'), "abstract socket: {p}");
    }
}

#[test]
fn only_external_authentication_is_accepted_on_both_buses() {
    require_stack!();
    let root = private_root();
    let bus = A11yBus::start(&cfg(root.path()), "auth").unwrap();
    for addr in [bus.session_address(), bus.a11y_address()] {
        let sock = sock_path(addr);
        for line in [
            format!("AUTH ANONYMOUS {}", hex("anon")),
            format!("AUTH DBUS_COOKIE_SHA1 {}", hex("root")),
            // EXTERNAL naming another user: the daemon compares it with the socket's credentials.
            format!("AUTH EXTERNAL {}", hex("12345")),
        ] {
            let reply = auth_reply(&sock, &line);
            assert!(
                reply.starts_with("REJECTED"),
                "{addr}: {line:?} -> {reply:?}"
            );
            assert!(reply.contains("EXTERNAL"), "{reply}");
            assert!(
                !reply.contains("ANONYMOUS") && !reply.contains("COOKIE"),
                "{reply}"
            );
        }
        // The right identity is accepted.
        let uid = rustix::process::geteuid().as_raw().to_string();
        let reply = auth_reply(&sock, &format!("AUTH EXTERNAL {}", hex(&uid)));
        assert!(reply.starts_with("OK"), "{addr}: {reply:?}");
    }
}

fn run_as_nobody(prog: &str, args: &[&str]) -> std::process::Output {
    Command::new(prog)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .uid(65534)
        .gid(65534)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn another_user_cannot_reach_the_bus_by_path_nor_by_policy() {
    require_stack!();
    if rustix::process::geteuid().as_raw() != 0 {
        eprintln!("SKIPPED: switching to another uid needs root");
        return;
    }
    let root = private_root();
    let bus = A11yBus::start(&cfg(root.path()), "uid").unwrap();
    let a11y = bus.a11y_address().to_string();
    let sock = sock_path(&a11y);
    let send = |addr: &str| {
        run_as_nobody(
            "/usr/bin/dbus-send",
            &[
                &format!("--bus={addr}"),
                "--print-reply",
                "--dest=org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus.ListNames",
            ],
        )
    };
    // Control: the owner reaches it.
    let me = Command::new("/usr/bin/dbus-send")
        .args([
            &format!("--bus={a11y}") as &str,
            "--print-reply",
            "--dest=org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus.ListNames",
        ])
        .env_clear()
        .output()
        .unwrap();
    assert!(
        me.status.success(),
        "{}",
        String::from_utf8_lossy(&me.stderr)
    );

    // Layer 1: the directory. Another user cannot even see that the socket exists.
    let exists = run_as_nobody("/usr/bin/test", &["-e", sock.to_str().unwrap()]);
    assert!(
        !exists.status.success(),
        "the socket path is visible to another user"
    );
    for addr in [bus.session_address(), bus.a11y_address()] {
        let out = send(addr);
        assert!(!out.status.success(), "another user connected to {addr}");
    }

    // Layer 2: open every directory and socket on the path so the filesystem no longer protects
    // them, and check the daemons themselves still refuse a connection from another uid.
    let mut p = sock.parent().unwrap().to_path_buf();
    let top = root.path().to_path_buf();
    loop {
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        if p == top {
            break;
        }
        p = p.parent().unwrap().to_path_buf();
    }
    std::fs::set_permissions(&top, std::fs::Permissions::from_mode(0o755)).unwrap();
    for s in [
        sock_path(bus.session_address()),
        sock_path(bus.a11y_address()),
    ] {
        std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o666)).unwrap();
        let seen = run_as_nobody("/usr/bin/test", &["-e", s.to_str().unwrap()]);
        assert!(
            seen.status.success(),
            "layer 1 is still closed; this test would prove nothing"
        );
    }
    for addr in [bus.session_address(), bus.a11y_address()] {
        let out = send(addr);
        assert!(
            !out.status.success(),
            "the daemon accepted another uid on {addr}: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        let err = String::from_utf8_lossy(&out.stderr).to_lowercase();
        assert!(
            // EXTERNAL authentication succeeds for the uid that really connects, then the daemon's
            // policy refuses it at Hello and drops the connection.
            err.contains("failed to register")
                || err.contains("reject")
                || err.contains("auth")
                || err.contains("disconnected")
                || err.contains("not allowed"),
            "expected a refusal from the daemon, got: {err}"
        );
    }
}

fn assert_nothing_left(bus_dir: &Path, marker: &str, pids: &[u32], addrs: &[String]) {
    for p in pids {
        assert!(!pid_running(*p), "pid {p} survived");
    }
    assert!(
        procs_with_env(marker).is_empty(),
        "processes still carry the bus environment"
    );
    assert!(!bus_dir.exists(), "{} still exists", bus_dir.display());
    for a in addrs {
        assert!(
            UnixStream::connect(sock_path(a)).is_err(),
            "{a} still accepts connections"
        );
    }
}

#[test]
fn shutdown_kills_every_helper_and_removes_every_socket() {
    require_stack!();
    let root = private_root();
    let mut bus = A11yBus::start(&cfg(root.path()), "down").unwrap();
    let m = marker(&bus);
    let dir = bus.dir().to_path_buf();
    let addrs = vec![
        bus.session_address().to_string(),
        bus.a11y_address().to_string(),
    ];
    let mut all = bus.pids();
    all.extend(procs_with_env(&m));
    assert!(all.len() >= 4, "{all:?}");
    assert!(bus.is_alive());

    let report = bus.shutdown();
    assert!(report.is_clean(), "{report:?}");
    assert_nothing_left(&dir, &m, &all, &addrs);
    assert!(!bus.is_alive());
    // Idempotent.
    assert!(bus.shutdown().is_clean());
    // The `.a11y` parent stays (it is shared), but holds nothing.
    assert_eq!(
        std::fs::read_dir(root.path().join(".a11y"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn dropping_the_bus_is_a_teardown() {
    require_stack!();
    let root = private_root();
    let bus = A11yBus::start(&cfg(root.path()), "drop").unwrap();
    let m = marker(&bus);
    let dir = bus.dir().to_path_buf();
    let addrs = vec![
        bus.session_address().to_string(),
        bus.a11y_address().to_string(),
    ];
    let mut all = bus.pids();
    all.extend(procs_with_env(&m));
    drop(bus);
    assert_nothing_left(&dir, &m, &all, &addrs);
}

#[test]
fn the_terminator_kills_without_needing_the_bus() {
    require_stack!();
    let root = private_root();
    let mut bus = A11yBus::start(&cfg(root.path()), "term").unwrap();
    let m = marker(&bus);
    let mut all = bus.pids();
    all.extend(procs_with_env(&m));
    let kill = bus.terminator();
    std::thread::spawn(move || kill()).join().unwrap();
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while all.iter().any(|p| pid_running(*p)) && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(all.iter().all(|p| !pid_running(*p)));
    assert!(!bus.is_alive());
    assert!(bus.shutdown().dir_removed);
}

#[test]
fn two_buses_have_different_directories_sockets_and_no_shared_process() {
    require_stack!();
    let root = private_root();
    let a = A11yBus::start(&cfg(root.path()), "a").unwrap();
    let b = A11yBus::start(&cfg(root.path()), "b").unwrap();
    assert_ne!(a.a11y_address(), b.a11y_address());
    assert_ne!(a.session_address(), b.session_address());
    let pa: std::collections::HashSet<u32> = procs_with_env(&marker(&a))
        .into_iter()
        .chain(a.pids())
        .collect();
    let pb: std::collections::HashSet<u32> = procs_with_env(&marker(&b))
        .into_iter()
        .chain(b.pids())
        .collect();
    assert!(pa.is_disjoint(&pb));
    // Taking one down leaves the other serving.
    let mut a = a;
    assert!(a.shutdown().is_clean());
    assert!(UnixStream::connect(sock_path(b.a11y_address())).is_ok());
}

#[test]
fn bad_names_and_unusable_paths_are_refused_before_anything_starts() {
    require_stack!();
    let root = private_root();
    for name in ["", "../x", "a/b", "has space", &"x".repeat(65), "dot.dot"] {
        assert!(
            matches!(
                A11yBus::start(&cfg(root.path()), name),
                Err(A11yError::Invalid(_))
            ),
            "{name:?}"
        );
    }
    // A root so deep that the socket path cannot fit in a unix address.
    let deep = root.path().join("d".repeat(120));
    assert!(matches!(
        A11yBus::start(&cfg(&deep), "long"),
        Err(A11yError::Invalid(m)) if m.contains("shorter")
    ));
    assert!(!root.path().join(".a11y").exists() && !deep.exists());
}

#[test]
fn starting_over_an_existing_name_fails_and_leaves_the_first_bus_alone() {
    require_stack!();
    let root = private_root();
    let mut first = A11yBus::start(&cfg(root.path()), "dup").unwrap();
    assert!(A11yBus::start(&cfg(root.path()), "dup").is_err());
    assert!(first.is_alive());
    assert!(UnixStream::connect(sock_path(first.a11y_address())).is_ok());
    assert!(first.shutdown().is_clean());
}

#[test]
fn a_helper_that_fails_to_start_leaves_nothing_behind() {
    require_stack!();
    let root = private_root();
    let mut c = cfg(root.path());
    c.bus_launcher = PathBuf::from("/bin/false");
    c.start_timeout = Duration::from_secs(5);
    let before = std::time::Instant::now();
    let err = A11yBus::start(&c, "bad").unwrap_err();
    assert!(matches!(err, A11yError::Start(_)), "{err}");
    assert!(
        before.elapsed() < Duration::from_secs(4),
        "failure must be prompt"
    );
    assert!(!root.path().join(".a11y").join("bad").exists());
    assert!(procs_with_env(&format!(
        "XDG_RUNTIME_DIR={}",
        root.path().join(".a11y").join("bad").join("run").display()
    ))
    .is_empty());

    let mut c = cfg(root.path());
    c.dbus_daemon = PathBuf::from("/nonexistent/dbus-daemon");
    assert!(matches!(
        A11yBus::start(&c, "gone"),
        Err(A11yError::Missing(_))
    ));
}

/// Entry point of the child process used by the stale-bus test: start a bus, announce it, wait.
#[test]
fn child_owner_entry() {
    let Ok(root) = std::env::var("A11Y_TEST_CHILD_ROOT") else {
        return;
    };
    let bus = A11yBus::start(&cfg(Path::new(&root)), "orphan").unwrap();
    println!("READY {}", bus.dir().display());
    std::io::stdout().flush().unwrap();
    std::thread::sleep(Duration::from_secs(300));
}

#[test]
fn a_bus_whose_owner_died_is_reaped_and_a_live_one_is_not() {
    require_stack!();
    let root = private_root();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "child_owner_entry",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("A11Y_TEST_CHILD_ROOT", root.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let dir = loop {
        let l = lines
            .next()
            .expect("the child exited before announcing a bus")
            .unwrap();
        // The harness prints "test name ... " first, on the same line.
        if let Some((_, d)) = l.split_once("READY ") {
            break PathBuf::from(d.trim());
        }
    };
    let m = format!("XDG_RUNTIME_DIR={}", dir.join("run").display());
    let helpers = procs_with_env(&m);
    assert!(helpers.len() >= 3, "{helpers:?}");

    // The owner is alive: nothing is reaped.
    assert_eq!(reap_stale(root.path()), 0);
    assert!(dir.exists() && helpers.iter().all(|p| pid_running(*p)));

    // The owner dies without cleaning up (SIGKILL: no Drop runs). Its helpers survive it.
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(
        helpers.iter().any(|p| pid_running(*p)),
        "the helpers died with the owner; nothing to reap"
    );
    assert_eq!(reap_stale(root.path()), 1);
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while helpers.iter().any(|p| pid_running(*p)) && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        helpers.iter().all(|p| !pid_running(*p)),
        "helpers survived the reap"
    );
    assert!(!dir.exists());
}
