#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Token administration over HTTP (list, revoke, revoke-all) and the agent's endpoints (resume,
//! guard): scopes, tenants, replay, idempotence, and revocation against open streams.

mod support;

use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use support::*;

const OTHER_TENANT: &str = "globex";

async fn call(
    f: &Fixture,
    method: &str,
    path: &str,
    token: Option<&str>,
    tenant: &str,
    body: Option<Value>,
) -> Resp {
    let auth = token.map(|t| format!("Bearer {t}"));
    let mut headers = vec![("x-ptyktos-tenant", tenant)];
    if let Some(a) = &auth {
        headers.push(("authorization", a.as_str()));
    }
    let bytes = body.map(|b| b.to_string().into_bytes());
    http(f.addr, method, path, &headers, bytes.as_deref()).await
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

fn tokens_path(id: &str) -> String {
    format!("/v1/computers/{id}/tokens")
}

async fn revoke(f: &Fixture, id: &str, bearer: Option<&str>, victim: &str) -> Resp {
    call(
        f,
        "DELETE",
        &format!("/v1/computers/{id}/tokens/{victim}"),
        bearer,
        TENANT,
        None,
    )
    .await
}

async fn audit_ops(f: &Fixture, id: &str, op_token: &str) -> Vec<Value> {
    let r = call(
        f,
        "GET",
        &format!("/v1/computers/{id}/audit"),
        Some(op_token),
        TENANT,
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    r.json()["events"].as_array().unwrap().clone()
}

fn count_op(events: &[Value], op: &str) -> usize {
    events.iter().filter(|e| e["op"] == op).count()
}

async fn wait_closed(
    c: &mut computer_display::client::RfbClient<tokio::io::DuplexStream>,
    close: &CloseInfo,
) {
    let end = Instant::now() + Duration::from_secs(15);
    while close.lock().unwrap().is_none() {
        assert!(Instant::now() < end, "the stream never closed");
        let _ = tokio::time::timeout(Duration::from_millis(50), c.read_update()).await;
    }
}

#[tokio::test]
async fn only_an_operator_token_may_revoke_list_or_revoke_all() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let victim = f.mint(&id, "view", 600).await;
    let mut unauthorized_bodies = Vec::new();
    for scope in ["view", "control", "agent"] {
        let t = f.mint(&id, scope, 600).await;
        for (m, p, b) in [
            (
                "DELETE",
                format!("{}/{}", tokens_path(&id), token_id(&victim)),
                None,
            ),
            ("GET", tokens_path(&id), None),
            (
                "POST",
                format!("{}/revoke-all", tokens_path(&id)),
                Some(json!({})),
            ),
        ] {
            let r = call(&f, m, &p, Some(&t), TENANT, b).await;
            assert_eq!(r.status, 401, "{scope} must not {m} {p}");
            unauthorized_bodies.push(r.body.clone());
        }
    }
    // No token, a malformed token, and a nonsense scheme are the same answer: no oracle.
    for bearer in [None, Some("x"), Some("tcc1.0000000000000000.0000000000000000000000000000000000000000000000000000000000000000")] {
        let r = revoke(&f, &id, bearer, &token_id(&victim)).await;
        assert_eq!(r.status, 401);
        unauthorized_bodies.push(r.body);
    }
    assert!(
        unauthorized_bodies.windows(2).all(|w| w[0] == w[1]),
        "one answer for every kind of refusal"
    );
    // The victim is untouched.
    let op = f.mint(&id, "operator", 600).await;
    let r = call(&f, "GET", &tokens_path(&id), Some(&op), TENANT, None).await;
    let tokens = r.json()["tokens"].as_array().unwrap().clone();
    assert!(tokens.iter().all(|t| t["revoked"] == false));
    // The operator can.
    let r = revoke(&f, &id, Some(&op), &token_id(&victim)).await;
    assert_eq!(
        (r.status, r.json()["outcome"].clone()),
        (200, json!("revoked"))
    );
}

#[tokio::test]
async fn an_operator_token_of_another_computer_or_tenant_is_worthless() {
    let f = Fixture::start().await;
    let (a, b) = (sleeper(&f).await, sleeper(&f).await);
    let victim = f.mint(&a, "view", 600).await;
    let op_b = f.mint(&b, "operator", 600).await;
    // Replayed on another Computer of the same tenant.
    assert_eq!(
        revoke(&f, &a, Some(&op_b), &token_id(&victim)).await.status,
        401
    );
    assert_eq!(
        call(&f, "GET", &tokens_path(&a), Some(&op_b), TENANT, None)
            .await
            .status,
        401
    );
    // The right token under another tenant's header: the Computer does not exist for them.
    let op_a = f.mint(&a, "operator", 600).await;
    for (m, p, body) in [
        (
            "DELETE",
            format!("{}/{}", tokens_path(&a), token_id(&victim)),
            None,
        ),
        ("GET", tokens_path(&a), None),
        (
            "POST",
            format!("{}/revoke-all", tokens_path(&a)),
            Some(json!({})),
        ),
        ("POST", format!("/v1/computers/{a}/agent/resume"), None),
        ("GET", format!("/v1/computers/{a}/agent/guard"), None),
    ] {
        let r = call(&f, m, &p, Some(&op_a), OTHER_TENANT, body).await;
        assert_eq!(r.status, 404, "{m} {p}");
        assert_eq!(r.json(), json!({ "error": "not_found" }));
    }
    // And the victim survived all of it.
    let r = call(&f, "GET", &tokens_path(&a), Some(&op_a), TENANT, None).await;
    assert!(r.json()["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["revoked"] == false));
}

#[tokio::test]
async fn the_listing_has_ids_scopes_expiry_and_state_but_never_a_secret() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let view = f.mint(&id, "view", 600).await;
    let control = f.mint(&id, "control", 300).await;
    let agent = f.mint(&id, "agent", 100).await;
    let op = f.mint(&id, "operator", 900).await;
    let r = call(&f, "GET", &tokens_path(&id), Some(&op), TENANT, None).await;
    assert_eq!(r.status, 200);
    let body = String::from_utf8(r.body.clone()).unwrap();
    for t in [&view, &control, &agent, &op] {
        let secret = t.rsplit('.').next().unwrap();
        assert!(!body.contains(secret), "a secret leaked into the listing");
        assert!(!body.contains("tcc1"), "no token strings in the listing");
        assert!(body.contains(&token_id(t)));
        // Nor does the hash the store keeps: SHA-256 of the secret is not recoverable here either.
    }
    let tokens = r.json()["tokens"].as_array().unwrap().clone();
    assert_eq!(tokens.len(), 4);
    for t in &tokens {
        let keys: Vec<&str> = t.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            {
                let mut k = keys.clone();
                k.sort_unstable();
                k
            },
            vec!["expires_in_ms", "revoked", "scope", "token_id"]
        );
    }
    let scope_of = |t: &str| {
        tokens
            .iter()
            .find(|x| x["token_id"] == token_id(t).as_str())
            .unwrap()["scope"]
            .clone()
    };
    assert_eq!(
        (
            scope_of(&view),
            scope_of(&control),
            scope_of(&agent),
            scope_of(&op)
        ),
        (
            json!("view"),
            json!("control"),
            json!("agent"),
            json!("operator")
        )
    );
    let expiry = tokens
        .iter()
        .find(|x| x["token_id"] == token_id(&agent).as_str())
        .unwrap()["expires_in_ms"]
        .as_u64()
        .unwrap();
    assert!((90_000..=100_000).contains(&expiry), "{expiry}");
}

#[tokio::test]
async fn revoking_twice_is_idempotent_audited_once_and_unknown_ids_are_harmless() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let op = f.mint(&id, "operator", 600).await;
    let victim = f.mint(&id, "view", 600).await;
    let vid = token_id(&victim);
    let before = f.state.metrics.tokens_revoked.load(Ordering::Relaxed);
    let outcomes: Vec<Value> = {
        let mut v = Vec::new();
        for _ in 0..3 {
            let r = revoke(&f, &id, Some(&op), &vid).await;
            assert_eq!(r.status, 200);
            v.push(r.json()["outcome"].clone());
        }
        v
    };
    assert_eq!(
        outcomes,
        vec![
            json!("revoked"),
            json!("already_revoked"),
            json!("already_revoked")
        ]
    );
    let r = revoke(&f, &id, Some(&op), "0123456789abcdef").await;
    assert_eq!(
        (r.status, r.json()["outcome"].clone()),
        (200, json!("unknown"))
    );
    let events = audit_ops(&f, &id, &op).await;
    assert_eq!(
        count_op(&events, "token_revoked"),
        1,
        "one revocation, one record"
    );
    let e = events.iter().find(|e| e["op"] == "token_revoked").unwrap();
    assert_eq!(e["actor"], format!("operator:{}", token_id(&op)));
    assert_eq!(e["detail"], format!("token={vid}"));
    assert_eq!(
        f.state.metrics.tokens_revoked.load(Ordering::Relaxed) - before,
        1
    );
    // The state machine did not move.
    assert_eq!(events.last().unwrap()["to"], events.last().unwrap()["from"]);
    // The revoked token is dead everywhere.
    assert_eq!(
        call(&f, "GET", &tokens_path(&id), Some(&victim), TENANT, None)
            .await
            .status,
        401
    );
    assert!(ws_connect(f.addr, &id, &victim, Some(TENANT), Some(ORIGIN))
        .await
        .is_err());
    // It is still listed, marked revoked, until it would have expired.
    let r = call(&f, "GET", &tokens_path(&id), Some(&op), TENANT, None).await;
    let tokens = r.json()["tokens"].as_array().unwrap().clone();
    assert_eq!(
        tokens
            .iter()
            .find(|t| t["token_id"] == vid.as_str())
            .unwrap()["revoked"],
        true
    );
}

