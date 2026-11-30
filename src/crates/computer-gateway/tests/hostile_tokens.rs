#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Hostile input against the token and agent endpoints: nothing may crash, hang, 500, or revoke a
//! token it was not asked to, and the gateway must keep serving legitimate users throughout.

mod support;

use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Duration;
use support::*;

async fn call(
    f: &Fixture,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&[u8]>,
) -> Resp {
    let auth = token.map(|t| format!("Bearer {t}"));
    let mut headers = vec![("x-ptyktos-tenant", TENANT)];
    if let Some(a) = &auth {
        headers.push(("authorization", a.as_str()));
    }
    http(f.addr, method, path, &headers, body).await
}

async fn sleeper(f: &Fixture) -> String {
    let (status, v) = f
        .create(json!({ "workload": "sleeper", "width": 640, "height": 480 }))
        .await;
    assert_eq!(status, 201, "{v}");
    v["id"].as_str().unwrap().to_string()
}

fn token_id(t: &str) -> String {
    t.split('.').nth(1).unwrap().to_string()
}

async fn live_tokens(f: &Fixture, id: &str, op: &str) -> usize {
    let r = call(
        f,
        "GET",
        &format!("/v1/computers/{id}/tokens"),
        Some(op),
        None,
    )
    .await;
    r.json()["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["revoked"] == false)
        .count()
}

async fn still_healthy(f: &Fixture, id: &str) {
    assert_eq!(http(f.addr, "GET", "/healthz", &[], None).await.status, 200);
    let t = f.mint(id, "agent", 60).await;
    let r = call(
        f,
        "GET",
        &format!("/v1/computers/{id}/agent/guard"),
        Some(&t),
        None,
    )
    .await;
    assert_eq!(r.status, 200);
}

#[tokio::test]
async fn malformed_token_ids_never_reach_the_store_and_never_revoke_anything() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let op = f.mint(&id, "operator", 600).await;
    let victim = f.mint(&id, "view", 600).await;
    let before = live_tokens(&f, &id, &op).await;
    let long = "a".repeat(10_000);
    let upper = token_id(&victim).to_uppercase();
    let bad: Vec<String> = vec![
        "..".into(),
        "../..".into(),
        "%2e%2e".into(),
        "%2e%2e%2f%2e%2e".into(),
        "%00".into(),
        "0123456789abcde".into(),
        "0123456789abcdef0".into(),
        "0123456789abcdeg".into(),
        upper,
        "%f0%9f%98%80".into(),
        "revoke-all%20".into(),
        "*".into(),
        "%25".into(),
        "0123456789abcdef%0d%0aX-Injected:%201".into(),
        long,
    ];
    for b in &bad {
        let r = call(
            &f,
            "DELETE",
            &format!("/v1/computers/{id}/tokens/{b}"),
            Some(&op),
            None,
        )
        .await;
        assert!(
            matches!(r.status, 400 | 404 | 414),
            "{:.40}: {} {}",
            b,
            r.status,
            String::from_utf8_lossy(&r.body)
        );
        assert!(!r.header("x-injected").is_some(), "header injection");
    }
    assert_eq!(
        live_tokens(&f, &id, &op).await,
        before,
        "nothing was revoked by any of them"
    );
    still_healthy(&f, &id).await;
}

#[tokio::test]
async fn wrong_methods_are_405_and_never_act() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let op = f.mint(&id, "operator", 600).await;
    let victim = f.mint(&id, "view", 600).await;
    let vid = token_id(&victim);
    for (m, p) in [
        ("GET", format!("/v1/computers/{id}/tokens/{vid}")),
        ("POST", format!("/v1/computers/{id}/tokens/{vid}")),
        ("PUT", format!("/v1/computers/{id}/tokens/{vid}")),
        ("PATCH", format!("/v1/computers/{id}/tokens/{vid}")),
        ("DELETE", format!("/v1/computers/{id}/tokens/revoke-all")),
        ("GET", format!("/v1/computers/{id}/tokens/revoke-all")),
        ("DELETE", format!("/v1/computers/{id}/tokens")),
        ("GET", format!("/v1/computers/{id}/agent/resume")),
        ("DELETE", format!("/v1/computers/{id}/agent/resume")),
        ("POST", format!("/v1/computers/{id}/agent/guard")),
        ("DELETE", format!("/v1/computers/{id}/agent/guard")),
    ] {
        let r = call(&f, m, &p, Some(&op), Some(b"{}")).await;
        assert_eq!(r.status, 405, "{m} {p}");
    }
    // 'revoke-all' is a path, never a token id, whatever the method.
    assert_eq!(live_tokens(&f, &id, &op).await, 2);
}

