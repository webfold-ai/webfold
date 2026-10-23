#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A hostile client against a live gateway: every attack must be refused, the gateway must keep
//! serving legitimate users, and nothing may crash or hang.

mod support;

use computer_rfb::Rect;
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use support::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

/// The gateway still works: health, and a legitimate viewer gets pixels.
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

async fn handshake_status(
    f: &Fixture,
    id: &str,
    token: &str,
    tenant: Option<&str>,
    origin: Option<&str>,
) -> u16 {
    match ws_connect(f.addr, id, token, tenant, origin).await {
        Ok(_) => 101,
        Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => resp.status().as_u16(),
        Err(e) => panic!("unexpected handshake error: {e}"),
    }
}

#[tokio::test]
async fn bad_expired_foreign_and_replayed_tokens_are_all_refused() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let other = f.create_probe().await;
    let good = f.mint(&id, "view", 60).await;

    let secret = good.rsplit('.').next().unwrap().to_string();
    let token_id = good.split('.').nth(1).unwrap().to_string();
    let long = "a".repeat(10_000);
    let bad: Vec<String> = vec![
        String::new(),
        "x".into(),
        "tcc1".into(),
        "tcc1..".into(),
        format!("tcc1.{token_id}."),
        format!("tcc1.{token_id}.{}", "0".repeat(64)),
        format!("tcc2.{token_id}.{secret}"),
        format!("{good}0"),
        good[..good.len() - 1].to_string(),
        format!("tcc1.{}.{secret}", "0".repeat(16)),
        long,
        "%00%ff".into(),
        "'; DROP TABLE tokens;--".into(),
    ];
    for t in &bad {
        let enc: String = t
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b == b'.' {
                    (b as char).to_string()
                } else {
                    format!("%{b:02x}")
                }
            })
            .collect();
        assert_eq!(
            handshake_status(&f, &id, &enc, Some(TENANT), Some(ORIGIN)).await,
            401,
            "{t:.40}"
        );
    }
    // The token in the query is the only credential: a header token is not enough.
    assert_eq!(
        handshake_status(&f, &id, "", Some(TENANT), Some(ORIGIN)).await,
        401
    );

    // Replay on another Computer of the same tenant.
    assert_eq!(
        handshake_status(&f, &other, &good, Some(TENANT), Some(ORIGIN)).await,
        401
    );
    // A real token for a different scope-less purpose: an operator token cannot open a stream.
    let op = f.mint(&id, "operator", 60).await;
    assert_eq!(
        handshake_status(&f, &id, &op, Some(TENANT), Some(ORIGIN)).await,
        401
    );
    // Expired: mint for 1 s and wait.
    let short = f.mint(&id, "view", 1).await;
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert_eq!(
        handshake_status(&f, &id, &short, Some(TENANT), Some(ORIGIN)).await,
        401
    );
    // Revoked.
    f.computer(&id)
        .revoke_token(good.split('.').nth(1).unwrap());
    assert_eq!(
        handshake_status(&f, &id, &good, Some(TENANT), Some(ORIGIN)).await,
        401
    );
    // Every refusal was counted; none opened a stream.
    assert_eq!(f.state.streams.open(), 0);
    assert!(f.state.metrics.unauthorized.load(Ordering::Relaxed) >= bad.len() as u64);
    still_healthy(&f, &id).await;
}

