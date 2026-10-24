#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A Computer with an accessibility bus leaves nothing behind: no process, no socket, no file.

mod common;
use common::*;
use std::time::{Duration, Instant};

fn settle(pred: impl Fn() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(5);
    while !pred() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

#[test]
fn closing_a_computer_removes_the_desktop_the_application_and_the_whole_bus() {
    require_stack!();
    let stack = Stack::new();
    let root = stack.root.to_string_lossy().to_string();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "leaky", 0);
    let a11y_dir = bus_dir(&c);
    let session_dir = stack.session_dir(&c);
    let x_socket = c.x11_addr().unwrap().socket_path();
    let marker = bus_marker(&c);

    let mut pids = c.status().pids;
    pids.push(app.pid());
    pids.extend(procs_with_env(&marker));
    pids.sort_unstable();
    pids.dedup();
    assert!(
        pids.len() >= 6,
        "desktop, application, session bus, launcher, accessibility bus, registry: {pids:?}"
    );
    assert!(!procs_mentioning(&root).is_empty());
    assert!(a11y_dir.exists() && session_dir.exists() && x_socket.exists());

    c.close("test");
    assert!(
        settle(|| pids.iter().all(|p| !pid_running(*p))),
        "survivors: {:?}",
        pids.iter().filter(|p| pid_running(**p)).collect::<Vec<_>>()
    );
    assert!(
        procs_mentioning(&root).is_empty(),
        "{:?}",
        procs_mentioning(&root)
    );
    assert!(!a11y_dir.exists(), "{}", a11y_dir.display());
    assert!(!session_dir.exists());
    assert!(!x_socket.exists());
    assert_eq!(
        std::fs::read_dir(stack.root.join(".a11y")).unwrap().count(),
        0
    );
    // Closing again is harmless.
    c.close("again");
}

#[test]
fn dropping_every_handle_of_a_computer_is_a_teardown_too() {
    require_stack!();
    let stack = Stack::new();
    let root = stack.root.to_string_lossy().to_string();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "dropped", 0);
    let mut pids = c.status().pids;
    pids.push(app.pid());
    pids.extend(procs_with_env(&bus_marker(&c)));
    let a11y_dir = bus_dir(&c);
    drop(c);
    drop(stack.mgr);
    assert!(settle(|| pids.iter().all(|p| !pid_running(*p))));
    assert!(procs_mentioning(&root).is_empty());
    assert!(!a11y_dir.exists());
}

#[test]
fn a_computer_without_the_option_has_no_bus_and_no_a11y_directory() {
    require_stack!();
    let stack = Stack::new();
    let c = stack
        .mgr
        .create(&tenant("acme"), &stack.spec(false), None)
        .unwrap();
    assert_eq!(c.a11y_address(), None);
    assert!(!stack.root.join(".a11y").exists());
    let app = stack.start_app(&c, "plain", 0);
    // With no bus, the workload gets no accessibility environment from us.
    let env = std::fs::read(format!("/proc/{}/environ", app.pid())).unwrap();
    let env = String::from_utf8_lossy(&env);
    assert!(
        !env.contains("AT_SPI_BUS_ADDRESS") && !env.contains("DBUS_SESSION_BUS_ADDRESS"),
        "{env}"
    );
    c.close("test");
}

#[test]
fn creating_and_closing_computers_in_a_loop_leaks_nothing() {
    require_stack!();
    let stack = Stack::new();
    let root = stack.root.to_string_lossy().to_string();
    for i in 0..6 {
        let c = stack.computer("acme");
        if i % 2 == 0 {
            stack.start_app(&c, &format!("loop{i}"), 0);
        }
        c.close("loop");
    }
    assert!(
        settle(|| procs_mentioning(&root).is_empty()),
        "{:?}",
        procs_mentioning(&root)
    );
    assert_eq!(
        std::fs::read_dir(&stack.root)
            .unwrap()
            .filter(|e| e.as_ref().unwrap().file_name() != ".a11y")
            .count(),
        0
    );
    assert_eq!(
        std::fs::read_dir(stack.root.join(".a11y")).unwrap().count(),
        0
    );
}