#[tokio::test]
async fn hostile_bodies_on_revoke_all_are_refused_without_effect() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let op = f.mint(&id, "operator", 600).await;
    let _victim = f.mint(&id, "view", 600).await;
    let path = format!("/v1/computers/{id}/tokens/revoke-all");
    let big = vec![b' '; 100_000];
    let cases: Vec<(&str, Vec<u8>, u16)> = vec![
        ("not json", b"include_self=true".to_vec(), 400),
        ("truncated", br#"{"include_self": tr"#.to_vec(), 400),
        (
            "unknown field",
            br#"{"include_self": false, "everything": true}"#.to_vec(),
            400,
        ),
        ("wrong type", br#"{"include_self": "yes"}"#.to_vec(), 400),
        ("array", b"[true]".to_vec(), 400),
        ("too big", big, 413),
        (
            "deep",
            format!("{}1{}", "[".repeat(5000), "]".repeat(5000)).into_bytes(),
            400,
        ),
        ("nul", b"\0\0\0".to_vec(), 400),
    ];
    for (name, body, want) in cases {
        let r = call(&f, "POST", &path, Some(&op), Some(&body)).await;
        assert_eq!(r.status, want, "{name}");
    }
    assert_eq!(
        live_tokens(&f, &id, &op).await,
        2,
        "no hostile body revoked anything"
    );
    // And the same bodies with no credential never even get parsed into an action.
    let r = call(&f, "POST", &path, None, Some(br#"{"include_self": true}"#)).await;
    assert_eq!(r.status, 401);
    still_healthy(&f, &id).await;
}

#[tokio::test]
async fn twenty_concurrent_revocations_of_one_token_produce_exactly_one_revocation() {
    let f = Fixture::start_with(|c| {
        c.rate_requests = computer_gateway::config::Bucket {
            per_second: 5000.0,
            burst: 5000.0,
        };
    })
    .await;
    let id = sleeper(&f).await;
    let op = f.mint(&id, "operator", 600).await;
    let victim = f.mint(&id, "view", 600).await;
    let vid = token_id(&victim);
    let mut tasks = Vec::new();
    for _ in 0..20 {
        let (addr, p, o) = (
            f.addr,
            format!("/v1/computers/{id}/tokens/{vid}"),
            op.clone(),
        );
        tasks.push(tokio::spawn(async move {
            http(
                addr,
                "DELETE",
                &p,
                &[
                    ("x-ptyktos-tenant", TENANT),
                    ("authorization", &format!("Bearer {o}")),
                ],
                None,
            )
            .await
        }));
    }
    let mut outcomes = Vec::new();
    for t in tasks {
        let r = t.await.unwrap();
        assert_eq!(r.status, 200);
        outcomes.push(r.json()["outcome"].as_str().unwrap().to_string());
    }
    assert_eq!(
        outcomes.iter().filter(|o| *o == "revoked").count(),
        1,
        "{outcomes:?}"
    );
    assert_eq!(
        outcomes.iter().filter(|o| *o == "already_revoked").count(),
        19
    );
    let events = call(
        &f,
        "GET",
        &format!("/v1/computers/{id}/audit"),
        Some(&op),
        None,
    )
    .await
    .json()["events"]
        .clone();
    let n = events
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["op"] == "token_revoked")
        .count();
    assert_eq!(n, 1, "one revocation, one audit record, however many raced");
    assert_eq!(f.state.metrics.tokens_revoked.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn a_flood_of_revocations_and_guards_is_rate_limited_and_the_gateway_keeps_serving() {
    let f = Fixture::start_with(|c| {
        c.rate_requests = computer_gateway::config::Bucket {
            per_second: 5.0,
            burst: 20.0,
        };
    })
    .await;
    let id = sleeper(&f).await;
    let op = f.mint(&id, "operator", 600).await;
    let agent = f.mint(&id, "agent", 600).await;
    let mut limited = 0;
    for i in 0..300 {
        let path = if i % 2 == 0 {
            format!("/v1/computers/{id}/tokens/{:016x}", i)
        } else {
            format!("/v1/computers/{id}/agent/guard?epoch={i}")
        };
        let t = if i % 2 == 0 { &op } else { &agent };
        let m = if i % 2 == 0 { "DELETE" } else { "GET" };
        let r = call(&f, m, &path, Some(t), None).await;
        match r.status {
            200 => {}
            429 => limited += 1,
            s => panic!("{m} {path}: {s}"),
        }
    }
    assert!(
        limited > 100,
        "the per-address limiter must engage (limited {limited})"
    );
    // The limiter refills; a legitimate caller is served again.
    tokio::time::sleep(Duration::from_millis(2200)).await;
    still_healthy(&f, &id).await;
    assert_eq!(
        f.state.metrics.rate_limited.load(Ordering::Relaxed),
        limited
    );
}

#[tokio::test]
async fn the_token_listing_cannot_be_used_to_enumerate_across_computers_or_tenants() {
    let f = Fixture::start().await;
    let (a, b) = (sleeper(&f).await, sleeper(&f).await);
    let op_a = f.mint(&a, "operator", 600).await;
    let _tb = f.mint(&b, "view", 600).await;
    let ids_a: Vec<String> = call(
        &f,
        "GET",
        &format!("/v1/computers/{a}/tokens"),
        Some(&op_a),
        None,
    )
    .await
    .json()["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["token_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids_a, vec![token_id(&op_a)], "only this Computer's tokens");
    // Trying B's token id against A's store finds nothing, and changes nothing on B.
    let op_b = f.mint(&b, "operator", 600).await;
    let before = live_tokens(&f, &b, &op_b).await;
    let r = call(
        &f,
        "DELETE",
        &format!("/v1/computers/{a}/tokens/{}", token_id(&op_b)),
        Some(&op_a),
        None,
    )
    .await;
    assert_eq!(r.json()["outcome"], "unknown");
    assert_eq!(live_tokens(&f, &b, &op_b).await, before);
}

#[tokio::test]
async fn the_agent_endpoints_survive_hostile_headers_and_queries() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let agent = f.mint(&id, "agent", 600).await;
    let g = format!("/v1/computers/{id}/agent/guard");
    for q in [
        "?epoch=1&epoch=2",
        "?epoch[]=1",
        "?epoch=%00",
        "?epoch=1%0d%0aX-Injected:1",
        "?epoch=\u{1F600}",
        "?epoch&epoch",
        "?=",
        "?%",
        "?epoch=1;epoch=2",
    ] {
        let r = call(&f, "GET", &format!("{g}{q}"), Some(&agent), None).await;
        assert!(matches!(r.status, 200 | 400), "{q}: {}", r.status);
        assert!(r.header("x-injected").is_none());
    }
    // Raw requests with bad framing, duplicate and oversized credentials.
    for raw in [
        format!("GET {g} HTTP/1.1\r\nHost: x\r\nx-ptyktos-tenant: acme\r\nAuthorization: Bearer {agent}\r\nAuthorization: Bearer {agent}\r\n\r\n"),
        format!("GET {g} HTTP/1.1\r\nHost: x\r\nx-ptyktos-tenant: acme\r\nAuthorization: Bearer {}\r\n\r\n", "a".repeat(20_000)),
        format!("GET {g} HTTP/1.1\r\nHost: x\r\nx-ptyktos-tenant: acme\r\nAuthorization: bearer {agent}\r\n\r\n"),
        format!("GET {g} HTTP/1.1\r\nHost: x\r\nx-ptyktos-tenant: acme\r\nAuthorization: Basic {agent}\r\n\r\n"),
        format!("GET {g} HTTP/1.1\r\nHost: x\r\nx-ptyktos-tenant: acme\r\nx-ptyktos-tenant: globex\r\nAuthorization: Bearer {agent}\r\n\r\n"),
        format!("POST {g}/../resume HTTP/1.1\r\nHost: x\r\nx-ptyktos-tenant: acme\r\nAuthorization: Bearer {agent}\r\nContent-Length: 0\r\n\r\n"),
    ] {
        let r = raw_http(f.addr, raw.as_bytes()).await;
        assert!(matches!(r.status, 400 | 401 | 404 | 405 | 431), "{:.80}: {}", raw, r.status);
    }
    still_healthy(&f, &id).await;
}

#[tokio::test]
async fn a_full_token_table_can_still_be_revoked_listed_and_cleared() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let op = f.mint(&id, "operator", 600).await;
    // The store holds at most 64 live tokens.
    let mut minted = vec![op.clone()];
    for i in 0..63 {
        minted.push(f.mint(&id, ["view", "control", "agent"][i % 3], 600).await);
    }
    let r = http(
        f.addr,
        "POST",
        &format!("/v1/computers/{id}/tokens"),
        &[("x-ptyktos-tenant", TENANT)],
        Some(
            json!({ "scope": "view", "ttl_secs": 60 })
                .to_string()
                .as_bytes(),
        ),
    )
    .await;
    assert_ne!(r.status, 201, "the 65th live token is refused");
    let listing = call(
        &f,
        "GET",
        &format!("/v1/computers/{id}/tokens"),
        Some(&op),
        None,
    )
    .await;
    assert_eq!(listing.json()["tokens"].as_array().unwrap().len(), 64);
    // Revoking one frees a slot (revoked tokens do not count against the live limit).
    assert_eq!(
        call(
            &f,
            "DELETE",
            &format!("/v1/computers/{id}/tokens/{}", token_id(&minted[1])),
            Some(&op),
            None
        )
        .await
        .status,
        200
    );
    f.mint(&id, "view", 60).await;
    // Clearing the table in one request.
    let r = call(
        &f,
        "POST",
        &format!("/v1/computers/{id}/tokens/revoke-all"),
        Some(&op),
        Some(b"{}"),
    )
    .await;
    assert_eq!(r.status, 200);
    assert!(r.json()["count"].as_u64().unwrap() >= 62);
    assert_eq!(
        live_tokens(&f, &id, &op).await,
        1,
        "only the caller's token is left alive"
    );
    let _: Value = r.json();
}