#[tokio::test]
async fn an_operator_may_revoke_its_own_token_and_is_then_locked_out() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let op = f.mint(&id, "operator", 600).await;
    assert_eq!(
        revoke(&f, &id, Some(&op), &token_id(&op)).await.json()["outcome"],
        "revoked"
    );
    assert_eq!(
        revoke(&f, &id, Some(&op), &token_id(&op)).await.status,
        401,
        "the repeat is refused, not 'already revoked'"
    );
}

#[tokio::test]
async fn revoke_all_spares_the_caller_unless_told_otherwise_and_is_idempotent() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let op1 = f.mint(&id, "operator", 600).await;
    let op2 = f.mint(&id, "operator", 600).await;
    let others: Vec<String> = {
        let mut v = Vec::new();
        for s in ["view", "control", "agent"] {
            v.push(f.mint(&id, s, 600).await);
        }
        v
    };
    let path = format!("{}/revoke-all", tokens_path(&id));
    let r = call(&f, "POST", &path, Some(&op1), TENANT, Some(json!({}))).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["count"], 4);
    assert_eq!(r.json()["include_self"], false);
    let mut revoked: Vec<String> = r.json()["revoked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    revoked.sort();
    let mut expect: Vec<String> = others.iter().chain([&op2]).map(|t| token_id(t)).collect();
    expect.sort();
    assert_eq!(revoked, expect);
    for t in others.iter().chain([&op2]) {
        assert_eq!(
            call(&f, "GET", &tokens_path(&id), Some(t), TENANT, None)
                .await
                .status,
            401
        );
    }
    // The caller carries on; asking again changes nothing and records nothing.
    let events_before = audit_ops(&f, &id, &op1).await.len();
    let r = call(&f, "POST", &path, Some(&op1), TENANT, Some(json!({}))).await;
    assert_eq!(r.json()["count"], 0);
    assert_eq!(audit_ops(&f, &id, &op1).await.len(), events_before);
    assert_eq!(
        count_op(&audit_ops(&f, &id, &op1).await, "token_revoked"),
        1
    );
    // Including itself ends its own access.
    let r = call(
        &f,
        "POST",
        &path,
        Some(&op1),
        TENANT,
        Some(json!({ "include_self": true })),
    )
    .await;
    assert_eq!((r.status, r.json()["count"].clone()), (200, json!(1)));
    assert_eq!(
        call(&f, "GET", &tokens_path(&id), Some(&op1), TENANT, None)
            .await
            .status,
        401
    );
}

