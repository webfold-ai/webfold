#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The REST surface: create/status/delete, token minting, operator actions, limits.

mod support;

use serde_json::json;
use support::*;

#[tokio::test]
async fn create_status_delete_and_the_hardening_report() {
    let f = Fixture::start().await;
    let (status, v) = f
        .create(json!({ "width": 640, "height": 480, "workload": "sleeper" }))
        .await;
    assert_eq!(status, 201, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("cmp_"));
    assert_eq!(v["state"], "agent_control");
    assert_eq!(v["size"], json!({ "width": 640, "height": 480 }));
    // The tier is named honestly: this backend shares the host kernel and network.
    assert_eq!(
        v["isolation"],
        json!({ "tier": "process", "shared_kernel": true, "network_isolated": false, "pid_isolated": false })
    );
    assert_eq!(v["hardening"]["no_new_privs"], true);
    assert_eq!(v["hardening"]["env_scrubbed"], true);
    assert!(["enforced", "unavailable"]
        .contains(&v["hardening"]["landlock"]["status"].as_str().unwrap()));
    // No secret, path, pid or cookie is exposed.
    let text = v.to_string();
    assert!(
        !text.contains("Xauthority")
            && !text.contains("cookie")
            && !text.contains("\"pid\"")
            && !text.contains("\"pids\"")
    );

    let r = http(
        f.addr,
        "GET",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["workloads"][0]["running"], true);
    let r = http(
        f.addr,
        "DELETE",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    let r = http(
        f.addr,
        "DELETE",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 404, "a second delete finds nothing");
}

#[tokio::test]
async fn token_minting_clamps_ttl_and_rejects_bad_scopes() {
    let f = Fixture::start_with(|c| c.max_token_ttl_secs = 30).await;
    let (_, v) = f
        .create(json!({ "workload": "sleeper", "width": 640, "height": 480 }))
        .await;
    let id = v["id"].as_str().unwrap();
    let r = http(
        f.addr,
        "POST",
        &format!("/v1/computers/{id}/tokens"),
        &[("x-ptyktos-tenant", TENANT)],
        Some(
            json!({ "scope": "view", "ttl_secs": 99999 })
                .to_string()
                .as_bytes(),
        ),
    )
    .await;
    assert_eq!(r.status, 201);
    assert_eq!(
        r.json()["expires_in_secs"],
        30,
        "ttl is clamped to the configured maximum"
    );
    assert_eq!(r.header("cache-control"), Some("no-store"));
    for body in [
        json!({ "scope": "admin" }),
        json!({ "scope": "" }),
        json!({}),
        json!({ "scope": "view", "extra": 1 }),
    ] {
        let r = http(
            f.addr,
            "POST",
            &format!("/v1/computers/{id}/tokens"),
            &[("x-ptyktos-tenant", TENANT)],
            Some(body.to_string().as_bytes()),
        )
        .await;
        assert_eq!(r.status, 400, "{body}");
    }
}

#[tokio::test]
async fn computer_limits_apply_per_tenant() {
    let f = Fixture::start_with(|c| {
        c.max_computers_per_tenant = 2;
    })
    .await;
    for _ in 0..2 {
        let (s, _) = f
            .create(json!({ "workload": "sleeper", "width": 640, "height": 480 }))
            .await;
        assert_eq!(s, 201);
    }
    let (s, v) = f
        .create(json!({ "workload": "sleeper", "width": 640, "height": 480 }))
        .await;
    assert_eq!(s, 429, "{v}");
    assert_eq!(v["error"], "computer_limit");
    // Another tenant is unaffected.
    let r = http(
        f.addr,
        "POST",
        "/v1/computers",
        &[("x-ptyktos-tenant", "other-tenant")],
        Some(
            json!({ "workload": "sleeper", "width": 640, "height": 480 })
                .to_string()
                .as_bytes(),
        ),
    )
    .await;
    assert_eq!(r.status, 201);
}

#[tokio::test]
async fn operator_endpoints_suspend_revoke_and_unsuspend() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let ops = f.mint(&id, "operator", 120).await;
    let ctl = f.mint(&id, "control", 120).await;
    let view = f.mint(&id, "view", 120).await;

    assert_eq!(
        f.post_bearer(&id, "takeover", &ctl, json!({})).await.status,
        200
    );
    // Only an operator token may revoke / suspend.
    for t in [&ctl, &view] {
        assert_eq!(
            f.post_bearer(&id, "revoke", t, json!({ "reason": "x" }))
                .await
                .status,
            401
        );
        assert_eq!(
            f.post_bearer(&id, "suspend", t, json!({ "reason": "x" }))
                .await
                .status,
            401
        );
    }
    let r = f
        .post_bearer(&id, "revoke", &ops, json!({ "reason": "abuse" }))
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["state"], "handback");
    // Revoking again: nothing to revoke.
    let r = f
        .post_bearer(&id, "revoke", &ops, json!({ "reason": "again" }))
        .await;
    assert_eq!(r.status, 409);
    assert_eq!(r.json()["reason"], "nothing_to_revoke");

    let r = f
        .post_bearer(&id, "suspend", &ops, json!({ "reason": "incident" }))
        .await;
    assert_eq!(r.json()["state"], "suspended");
    // While suspended the human cannot take over.
    let r = f.post_bearer(&id, "takeover", &ctl, json!({})).await;
    assert_eq!(r.status, 409);
    assert_eq!(r.json()["reason"], "suspended");
    let r = f
        .post_bearer(&id, "unsuspend", &ops, json!({ "reason": "ok" }))
        .await;
    assert_eq!(r.json()["state"], "handback");
    // Reasons are bounded.
    let r = f
        .post_bearer(&id, "suspend", &ops, json!({ "reason": "x".repeat(300) }))
        .await;
    assert_eq!(r.status, 409);
    assert_eq!(r.json()["reason"], "invalid_input");
}