#[tokio::test]
async fn the_wrong_tenant_sees_nothing_and_the_header_cannot_be_smuggled() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let t = f.mint(&id, "control", 60).await;

    // Another tenant with a perfectly valid token: the Computer does not exist for them.
    assert_eq!(
        handshake_status(&f, &id, &t, Some("evil"), Some(ORIGIN)).await,
        404
    );
    for (m, p) in [
        ("GET", format!("/v1/computers/{id}")),
        ("DELETE", format!("/v1/computers/{id}")),
    ] {
        let r = http(f.addr, m, &p, &[("x-ptyktos-tenant", "evil")], None).await;
        assert_eq!(r.status, 404, "{m} {p}");
    }
    let r = f.post_bearer(&id, "takeover", &t, json!({})).await;
    assert_eq!(r.status, 200, "the owner still works");
    let r = http(
        f.addr,
        "POST",
        &format!("/v1/computers/{id}/handback"),
        &[
            ("x-ptyktos-tenant", "evil"),
            ("authorization", &format!("Bearer {t}")),
        ],
        None,
    )
    .await;
    assert_eq!(r.status, 404);
    // Nothing leaked in the body.
    assert!(!String::from_utf8_lossy(&r.body).contains(&id));

    // The tenant comes from the header only: a body or path claiming otherwise is ignored/rejected.
    let r = http(
        f.addr,
        "POST",
        "/v1/computers",
        &[("x-ptyktos-tenant", "evil")],
        Some(json!({ "tenant": TENANT }).to_string().as_bytes()),
    )
    .await;
    assert_eq!(r.status, 400, "unknown field `tenant` must be rejected");
    // No header, empty header, duplicate headers, malformed tenant: all refused.
    assert_eq!(handshake_status(&f, &id, &t, None, Some(ORIGIN)).await, 401);
    assert_eq!(
        handshake_status(&f, &id, &t, Some(""), Some(ORIGIN)).await,
        401
    );
    assert_eq!(
        handshake_status(&f, &id, &t, Some("a b"), Some(ORIGIN)).await,
        401
    );
    let r = http(
        f.addr,
        "GET",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT), ("x-ptyktos-tenant", "evil")],
        None,
    )
    .await;
    assert_eq!(r.status, 401, "two tenant headers are ambiguous");
    let r = http(
        f.addr,
        "GET",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", "../../etc")],
        None,
    )
    .await;
    assert_eq!(r.status, 401);
    // Evil tenant's Computer count is untouched by all of this.
    assert!(f
        .mgr
        .list(&computer_session::TenantId::new("evil").unwrap())
        .is_empty());
    still_healthy(&f, &id).await;
}

#[tokio::test]
async fn a_peer_that_is_not_the_platform_proxy_is_refused_outright() {
    let f =
        Fixture::start_with(|c| c.trusted_proxies = vec!["10.255.255.1".parse().unwrap()]).await;
    // We connect from 127.0.0.1, which is not the trusted proxy: even a perfect request is refused.
    for (m, p) in [
        ("GET", "/v1/computers/cmp_00000000000000000000000000000000"),
        ("POST", "/v1/computers"),
        ("GET", "/metrics"),
    ] {
        let r = http(f.addr, m, p, &[("x-ptyktos-tenant", TENANT)], Some(b"{}")).await;
        assert_eq!(r.status, 403, "{m} {p}");
        assert_eq!(r.json()["error"], "untrusted_peer");
    }
    assert_eq!(
        f.state.mgr.live(),
        0,
        "nothing may be created by an untrusted peer"
    );
    assert_eq!(
        http(f.addr, "GET", "/healthz", &[], None).await.status,
        200,
        "health stays public"
    );
}

#[tokio::test]
async fn origin_is_checked_exactly() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let t = f.mint(&id, "view", 60).await;
    for origin in [
        Some("https://evil.test"),
        Some("https://app.test.evil.test"),
        Some("http://app.test"),
        Some("https://app.test:444"),
        Some("https://APP.test"),
        Some("null"),
        Some(""),
        None,
    ] {
        assert_eq!(
            handshake_status(&f, &id, &t, Some(TENANT), origin).await,
            403,
            "origin {origin:?}"
        );
    }
    assert_eq!(
        handshake_status(&f, &id, &t, Some(TENANT), Some(ORIGIN)).await,
        101
    );
    // Non-browser clients can be allowed explicitly.
    let g = Fixture::start_with(|c| c.allow_missing_origin = true).await;
    let id2 = g.create_probe().await;
    let t2 = g.mint(&id2, "view", 60).await;
    assert_eq!(
        handshake_status(&g, &id2, &t2, Some(TENANT), None).await,
        101
    );
    assert_eq!(
        handshake_status(&g, &id2, &t2, Some(TENANT), Some("https://evil.test")).await,
        403
    );
}

