#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The headless exec route: credentials, tenant binding, SSE resume and cancel.

mod support;

use computer_gateway::exec::{secret_hash, ExecSection, ExecService, ExecTokenConfig};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use support::*;

const ID: &str = "0123456789abcdef";
const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const OTHER_TENANT: &str = "globex";
const OTHER_ID: &str = "fedcba9876543210";
const OTHER_SECRET: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
const EXPIRED_ID: &str = "1111111111111111";
const EXPIRED_SECRET: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// Writes "one" (stdout), "two" (stderr), "three" (stdout), exits 0.
const WRITE: &str = r#"(module
  (import "wasi_snapshot_preview1" "fd_write" (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 100) "one")
  (data (i32.const 200) "two")
  (data (i32.const 300) "three")
  (func (export "_start")
    (i32.store (i32.const 0) (i32.const 100)) (i32.store (i32.const 4) (i32.const 3))
    (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 40)))
    (i32.store (i32.const 0) (i32.const 200)) (i32.store (i32.const 4) (i32.const 3))
    (drop (call $fd_write (i32.const 2) (i32.const 0) (i32.const 1) (i32.const 40)))
    (i32.store (i32.const 0) (i32.const 300)) (i32.store (i32.const 4) (i32.const 5))
    (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 40)))))"#;

/// Never returns; only a cancel (or the timeout) ends it.
const SPIN: &str = r#"(module
  (memory (export "memory") 1)
  (func (export "_start") (loop $l (br $l))))"#;

/// Puts the module in the artifact directory under its digest and returns the `argv[0]` naming it.
fn install(f: &Fixture, src: &str) -> String {
    let bytes = wat::parse_str(src).unwrap();
    let hex: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let dir = f.base.path().join("artifacts");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{hex}.wasm")), &bytes).unwrap();
    format!("sha256:{hex}")
}

fn token_cfg(
    id: &str,
    tenant: &str,
    secret: &str,
    expires_at_unix: Option<u64>,
) -> ExecTokenConfig {
    ExecTokenConfig {
        id: id.into(),
        tenant: tenant.into(),
        secret_sha256: secret_hash(tenant, secret),
        expires_at_unix,
    }
}

/// Turns the exec route on the way `main` does: the same build path, with three tokens.
fn enable(f: &Fixture) {
    let section = ExecSection {
        enabled: true,
        artifact_dir: Some(f.base.path().join("artifacts")),
        max_running_total: 8,
        max_running_per_tenant: 4,
        max_timeout_ms: 30_000,
        tokens: vec![
            token_cfg(ID, TENANT, SECRET, None),
            token_cfg(OTHER_ID, OTHER_TENANT, OTHER_SECRET, None),
            // Expired long ago: must be refused even with the right secret.
            token_cfg(EXPIRED_ID, TENANT, EXPIRED_SECRET, Some(1)),
        ],
        ..ExecSection::default()
    };
    let svc = ExecService::build(&section).unwrap();
    assert!(f.state.exec.set(Arc::new(svc)).is_ok());
}

fn auth(token_id: &str, secret: &str) -> String {
    format!("Bearer tcx1.{token_id}.{secret}")
}

fn good_auth() -> String {
    auth(ID, SECRET)
}

async fn submit(f: &Fixture, headers: &[(&str, &str)], body: Value) -> (u16, Value) {
    let r = http(
        f.addr,
        "POST",
        "/v1/exec",
        headers,
        Some(body.to_string().as_bytes()),
    )
    .await;
    (r.status, r.json())
}

async fn submit_as(f: &Fixture, prog: &str, timeout_ms: u64) -> String {
    let a = good_auth();
    let (status, v) = submit(
        f,
        &[("authorization", &a), ("x-ptyktos-tenant", TENANT)],
        json!({ "argv": [prog], "timeout_ms": timeout_ms }),
    )
    .await;
    assert_eq!(status, 201, "{v}");
    v["exec_id"].as_str().unwrap().to_string()
}

/// Undoes the chunked framing that hyper puts on a streamed body.
fn dechunk(raw: &[u8]) -> String {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(nl) = raw[i..].windows(2).position(|w| w == b"\r\n") {
        let size_line = std::str::from_utf8(&raw[i..i + nl]).unwrap();
        let size = usize::from_str_radix(size_line.split(';').next().unwrap().trim(), 16).unwrap();
        i += nl + 2;
        if size == 0 {
            break;
        }
        out.extend_from_slice(&raw[i..i + size]);
        i += size + 2;
    }
    String::from_utf8(out).unwrap()
}