#[tokio::test]
async fn a_revoked_control_token_cannot_take_over_and_a_holder_loses_control_at_once() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let op = f.mint(&id, "operator", 600).await;
    let control = f.mint(&id, "control", 600).await;
    let r = f
        .post_bearer(&id, "takeover", &control, json!({ "reason": "check" }))
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(
        f.computer(&id).status().state,
        computer_takeover::State::HumanControl
    );
    let r = revoke(&f, &id, Some(&op), &token_id(&control)).await;
    assert_eq!(r.json()["outcome"], "revoked");
    // Control went back to the arbiter's Handback in the same call.
    assert_eq!(
        f.computer(&id).status().state,
        computer_takeover::State::Handback
    );
    assert_eq!(
        f.post_bearer(&id, "handback", &control, json!({}))
            .await
            .status,
        401
    );
    assert_eq!(
        f.post_bearer(&id, "takeover", &control, json!({ "reason": "again" }))
            .await
            .status,
        401
    );
    let events = audit_ops(&f, &id, &op).await;
    let ops: Vec<&str> = events.iter().map(|e| e["op"].as_str().unwrap()).collect();
    assert_eq!(
        &ops[ops.len() - 2..],
        ["token_revoked", "release"],
        "{ops:?}"
    );
}

#[tokio::test]
async fn revoking_over_http_closes_an_open_stream_at_once_not_at_the_next_recheck() {
    // The re-check interval is at its 5 s ceiling: only the push can close the stream quickly.
    let f = Fixture::start_with(|c| c.reauth_interval_ms = 5_000).await;
    let id = f.create_probe().await;
    let op = f.mint(&id, "operator", 600).await;
    let view = f.mint(&id, "view", 600).await;
    let (mut c, close) = rfb_client(ws_ok(&f, &id, &view).await).await;
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    c.read_update().await.unwrap();
    let t0 = Instant::now();
    let r = revoke(&f, &id, Some(&op), &token_id(&view)).await;
    assert_eq!(r.json()["outcome"], "revoked");
    wait_closed(&mut c, &close).await;
    let took = t0.elapsed();
    assert!(
        took < Duration::from_millis(1500),
        "push-close took {took:?} (the timer would take up to 5 s)"
    );
    assert_eq!(close.lock().unwrap().as_ref().map(|c| c.0), Some(1008));
    assert_eq!(
        f.state
            .metrics
            .streams_closed_pushed
            .load(Ordering::Relaxed),
        1
    );
    eprintln!("MEASURE http revoke->close (reauth interval 5000 ms): {took:?}");
}