#[tokio::test]
async fn oversized_text_and_garbage_frames_close_the_stream_and_nothing_else() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let ctl = f.mint(&id, "control", 120).await;

    // A message over the 256 KiB limit.
    let mut ws = ws_ok(&f, &id, &ctl).await;
    let _ = ws.send(Message::Binary(vec![0u8; 300 * 1024])).await;
    assert!(
        stream_ended(&mut ws).await,
        "an oversized message must end the stream"
    );

    // A single frame over the 64 KiB frame limit (but under the message limit).
    let mut ws = ws_ok(&f, &id, &ctl).await;
    let _ = ws.send(Message::Binary(vec![0u8; 100 * 1024])).await;
    assert!(
        stream_ended(&mut ws).await,
        "an oversized frame must end the stream"
    );

    // Text frames are not RFB.
    let mut ws = ws_ok(&f, &id, &ctl).await;
    ws.send(Message::Text("hello".into())).await.unwrap();
    assert!(stream_ended(&mut ws).await);
    assert!(
        f.state
            .metrics
            .ws_protocol_violations
            .load(Ordering::Relaxed)
            >= 1
    );

    // Random bytes where RFB is expected.
    let mut seed = 0x1234_5678u64;
    for _ in 0..10 {
        let mut ws = ws_ok(&f, &id, &ctl).await;
        let junk: Vec<u8> = (0..2000)
            .map(|_| {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (seed >> 33) as u8
            })
            .collect();
        let _ = ws.send(Message::Binary(junk)).await;
        assert!(stream_ended(&mut ws).await);
    }

    // An RFB client that sends a clipboard bomb after a proper handshake.
    let (mut c, close) = rfb_client(ws_ok(&f, &id, &ctl).await).await;
    c.send_raw(&[6, 0, 0, 0, 0, 0x10, 0, 0]).await.unwrap(); // 1 MiB of "clipboard" declared; limit is 64 KiB
    wait_for("the clipboard bomb to end the stream", || {
        close.lock().unwrap().is_some() || c.pixel(0, 0).is_none()
    })
    .await;

    assert_eq!(
        f.state.streams.open(),
        0,
        "every hostile stream released its slot"
    );
    still_healthy(&f, &id).await;
}

async fn stream_ended(ws: &mut Ws) -> bool {
    let end = Instant::now() + Duration::from_secs(8);
    while Instant::now() < end {
        match tokio::time::timeout(Duration::from_millis(500), ws.next()).await {
            Ok(None) | Ok(Some(Err(_))) | Ok(Some(Ok(Message::Close(_)))) => return true,
            Ok(Some(Ok(_))) | Err(_) => {}
        }
    }
    false
}