/// Reads the event stream to its end (the exec is terminal) and returns the status and the SSE text.
async fn events(f: &Fixture, a: &str, tenant: &str, id: &str, from: Option<u64>) -> (u16, String) {
    let q = from.map(|n| format!("?from={n}")).unwrap_or_default();
    let r = http(
        f.addr,
        "GET",
        &format!("/v1/exec/{id}/events{q}"),
        &[("authorization", a), ("x-ptyktos-tenant", tenant)],
        None,
    )
    .await;
    let chunked = r
        .headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("transfer-encoding") && v.contains("chunked"));
    let text = if chunked {
        dechunk(&r.body)
    } else {
        String::from_utf8_lossy(&r.body).into_owned()
    };
    (r.status, text)
}

/// `(id, event kind)` for each SSE frame.
fn frames(sse: &str) -> Vec<(u64, String)> {
    sse.split("\n\n")
        .filter(|f| !f.trim().is_empty())
        .filter_map(|f| {
            let id = f
                .lines()
                .find_map(|l| l.strip_prefix("id: "))?
                .parse()
                .ok()?;
            let kind = f
                .lines()
                .find_map(|l| l.strip_prefix("event: "))?
                .to_string();
            Some((id, kind))
        })
        .collect()
}

#[tokio::test]
async fn the_route_is_absent_until_exec_is_enabled() {
    let f = Fixture::start().await;
    let prog = install(&f, WRITE);
    let a = good_auth();
    let (status, _) = submit(
        &f,
        &[("authorization", &a), ("x-ptyktos-tenant", TENANT)],
        json!({ "argv": [prog] }),
    )
    .await;
    assert_eq!(status, 404);
    let (status, _) = events(&f, &a, TENANT, "exe_00000000000000000000000000000000", None).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn every_bad_credential_is_refused_the_same_way() {
    let f = Fixture::start().await;
    enable(&f);
    let prog = install(&f, WRITE);
    let body = json!({ "argv": [prog] });
    let zeros = "0".repeat(64);
    let good = good_auth();
    let wrong_secret = auth(ID, &zeros);
    let unknown_id = auth("ffffffffffffffff", SECRET);
    let expired = auth(EXPIRED_ID, EXPIRED_SECRET);
    let not_a_token = "Bearer not-a-token".to_string();
    let other_secret = auth(OTHER_ID, SECRET);
    let cases: Vec<(&str, Vec<(&str, &str)>)> = vec![
        ("no credential", vec![("x-ptyktos-tenant", TENANT)]),
        (
            "wrong secret",
            vec![
                ("authorization", &wrong_secret),
                ("x-ptyktos-tenant", TENANT),
            ],
        ),
        (
            "unknown token id",
            vec![("authorization", &unknown_id), ("x-ptyktos-tenant", TENANT)],
        ),
        (
            "expired token",
            vec![("authorization", &expired), ("x-ptyktos-tenant", TENANT)],
        ),
        (
            "not a tcx1 token",
            vec![
                ("authorization", &not_a_token),
                ("x-ptyktos-tenant", TENANT),
            ],
        ),
        // The right secret for another tenant's token, presented under this tenant.
        (
            "other tenant's secret",
            vec![
                ("authorization", &other_secret),
                ("x-ptyktos-tenant", TENANT),
            ],
        ),
        // A valid token presented for a tenant it does not belong to.
        (
            "token for another tenant",
            vec![("authorization", &good), ("x-ptyktos-tenant", OTHER_TENANT)],
        ),
        ("no tenant header", vec![("authorization", &good)]),
        (
            "two authorization headers",
            vec![
                ("authorization", &good),
                ("authorization", &good),
                ("x-ptyktos-tenant", TENANT),
            ],
        ),
    ];
    for (name, headers) in cases {
        let (status, v) = submit(&f, &headers, body.clone()).await;
        assert_eq!(status, 401, "{name}: {v}");
        assert!(
            !v.to_string().contains(SECRET) && !v.to_string().contains(&zeros),
            "{name}: a refusal must not echo credentials"
        );
    }
    // The control: the same request with the right credential is admitted.
    let (status, v) = submit(
        &f,
        &[("authorization", &good), ("x-ptyktos-tenant", TENANT)],
        body,
    )
    .await;
    assert_eq!(status, 201, "{v}");
}

#[tokio::test]
async fn a_malformed_body_is_a_bad_request_not_a_crash() {
    let f = Fixture::start().await;
    enable(&f);
    let a = good_auth();
    let r = http(
        f.addr,
        "POST",
        "/v1/exec",
        &[("authorization", &a), ("x-ptyktos-tenant", TENANT)],
        Some(b"{not json"),
    )
    .await;
    assert_eq!(r.status, 400);
    assert_eq!(r.json()["error"], "bad_json");
}

#[tokio::test]
async fn an_exec_belongs_to_its_tenant_and_no_other_can_see_or_stop_it() {
    let f = Fixture::start().await;
    enable(&f);
    let spin = install(&f, SPIN);
    let id = submit_as(&f, &spin, 20_000).await;
    let mine = good_auth();
    let theirs = auth(OTHER_ID, OTHER_SECRET);

    // The other tenant's valid token finds nothing under its own tenant header.
    let (status, text) = events(&f, &theirs, OTHER_TENANT, &id, None).await;
    assert_eq!(status, 404, "{text}");
    let r = http(
        f.addr,
        "POST",
        &format!("/v1/exec/{id}/cancel"),
        &[
            ("authorization", &theirs),
            ("x-ptyktos-tenant", OTHER_TENANT),
        ],
        None,
    )
    .await;
    assert_eq!(r.status, 404, "a foreign tenant must not stop the exec");

    // The owner still sees it running and can stop it.
    let r = http(
        f.addr,
        "POST",
        &format!("/v1/exec/{id}/cancel"),
        &[("authorization", &mine), ("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 202);
    assert_eq!(r.json()["outcome"], "requested");
}

#[tokio::test]
async fn events_resume_from_any_sequence_number() {
    let f = Fixture::start().await;
    enable(&f);
    let prog = install(&f, WRITE);
    let id = submit_as(&f, &prog, 5_000).await;
    let a = good_auth();

    let (status, all) = events(&f, &a, TENANT, &id, Some(0)).await;
    assert_eq!(status, 200);
    let all_frames = frames(&all);
    assert!(all_frames.len() >= 3, "{all}");
    // Sequence numbers are contiguous from 0, and the stream is complete.
    for (i, (seq, _)) in all_frames.iter().enumerate() {
        assert_eq!(*seq, i as u64, "{all}");
    }
    assert_eq!(all_frames[0].1, "started");
    assert_eq!(all_frames.last().unwrap().1, "exit", "{all}");
    assert!(all_frames.iter().any(|(_, k)| k == "stdout"));
    assert!(all_frames.iter().any(|(_, k)| k == "stderr"));

    // A reader that holds up to event 2 resumes at 3 and gets exactly the rest, in order.
    let (status, rest) = events(&f, &a, TENANT, &id, Some(3)).await;
    assert_eq!(status, 200);
    assert_eq!(frames(&rest), all_frames[3..].to_vec(), "{rest}");

    // Resuming past the end yields the terminal state again, not an error.
    let (status, past) = events(&f, &a, TENANT, &id, Some(10_000)).await;
    assert_eq!(status, 200);
    assert!(frames(&past).is_empty(), "{past}");

    let (status, v) = {
        let r = http(
            f.addr,
            "GET",
            &format!("/v1/exec/{id}/events?from=soon"),
            &[("authorization", &a), ("x-ptyktos-tenant", TENANT)],
            None,
        )
        .await;
        (r.status, r.json())
    };
    assert_eq!(status, 400);
    assert_eq!(v["error"], "bad_from");
}

#[tokio::test]
async fn cancel_ends_a_running_exec_with_a_client_reason() {
    let f = Fixture::start().await;
    enable(&f);
    let spin = install(&f, SPIN);
    let id = submit_as(&f, &spin, 20_000).await;
    let a = good_auth();

    let r = http(
        f.addr,
        "POST",
        &format!("/v1/exec/{id}/cancel"),
        &[("authorization", &a), ("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 202);

    // The stream ends (the exec is terminal) with a cancelled event naming the client as the reason.
    let (status, sse) = events(&f, &a, TENANT, &id, Some(0)).await;
    assert_eq!(status, 200);
    let fr = frames(&sse);
    assert_eq!(
        fr.last().map(|(_, k)| k.as_str()),
        Some("cancelled"),
        "{sse}"
    );
    assert!(sse.contains("client"), "{sse}");
}

#[tokio::test]
async fn an_unknown_or_malformed_exec_id_is_not_found() {
    let f = Fixture::start().await;
    enable(&f);
    let a = good_auth();
    for id in ["exe_00000000000000000000000000000000", "not-an-id"] {
        let (status, _) = events(&f, &a, TENANT, id, None).await;
        assert_eq!(status, 404, "{id}");
    }
}