#[tokio::test]
async fn revoke_all_closes_every_open_stream_at_once() {
    let f = Fixture::start_with(|c| c.reauth_interval_ms = 5_000).await;
    let id = f.create_probe().await;
    let op = f.mint(&id, "operator", 600).await;
    let mut streams = Vec::new();
    for s in ["view", "control", "view"] {
        let t = f.mint(&id, s, 600).await;
        let (mut c, close) = rfb_client(ws_ok(&f, &id, &t).await).await;
        c.set_encodings(&[0]).await.unwrap();
        c.request_full().await.unwrap();
        c.read_update().await.unwrap();
        streams.push((c, close));
    }
    let t0 = Instant::now();
    let r = call(
        &f,
        "POST",
        &format!("{}/revoke-all", tokens_path(&id)),
        Some(&op),
        TENANT,
        Some(json!({})),
    )
    .await;
    assert_eq!(r.json()["count"], 3);
    for (c, close) in &mut streams {
        wait_closed(c, close).await;
    }
    assert!(
        t0.elapsed() < Duration::from_millis(2000),
        "{:?}",
        t0.elapsed()
    );
    assert_eq!(
        f.state
            .metrics
            .streams_closed_pushed
            .load(Ordering::Relaxed),
        3
    );
}

#[tokio::test]
async fn deleting_the_computer_ends_its_streams_immediately_too() {
    let f = Fixture::start_with(|c| c.reauth_interval_ms = 5_000).await;
    let id = f.create_probe().await;
    let view = f.mint(&id, "view", 600).await;
    let (mut c, close) = rfb_client(ws_ok(&f, &id, &view).await).await;
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    c.read_update().await.unwrap();
    let t0 = Instant::now();
    let r = call(
        &f,
        "DELETE",
        &format!("/v1/computers/{id}"),
        None,
        TENANT,
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    wait_closed(&mut c, &close).await;
    assert!(
        t0.elapsed() < Duration::from_millis(1500),
        "{:?}",
        t0.elapsed()
    );
}

// ---- the agent --------------------------------------------------------------------------------

async fn guard(f: &Fixture, id: &str, token: &str, epoch: Option<&str>) -> Resp {
    let q = epoch.map(|e| format!("?epoch={e}")).unwrap_or_default();
    call(
        f,
        "GET",
        &format!("/v1/computers/{id}/agent/guard{q}"),
        Some(token),
        TENANT,
        None,
    )
    .await
}

async fn resume(f: &Fixture, id: &str, token: &str) -> Resp {
    call(
        f,
        "POST",
        &format!("/v1/computers/{id}/agent/resume"),
        Some(token),
        TENANT,
        None,
    )
    .await
}

#[tokio::test]
async fn the_agent_follows_a_takeover_a_handback_and_a_resume_through_the_guard() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let agent = f.mint(&id, "agent", 600).await;
    let control = f.mint(&id, "control", 600).await;
    let op = f.mint(&id, "operator", 600).await;

    let g = guard(&f, &id, &agent, None).await;
    assert_eq!(g.status, 200);
    assert_eq!(
        g.json(),
        json!({ "may_inject": true, "reason": null, "state": "agent_control", "epoch": 1, "presented_epoch": 1 })
    );

    // A human takes over: the agent is told, and resume is refused while they hold.
    assert_eq!(
        f.post_bearer(&id, "takeover", &control, json!({ "reason": "look" }))
            .await
            .status,
        200
    );
    let g = guard(&f, &id, &agent, Some("1")).await.json();
    assert_eq!(
        (
            g["may_inject"].clone(),
            g["reason"].clone(),
            g["state"].clone(),
            g["epoch"].clone()
        ),
        (
            json!(false),
            json!("human_holds"),
            json!("human_control"),
            json!(2)
        )
    );
    let r = resume(&f, &id, &agent).await;
    assert_eq!(
        (r.status, r.json()),
        (409, json!({ "error": "refused", "reason": "human_holds" }))
    );

    // Hands back: nobody may inject until the agent re-syncs.
    assert_eq!(
        f.post_bearer(&id, "handback", &control, json!({}))
            .await
            .status,
        200
    );
    let g = guard(&f, &id, &agent, Some("1")).await.json();
    assert_eq!(
        (
            g["may_inject"].clone(),
            g["reason"].clone(),
            g["state"].clone()
        ),
        (json!(false), json!("pending_resync"), json!("handback"))
    );

    // Resume returns the new fencing epoch; the old one is stale, the new one works.
    let r = resume(&f, &id, &agent).await;
    assert_eq!(
        (r.status, r.json()),
        (200, json!({ "epoch": 4, "state": "agent_control" }))
    );
    let g = guard(&f, &id, &agent, Some("1")).await.json();
    assert_eq!(
        (g["may_inject"].clone(), g["reason"].clone()),
        (json!(false), json!("stale_epoch"))
    );
    let g = guard(&f, &id, &agent, Some("4")).await.json();
    assert_eq!(
        (g["may_inject"].clone(), g["reason"].clone()),
        (json!(true), json!(null))
    );

    // Resuming again is idempotent: same epoch, no new event.
    let events_before = audit_ops(&f, &id, &op).await.len();
    let r = resume(&f, &id, &agent).await;
    assert_eq!(r.json(), json!({ "epoch": 4, "state": "agent_control" }));
    assert_eq!(audit_ops(&f, &id, &op).await.len(), events_before);

    // The resume that mattered names the credential that made it.
    let events = audit_ops(&f, &id, &op).await;
    let e = events.iter().find(|e| e["op"] == "agent_resume").unwrap();
    assert_eq!(e["actor"], "agent");
    assert_eq!(e["detail"], format!("token={}", token_id(&agent)));

    // A suspension stops the agent too.
    assert_eq!(
        f.post_bearer(&id, "suspend", &op, json!({ "reason": "freeze" }))
            .await
            .status,
        200
    );
    assert_eq!(
        guard(&f, &id, &agent, None).await.json()["reason"],
        "suspended"
    );
    assert_eq!(
        resume(&f, &id, &agent).await.json(),
        json!({ "error": "refused", "reason": "suspended" })
    );
}