#[tokio::test]
async fn http_bodies_headers_and_methods_are_bounded() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let h = [("x-ptyktos-tenant", TENANT)];

    // Body over the limit (16 KiB) on every body-reading endpoint.
    let big = vec![b' '; 64 * 1024];
    assert_eq!(
        http(f.addr, "POST", "/v1/computers", &h, Some(&big))
            .await
            .status,
        413
    );
    assert_eq!(
        http(
            f.addr,
            "POST",
            &format!("/v1/computers/{id}/tokens"),
            &h,
            Some(&big)
        )
        .await
        .status,
        413
    );
    // Malformed JSON and unknown fields.
    assert_eq!(
        http(f.addr, "POST", "/v1/computers", &h, Some(b"{not json"))
            .await
            .status,
        400
    );
    assert_eq!(
        http(
            f.addr,
            "POST",
            "/v1/computers",
            &h,
            Some(br#"{"width": "wide"}"#)
        )
        .await
        .status,
        400
    );
    assert_eq!(
        http(
            f.addr,
            "POST",
            "/v1/computers",
            &h,
            Some(br#"{"workload": "rm -rf /"}"#)
        )
        .await
        .status,
        400
    );
    assert_eq!(
        http(
            f.addr,
            "POST",
            "/v1/computers",
            &h,
            Some(br#"{"width": 100000}"#)
        )
        .await
        .status,
        400
    );
    assert_eq!(
        http(
            f.addr,
            "POST",
            &format!("/v1/computers/{id}/tokens"),
            &h,
            Some(br#"{"scope": "root"}"#)
        )
        .await
        .status,
        400
    );
    // A request line / header block that is far too large.
    let mut req = b"GET /healthz HTTP/1.1\r\nHost: x\r\n".to_vec();
    for i in 0..4000 {
        req.extend_from_slice(format!("X-Pad-{i}: {}\r\n", "a".repeat(40)).as_bytes());
    }
    req.extend_from_slice(b"\r\n");
    let r = raw_http(f.addr, &req).await;
    assert!(
        r.status == 431 || r.status == 400 || r.status == 0,
        "got {}",
        r.status
    );
    // Wrong methods and odd paths.
    assert_eq!(
        http(
            f.addr,
            "POST",
            &format!("/v1/computers/{id}/stream"),
            &h,
            None
        )
        .await
        .status,
        405
    );
    assert_eq!(
        http(f.addr, "PUT", &format!("/v1/computers/{id}"), &h, None)
            .await
            .status,
        405
    );
    assert_eq!(
        http(
            f.addr,
            "GET",
            "/v1/computers/..%2f..%2fetc%2fpasswd",
            &h,
            None
        )
        .await
        .status,
        404
    );
    assert_eq!(
        http(f.addr, "GET", "/v1/computers/cmp_zzzz", &h, None)
            .await
            .status,
        404
    );
    assert_eq!(
        http(f.addr, "GET", "/etc/passwd", &h, None).await.status,
        404
    );
    // Error bodies are small, machine-readable, and never echo input.
    let r = http(f.addr, "GET", "/v1/computers/cmp_script", &h, None).await;
    assert!(!String::from_utf8_lossy(&r.body).contains("script"));
    assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(r.header("cache-control"), Some("no-store"));
    still_healthy(&f, &id).await;
}

#[tokio::test]
async fn slowloris_headers_and_stalled_bodies_are_cut_off_while_others_are_served() {
    let f = Fixture::start_with(|c| {
        c.header_read_timeout_ms = 800;
        c.body_read_timeout_ms = 800;
    })
    .await;
    // 20 connections that send half a request and then go quiet.
    let mut slow = Vec::new();
    for _ in 0..20 {
        let mut s = TcpStream::connect(f.addr).await.unwrap();
        s.write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\nX-Slow: ")
            .await
            .unwrap();
        slow.push(s);
    }
    // While they hang, a normal request is served immediately.
    let t0 = Instant::now();
    assert_eq!(http(f.addr, "GET", "/healthz", &[], None).await.status, 200);
    assert!(t0.elapsed() < Duration::from_millis(500));
    // A header dribbled one byte at a time still hits the overall deadline.
    let mut drip = TcpStream::connect(f.addr).await.unwrap();
    let started = Instant::now();
    let mut closed = false;
    for b in
        b"GET /healthz HTTP/1.1\r\nHost: x\r\nX-A: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n"
    {
        if drip.write_all(&[*b]).await.is_err() {
            closed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
        if started.elapsed() > Duration::from_secs(6) {
            break;
        }
    }
    let mut buf = [0u8; 1];
    let eof = matches!(
        tokio::time::timeout(Duration::from_secs(2), drip.read(&mut buf)).await,
        Ok(Ok(0) | Err(_))
    );
    assert!(
        closed || eof,
        "the dribbling connection must be closed by the server"
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "closed after {:?}",
        started.elapsed()
    );
    // Every stalled half-request is closed by the server.
    for mut s in slow {
        let mut buf = [0u8; 256];
        let r = tokio::time::timeout(Duration::from_secs(5), s.read(&mut buf))
            .await
            .expect("slowloris connection never closed");
        assert!(
            matches!(r, Ok(0) | Err(_)) || String::from_utf8_lossy(&buf).contains("408"),
            "{r:?}"
        );
    }
    // A POST that promises a body and stalls gets a 408 and does not occupy a worker.
    let mut s = TcpStream::connect(f.addr).await.unwrap();
    s.write_all(b"POST /v1/computers HTTP/1.1\r\nHost: x\r\nx-ptyktos-tenant: acme\r\nContent-Length: 100\r\n\r\n{\"wi").await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), s.read_to_end(&mut out)).await;
    assert!(
        String::from_utf8_lossy(&out).contains("408"),
        "{}",
        String::from_utf8_lossy(&out)
    );
    assert_eq!(f.mgr.live(), 0);
}

#[tokio::test]
async fn connection_floods_and_request_floods_are_limited() {
    let f = Fixture::start_with(|c| {
        c.max_connections_per_ip = 10;
        c.rate_requests = computer_gateway::config::Bucket {
            per_second: 5.0,
            burst: 10.0,
        };
        c.rate_upgrades = computer_gateway::config::Bucket {
            per_second: 1.0,
            burst: 5.0,
        };
    })
    .await;
    // Connection flood: the 11th and later connections from one address are closed at once.
    let mut open = Vec::new();
    for _ in 0..10 {
        open.push(TcpStream::connect(f.addr).await.unwrap());
    }
    let mut extra = TcpStream::connect(f.addr).await.unwrap();
    let mut buf = [0u8; 8];
    let r = tokio::time::timeout(Duration::from_secs(2), extra.read(&mut buf))
        .await
        .expect("no close");
    assert!(
        matches!(r, Ok(0) | Err(_)),
        "an over-limit connection must be closed immediately"
    );
    drop(open);
    tokio::time::sleep(Duration::from_millis(200)).await;

    // Request flood: after the burst, 429s.
    let mut codes = Vec::new();
    for _ in 0..40 {
        codes.push(
            http(
                f.addr,
                "GET",
                "/v1/computers/cmp_00000000000000000000000000000000",
                &[("x-ptyktos-tenant", TENANT)],
                None,
            )
            .await
            .status,
        );
    }
    assert!(codes.contains(&429), "{codes:?}");
    assert!(
        codes.iter().filter(|c| **c == 404).count() >= 5,
        "the burst is still served: {codes:?}"
    );
    assert!(f.state.metrics.rate_limited.load(Ordering::Relaxed) > 0);
}

#[tokio::test]
async fn upgrade_attempts_have_their_own_stricter_limit() {
    let f = Fixture::start_with(|c| {
        c.rate_upgrades = computer_gateway::config::Bucket {
            per_second: 1.0,
            burst: 5.0,
        };
    })
    .await;
    let mut ups = Vec::new();
    for _ in 0..20 {
        ups.push(
            match ws_connect(
                f.addr,
                "cmp_00000000000000000000000000000000",
                "tcc1.0000000000000000.00",
                Some(TENANT),
                Some(ORIGIN),
            )
            .await
            {
                Err(tokio_tungstenite::tungstenite::Error::Http(r)) => r.status().as_u16(),
                other => panic!("{:?}", other.map(|_| ())),
            },
        );
    }
    assert!(ups.contains(&429), "{ups:?}");
    assert!(
        ups.iter().filter(|c| **c == 404).count() >= 5,
        "the burst is still answered: {ups:?}"
    );
    // Ordinary requests from the same address are not throttled by the upgrade bucket.
    for _ in 0..20 {
        assert_eq!(
            http(
                f.addr,
                "GET",
                "/v1/computers/cmp_00000000000000000000000000000000",
                &[("x-ptyktos-tenant", TENANT)],
                None
            )
            .await
            .status,
            404
        );
    }
}

#[tokio::test]
async fn stream_concurrency_limits_hold() {
    let f = Fixture::start_with(|c| {
        c.max_streams_per_computer = 3;
        c.max_streams_per_tenant = 4;
    })
    .await;
    let id = f.create_probe().await;
    let id2 = f.create_probe().await;
    let t = f.mint(&id, "view", 120).await;
    let t2 = f.mint(&id2, "view", 120).await;
    let mut held = Vec::new();
    for _ in 0..3 {
        held.push(ws_ok(&f, &id, &t).await);
    }
    assert_eq!(
        handshake_status(&f, &id, &t, Some(TENANT), Some(ORIGIN)).await,
        429,
        "per Computer"
    );
    held.push(ws_ok(&f, &id2, &t2).await);
    assert_eq!(
        handshake_status(&f, &id2, &t2, Some(TENANT), Some(ORIGIN)).await,
        429,
        "per tenant"
    );
    assert!(
        f.state
            .metrics
            .streams_rejected_limit
            .load(Ordering::Relaxed)
            >= 2
    );
    // Closing one frees a slot.
    let mut one = held.pop().unwrap();
    one.close(None).await.unwrap();
    drop(one);
    wait_for("the slot to free", || f.state.streams.open() == 3).await;
    assert_eq!(
        handshake_status(&f, &id2, &t2, Some(TENANT), Some(ORIGIN)).await,
        101
    );
}

#[tokio::test]
async fn an_input_flood_is_rate_limited_and_the_stream_survives() {
    let f = Fixture::start_with(|c| {
        c.rate_input = computer_gateway::config::Bucket {
            per_second: 100.0,
            burst: 50.0,
        };
    })
    .await;
    let id = f.create_probe().await;
    let ctl = f.mint(&id, "control", 120).await;
    assert_eq!(
        f.post_bearer(&id, "takeover", &ctl, json!({})).await.status,
        200
    );
    let (mut c, _close) = rfb_client(ws_ok(&f, &id, &ctl).await).await;
    for i in 0..5000u32 {
        c.pointer(0, (i % 600) as u16, (i % 400) as u16)
            .await
            .unwrap();
    }
    c.set_encodings(&[0]).await.unwrap();
    c.request(false, Rect::full(c.width, c.height))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), c.read_update())
        .await
        .expect("stream stalled under flood")
        .unwrap();
    let dropped = f.state.metrics.input_rate_dropped.load(Ordering::Relaxed);
    assert!(dropped > 4000, "only {dropped} of 5000 events were dropped");
    let accepted = f
        .computer(&id)
        .metrics()
        .human_input_accepted
        .load(Ordering::Relaxed);
    assert!(accepted < 1000, "{accepted} accepted");
    eprintln!("MEASURE input flood: 5000 sent, {accepted} injected, {dropped} dropped");
    still_healthy(&f, &id).await;
}

