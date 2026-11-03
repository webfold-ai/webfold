#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The warm pool through the whole gateway, against a real Xvfb: a create request is served by a
//! desktop that was already running, the workload then draws on it, a viewer sees the pixels, and
//! the claimed Computer is isolated from other tenants like any other.

mod support;

use computer_gateway::config::WarmPoolConfig;
use std::time::{Duration, Instant};
use support::*;

fn pooled(c: &mut computer_gateway::GatewayConfig) {
    c.warm_pool = Some(WarmPoolConfig {
        size: 1,
        max_idle_secs: 600,
    });
}

async fn until_ready(f: &Fixture, n: usize) {
    let end = Instant::now() + Duration::from_secs(20);
    while f.mgr.pool_stats().unwrap().ready < n {
        assert!(Instant::now() < end, "the pool never filled");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_create_is_served_by_a_running_desktop_and_works_like_any_other() {
    let f = Fixture::start_with(pooled).await;
    until_ready(&f, 1).await;
    let before = std::fs::read_dir("/tmp/.X11-unix").unwrap().count();

    let (status, v) = f.create(serde_json::json!({ "workload": "probe" })).await;
    assert_eq!(status, 201, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let c = f.computer(&id);
    let internal = f
        .mgr
        .pool_origin(c.id())
        .expect("it was served from the pool");
    // The backend's directory carries the member's internal name, never the public id.
    assert!(f.session_dir(internal.as_str()).exists());
    assert!(!f.session_dir(&id).exists());
    let ready = f.session_dir(internal.as_str()).join("home/ready");
    let end = Instant::now() + Duration::from_secs(20);
    while !ready.exists() {
        assert!(Instant::now() < end, "the workload never drew");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(f.mgr.pool_stats().unwrap().claimed, 1);
    // The workload started after the claim and its window is visible to a viewer.
    let view = f.mint(&id, "view", 600).await;
    let (mut viewer, _close) = rfb_client(ws_ok(&f, &id, &view).await).await;
    assert_eq!((viewer.width, viewer.height), (1280, 800));
    viewer.set_encodings(&[16, 0, -223]).await.unwrap();
    until_pixels(&mut viewer, "the workload window", |v| {
        v.pixel(10, 10) == Some(bgr(0x0033_6699))
    })
    .await;

    // Another tenant cannot see it.
    let r = http(
        f.addr,
        "GET",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", "someone-else")],
        None,
    )
    .await;
    assert_eq!(r.status, 404);

    // The pool refills on its own, and deleting the claimed Computer leaves exactly the pool.
    until_ready(&f, 1).await;
    let r = http(
        f.addr,
        "DELETE",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let now = std::fs::read_dir("/tmp/.X11-unix").unwrap().count();
        if now <= before {
            break;
        }
        assert!(
            Instant::now() < end,
            "display sockets leaked: {now} > {before}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
