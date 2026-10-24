#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Descriptor-leak check, in its own test binary on purpose.
//!
//! It compares this process's open descriptors before and after a burst of rejected upgrades. In
//! `hostile.rs` that count also moves with every other test running in the same process, so under
//! load it failed without any leak. Alone in its process it measures only itself.

mod support;

use std::time::Duration;
use support::*;

async fn still_healthy(f: &Fixture, id: &str) {
    let r = http(f.addr, "GET", "/healthz", &[], None).await;
    assert_eq!(r.status, 200);
    let t = f.mint(id, "view", 60).await;
    let (mut c, _) = rfb_client(ws_ok(f, id, &t).await).await;
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), c.read_update())
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn a_hostile_burst_leaves_no_resources_behind() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let before = std::fs::read_dir("/proc/self/fd").unwrap().count();
    for _ in 0..30 {
        let _ = ws_connect(f.addr, &id, "tcc1.bad", Some(TENANT), Some(ORIGIN)).await;
        let _ = ws_connect(
            f.addr,
            &id,
            "tcc1.bad",
            Some("evil"),
            Some("https://evil.test"),
        )
        .await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let after = std::fs::read_dir("/proc/self/fd").unwrap().count();
    assert!(
        after <= before + 5,
        "descriptors grew from {before} to {after}"
    );
    assert_eq!(f.state.streams.open(), 0);
    still_healthy(&f, &id).await;
}