#[tokio::test]
async fn a_closed_computer_refuses_tokens_and_streams() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let t = f.mint(&id, "control", 120).await;
    let c = f.computer(&id);
    c.close("test");
    assert_eq!(
        handshake_status(&f, &id, &t, Some(TENANT), Some(ORIGIN)).await,
        404
    );
    assert_eq!(
        f.post_bearer(&id, "takeover", &t, json!({})).await.status,
        404
    );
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

#[tokio::test]
async fn a_live_viewer_of_a_static_desktop_stays_and_a_silent_client_is_dropped() {
    let f = Fixture::start_with(|c| {
        c.stream_idle_timeout_ms = 1500;
        c.ping_interval_ms = 300;
    })
    .await;
    let id = f.create_probe().await;
    let t = f.mint(&id, "view", 60).await;

    // A well-behaved client answers pings (the pump keeps reading), sends nothing else for 4 s,
    // and the stream is still usable afterwards.
    let (mut c, close) = rfb_client(ws_ok(&f, &id, &t).await).await;
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    c.read_update().await.unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(
        close.lock().unwrap().is_none(),
        "a responsive viewer must not be dropped"
    );
    c.request_full().await.unwrap();
    tokio::time::timeout(Duration::from_secs(3), c.read_update())
        .await
        .expect("stream died while idle")
        .unwrap();
    assert_eq!(
        f.state.metrics.streams_closed_idle.load(Ordering::Relaxed),
        0
    );

    // A client that connects and then neither reads nor writes (so never pongs) is cut off.
    let silent = ws_ok(&f, &id, &t).await;
    wait_for("the silent stream to be dropped", || {
        f.state.streams.open() == 1
    })
    .await;
    assert!(f.state.metrics.streams_closed_idle.load(Ordering::Relaxed) >= 1);
    drop(silent);
}