#[tokio::test]
async fn guard_is_a_query_that_leaves_no_trace_and_validates_what_it_is_given() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let agent = f.mint(&id, "agent", 600).await;
    let op = f.mint(&id, "operator", 600).await;
    let before = audit_ops(&f, &id, &op).await.len();
    for _ in 0..50 {
        guard(&f, &id, &agent, Some("999")).await;
        guard(&f, &id, &agent, None).await;
    }
    assert_eq!(
        audit_ops(&f, &id, &op).await.len(),
        before,
        "100 refused queries wrote nothing"
    );
    for bad in [
        "abc",
        "-1",
        "1.5",
        "",
        "99999999999999999999999",
        "1%20",
        "0x10",
    ] {
        let r = guard(&f, &id, &agent, Some(bad)).await;
        assert_eq!(r.status, 400, "epoch={bad:?}");
        assert_eq!(r.json(), json!({ "error": "bad_epoch" }));
    }
    assert_eq!(
        guard(&f, &id, &agent, Some("18446744073709551615"))
            .await
            .status,
        200
    );
}

#[tokio::test]
async fn scopes_do_not_cross_the_agent_boundary_in_either_direction() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let agent = f.mint(&id, "agent", 600).await;
    // An agent token can do nothing but resume and guard.
    for (m, p, b) in [
        (
            "POST",
            format!("/v1/computers/{id}/takeover"),
            Some(json!({})),
        ),
        (
            "POST",
            format!("/v1/computers/{id}/handback"),
            Some(json!({})),
        ),
        (
            "POST",
            format!("/v1/computers/{id}/revoke"),
            Some(json!({})),
        ),
        (
            "POST",
            format!("/v1/computers/{id}/suspend"),
            Some(json!({})),
        ),
        (
            "POST",
            format!("/v1/computers/{id}/unsuspend"),
            Some(json!({})),
        ),
        ("GET", format!("/v1/computers/{id}/audit"), None),
        ("GET", tokens_path(&id), None),
        (
            "DELETE",
            format!("{}/{}", tokens_path(&id), token_id(&agent)),
            None,
        ),
        (
            "POST",
            format!("{}/revoke-all", tokens_path(&id)),
            Some(json!({})),
        ),
    ] {
        assert_eq!(
            call(&f, m, &p, Some(&agent), TENANT, b).await.status,
            401,
            "{m} {p}"
        );
    }
    assert!(
        ws_connect(f.addr, &id, &agent, Some(TENANT), Some(ORIGIN))
            .await
            .is_err(),
        "an agent cannot watch"
    );
    // Nobody else can speak for the agent.
    for scope in ["view", "control", "operator"] {
        let t = f.mint(&id, scope, 600).await;
        assert_eq!(resume(&f, &id, &t).await.status, 401, "{scope} resume");
        assert_eq!(guard(&f, &id, &t, None).await.status, 401, "{scope} guard");
    }
    // An agent token on another Computer is just as useless.
    let other = sleeper(&f).await;
    assert_eq!(resume(&f, &other, &agent).await.status, 401);
    assert_eq!(guard(&f, &other, &agent, None).await.status, 401);
}