#[tokio::test]
async fn metrics_are_exposed_to_the_proxy_only_and_never_contain_tokens() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let t = f.mint(&id, "view", 60).await;
    let (_c, _) = rfb_client(ws_ok(&f, &id, &t).await).await;
    let r = http(f.addr, "GET", "/metrics", &[], None).await;
    assert_eq!(r.status, 200);
    let text = String::from_utf8_lossy(&r.body).into_owned();
    assert!(text.contains("computer_gateway_computers_live 1"), "{text}");
    assert!(text.contains("computer_gateway_streams_open 1"));
    assert!(text.contains("computer_gateway_streams_opened_total 1"));
    let secret = t.rsplit('.').next().unwrap();
    assert!(
        !text.contains(secret) && !text.contains(&id),
        "metrics must not carry tokens or ids"
    );
}

#[tokio::test]
async fn list_is_tenant_scoped_empty_when_none_and_excludes_destroyed() {
    let f = Fixture::start().await;
    let list = |tenant: &'static str| {
        let addr = f.addr;
        async move {
            http(
                addr,
                "GET",
                "/v1/computers",
                &[("x-ptyktos-tenant", tenant)],
                None,
            )
            .await
        }
    };

    // A tenant with nothing live gets an empty list, not an error.
    let r = list(TENANT).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json(), json!({ "computers": [] }));

    // Two Computers for `acme`, one for another tenant.
    let mut mine = Vec::new();
    for _ in 0..2 {
        let (s, v) = f
            .create(json!({ "workload": "sleeper", "width": 640, "height": 480 }))
            .await;
        assert_eq!(s, 201, "{v}");
        mine.push(v["id"].as_str().unwrap().to_string());
    }
    mine.sort();
    let r = http(
        f.addr,
        "POST",
        "/v1/computers",
        &[("x-ptyktos-tenant", "other-tenant")],
        Some(
            json!({ "workload": "sleeper", "width": 640, "height": 480 })
                .to_string()
                .as_bytes(),
        ),
    )
    .await;
    assert_eq!(r.status, 201);
    let theirs = r.json()["id"].as_str().unwrap().to_string();

    let r = list(TENANT).await;
    assert_eq!(r.status, 200);
    let v = r.json();
    let ids: Vec<String> = v["computers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, mine, "own Computers only, in id order");
    assert!(
        !ids.contains(&theirs),
        "another tenant's Computer is never listed"
    );
    // Each entry is the single-Computer status; nothing secret or host-internal is exposed.
    assert_eq!(
        v["computers"][0]["size"],
        json!({ "width": 640, "height": 480 })
    );
    let text = v.to_string();
    assert!(
        !text.contains("Xauthority")
            && !text.contains("cookie")
            && !text.contains("token")
            && !text.contains("\"pid\"")
            && !text.contains("\"pids\"")
    );

    // The other tenant sees exactly its own.
    let r = list("other-tenant").await;
    assert_eq!(r.status, 200);
    let v = r.json();
    assert_eq!(v["computers"].as_array().unwrap().len(), 1);
    assert_eq!(v["computers"][0]["id"], theirs.as_str());

    // A destroyed Computer drops out.
    let r = http(
        f.addr,
        "DELETE",
        &format!("/v1/computers/{}", mine[0]),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    let v = list(TENANT).await.json();
    assert_eq!(v["computers"].as_array().unwrap().len(), 1);
    assert_eq!(v["computers"][0]["id"], mine[1].as_str());
}

#[tokio::test]
async fn list_requires_the_trusted_tenant_header() {
    let f = Fixture::start().await;
    let r = http(f.addr, "GET", "/v1/computers", &[], None).await;
    assert_eq!(r.status, 401);
    // The tenant is never taken from the query string.
    let r = http(f.addr, "GET", "/v1/computers?tenant=acme", &[], None).await;
    assert_eq!(r.status, 401);
}