#[tokio::test]
async fn a_bidirectional_flood_does_not_deadlock_the_bridge() {
    // The client floods input (1.8 MB of pointer events) while demanding full-screen raw updates
    // it does not read for a while: both directions of the bridge are saturated at once.
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let t = f.mint(&id, "view", 120).await;
    let (mut c, _close) = rfb_client(ws_ok(&f, &id, &t).await).await;
    c.set_encodings(&[0]).await.unwrap();
    for i in 0..300_000u32 {
        c.pointer(0, (i % 600) as u16, (i % 400) as u16)
            .await
            .unwrap();
        if i % 20_000 == 0 {
            c.request(false, Rect::full(c.width, c.height))
                .await
                .unwrap();
        }
    }
    // Now drain: updates keep coming and the stream is still alive.
    let mut got = 0;
    let end = Instant::now() + Duration::from_secs(20);
    while got < 3 && Instant::now() < end {
        c.request(false, Rect::full(c.width, c.height))
            .await
            .unwrap();
        if tokio::time::timeout(Duration::from_secs(5), c.read_update())
            .await
            .is_ok_and(|r| r.is_ok())
        {
            got += 1;
        }
    }
    assert!(got >= 3, "the stream stalled under a bidirectional flood");
    still_healthy(&f, &id).await;
}