#[tokio::test]
async fn a_replayed_or_revoked_agent_token_is_refused_and_a_closed_computer_answers_gone() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let agent = f.mint(&id, "agent", 600).await;
    let op = f.mint(&id, "operator", 600).await;
    assert_eq!(resume(&f, &id, &agent).await.status, 200);
    assert_eq!(
        revoke(&f, &id, Some(&op), &token_id(&agent)).await.json()["outcome"],
        "revoked"
    );
    // The very same request, replayed byte for byte.
    assert_eq!(resume(&f, &id, &agent).await.status, 401);
    assert_eq!(guard(&f, &id, &agent, None).await.status, 401);
    // Expiry works the same way.
    let short = f.mint(&id, "agent", 1).await;
    assert_eq!(guard(&f, &id, &short, None).await.status, 200);
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert_eq!(guard(&f, &id, &short, None).await.status, 401);
    // After the Computer is gone, so is every answer.
    let live = f.mint(&id, "agent", 600).await;
    f.computer(&id).close("test");
    let r = resume(&f, &id, &live).await;
    assert!(matches!(r.status, 404 | 410), "{}", r.status);
}

#[tokio::test]
async fn agent_resume_floods_cannot_grow_the_audit_log_without_bound() {
    let f = Fixture::start().await;
    let id = sleeper(&f).await;
    let agent = f.mint(&id, "agent", 600).await;
    let control = f.mint(&id, "control", 600).await;
    let op = f.mint(&id, "operator", 600).await;
    assert_eq!(
        f.post_bearer(&id, "takeover", &control, json!({ "reason": "x" }))
            .await
            .status,
        200
    );
    for _ in 0..200 {
        assert_eq!(resume(&f, &id, &agent).await.status, 409);
    }
    let events = audit_ops(&f, &id, &op).await;
    assert!(
        events.len() < 30,
        "{} events after 200 refused resumes",
        events.len()
    );
    assert!(events.iter().filter(|e| e["op"] == "agent_resume").count() <= 16);
}
