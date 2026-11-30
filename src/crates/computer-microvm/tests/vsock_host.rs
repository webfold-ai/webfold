#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! What can be checked about real `AF_VSOCK` on this kind of host. A host that is itself a micro-VM
//! has the vsock driver (to talk to its own VMM) but usually no loopback transport, so a guest
//! agent cannot be reached from the same machine: only the socket plumbing is exercised here.

use computer_microvm::host::AfVsock;
use computer_microvm::host::Connector;
use computer_microvm::stream::{Listener, VsockListener};
use std::time::Duration;

fn have_vsock() -> bool {
    std::path::Path::new("/dev/vsock").exists()
}

#[test]
fn a_vsock_listener_binds_and_has_nobody_waiting() {
    if !have_vsock() {
        eprintln!("a_vsock_listener_binds_and_has_nobody_waiting: SKIPPED (no /dev/vsock)");
        return;
    }
    let port = 40_000 + (std::process::id() % 20_000);
    let l = VsockListener::bind(port).unwrap();
    assert!(l.try_accept().unwrap().is_none());
    assert_eq!(l.describe(), format!("vsock:*:{port}"));
    // A second listener on the same port is refused, not silently shared.
    assert!(VsockListener::bind(port).is_err());
}

#[test]
fn connecting_to_a_context_that_does_not_exist_is_an_error_not_a_hang() {
    if !have_vsock() {
        eprintln!("connecting_to_a_context_that_does_not_exist: SKIPPED (no /dev/vsock)");
        return;
    }
    let t = std::time::Instant::now();
    // CID 1 is the local loopback; without the loopback transport the kernel refuses at once.
    let r = AfVsock { cid: 1 }.connect(10240, Duration::from_secs(1));
    assert!(r.is_err());
    assert!(t.elapsed() < Duration::from_secs(5));
}
