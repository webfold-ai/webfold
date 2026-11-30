#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A Qt 5 application on an X11 Computer with Openbox: 50 fresh starts under CPU load, each one must
//! be listed by the accessibility registry. Every start is a new Computer, so the registry is asked
//! from nothing each time. It is ignored by default (it takes minutes):
//!
//!     flock /home/user/target-computers.lock cargo test -p atspi-perception --all-features --test qt5_x11_openbox_stress -- --ignored --nocapture

mod common;
use common::toolkit::Toolkit;
use common::*;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const STARTS: usize = 50;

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "takes many minutes; run with --ignored"]
async fn qt5_on_x11_openbox_is_registered_on_all_50_starts_under_load() {
    if let Err(why) = Toolkit::Qt5.available() {
        eprintln!("SKIPPED: {why}");
        return;
    }
    let _load = Load::start();
    let mut registered = 0usize;
    let mut missed = Vec::new();
    for i in 1..=STARTS {
        let stack = Stack::with_wm();
        let c = stack.computer_for(Toolkit::Qt5, "acme");
        let _app = stack.start_toolkit(&c, Toolkit::Qt5, "tkapp", 0);
        match registry_listing(&c, "tkapp", Duration::from_secs(30)).await {
            Some(_) => registered += 1,
            None => missed.push(format!("start {i}")),
        }
        c.close("test");
        if i % 5 == 0 {
            eprintln!(
                "progress {i}/{STARTS}: registered {registered}, missed {}",
                missed.len()
            );
        }
    }
    eprintln!(
        "RESULT: Qt 5 on X11 + Openbox under load: {registered} of {STARTS} starts registered ({} missed {missed:?})",
        missed.len()
    );
    assert!(missed.is_empty(), "not registered: {missed:#?}");
    assert_eq!(registered, STARTS);
}
