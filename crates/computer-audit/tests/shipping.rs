#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The HTTP side: the bounded client, the audit-batch and anchor receivers' contract, and the
//! replicator that tails the local files and survives an unreliable receiver.

mod common;

use common::server::{Resp, Server};
use common::*;
use computer_audit::{
    parse_anchor_file, parse_log, verify_with_anchor, AnchorSink, AuditError, AuditSink,
    HttpAnchorSink, HttpAuditSink, HttpRequest, HttpSinkConfig, HttpTransport, PlainHttp,
    Replicator, ReplicatorConfig, SignedAnchor, VerifyOptions, WebhookSecret,
};
use computer_takeover::Event;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn get(url: &str) -> Result<computer_audit::HttpResponse, AuditError> {
    PlainHttp::default().send(&HttpRequest {
        method: "GET",
        url,
        headers: &[],
        body: b"",
    })
}

#[test]
fn the_client_sends_a_well_formed_request_and_reads_each_response_framing() {
    let s = Server::start(|r| {
        match r.path.split('?').next().unwrap_or("") {
        "/len" => Resp::Status(200, b"hello".to_vec()),
        "/chunked" => Resp::Raw(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n".to_vec()),
        "/eof" => Resp::Raw(b"HTTP/1.1 201 Created\r\nConnection: close\r\n\r\nuntil-close".to_vec()),
        "/404" => Resp::Status(404, b"nope".to_vec()),
        _ => Resp::Status(500, vec![]),
    }
    });
    let r = get(&s.url("/len")).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"hello"[..]));
    assert_eq!(get(&s.url("/chunked")).unwrap().body, b"abcde");
    let r = get(&s.url("/eof")).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (201, &b"until-close"[..]));
    assert_eq!(get(&s.url("/404")).unwrap().status, 404);
    let hdrs = vec![("X-Test".to_string(), "1".to_string())];
    let r = PlainHttp::default()
        .send(&HttpRequest {
            method: "POST",
            url: &s.url("/len?a=b"),
            headers: &hdrs,
            body: b"payload",
        })
        .unwrap();
    assert_eq!(r.status, 200);
    let seen = s.seen();
    let post = seen.last().unwrap();
    assert_eq!(
        (post.method.as_str(), post.path.as_str()),
        ("POST", "/len?a=b")
    );
    assert_eq!(post.body, b"payload");
    assert_eq!(post.header("x-test"), Some("1"));
    assert_eq!(post.header("connection"), Some("close"));
}

#[test]
fn the_client_is_bounded_and_refuses_what_it_should() {
    let s = Server::start(|r| match r.path.as_str() {
        "/big" => Resp::Status(200, vec![b'x'; 5000]),
        "/lying" => Resp::Raw(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nshort".to_vec()),
        "/garbage" => Resp::Raw(b"\x00\x01 not http".to_vec()),
        "/hang" => Resp::Hang,
        _ => Resp::Status(200, vec![]),
    });
    let small = PlainHttp {
        max_response: 1000,
        io_timeout: Duration::from_millis(300),
        total_timeout: Duration::from_millis(800),
        ..PlainHttp::default()
    };
    let try_get = |p: &str| {
        small.send(&HttpRequest {
            method: "GET",
            url: &s.url(p),
            headers: &[],
            body: b"",
        })
    };
    assert!(matches!(
        try_get("/big"),
        Err(AuditError::Http {
            retryable: false,
            ..
        })
    ));
    assert!(matches!(
        try_get("/lying"),
        Err(AuditError::Http {
            retryable: true,
            ..
        })
    ));
    assert!(matches!(try_get("/garbage"), Err(AuditError::Http { .. })));
    let t = Instant::now();
    assert!(matches!(
        try_get("/hang"),
        Err(AuditError::Http {
            retryable: true,
            ..
        })
    ));
    assert!(
        t.elapsed() < Duration::from_secs(3),
        "a silent server cannot stall the caller"
    );
    // Refused port, https, header injection.
    let closed = {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
    };
    assert!(matches!(
        get(&format!("http://{closed}/")),
        Err(AuditError::Http {
            retryable: true,
            ..
        })
    ));
    assert!(matches!(
        get("https://example.invalid/"),
        Err(AuditError::Http {
            retryable: false,
            ..
        })
    ));
    let evil = vec![("X-A".to_string(), "v\r\nX-B: 1".to_string())];
    assert!(PlainHttp::default()
        .send(&HttpRequest {
            method: "GET",
            url: &s.url("/"),
            headers: &evil,
            body: b""
        })
        .is_err());
}

fn sink_cfg(url: String) -> HttpSinkConfig {
    HttpSinkConfig {
        url,
        bearer: Some("tok".into()),
        secret: Some(
            WebhookSecret::parse("whsec_dGVzdC1zZWNyZXQtdmFsdWUtMDEyMzQ1Njc4OQ==").unwrap(),
        ),
        tenant: Some("acme".into()),
    }
}

#[test]
fn an_audit_batch_is_canonical_json_signed_under_the_webhook_contract() {
    let s = Server::start(|_| Resp::Status(200, vec![]));
    let w = World::new("c-http");
    let evs = lifetime(&w, 1, true);
    let mut sink = HttpAuditSink::new(
        "c-http",
        sink_cfg(s.url("/audit")),
        Box::new(PlainHttp::default()),
    )
    .unwrap();
    sink.append(&evs[..3]).unwrap();
    sink.append(&evs[3..]).unwrap();
    let seen = s.seen();
    assert_eq!(seen.len(), 2);
    let r = &seen[0];
    assert_eq!(r.header("authorization"), Some("Bearer tok"));
    assert_eq!(r.header("webhook-id"), Some("c-http:0"));
    assert_eq!(seen[1].header("webhook-id"), Some("c-http:3"));
    // Canonical: keys sorted, no whitespace.
    let text = String::from_utf8(r.body.clone()).unwrap();
    assert!(
        text.starts_with(r#"{"computer":"c-http","events":[{"actor":"#),
        "{text}"
    );
    assert!(text.contains(r#"],"first_seq":0,"tenant":"acme"}"#));
    assert!(!text.contains(": ") && !text.contains(", "));
    // The signature is the one the secret produces over id, timestamp and the exact body.
    let ts: i64 = r.header("webhook-timestamp").unwrap().parse().unwrap();
    let secret = WebhookSecret::parse("whsec_dGVzdC1zZWNyZXQtdmFsdWUtMDEyMzQ1Njc4OQ==").unwrap();
    assert_eq!(
        r.header("webhook-signature").unwrap(),
        secret.sign("c-http:0", ts, &r.body).unwrap()
    );
    // The batch decodes back into the same events.
    #[derive(serde::Deserialize)]
    struct B {
        events: Vec<Event>,
    }
    let b: B = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(b.events, evs[..3]);
}

#[test]
fn http_statuses_map_to_retry_or_refusal_and_the_tail_only_advances_on_success() {
    let status = Arc::new(Mutex::new(503u16));
    let st = status.clone();
    let s = Server::start(move |_| Resp::Status(*st.lock().unwrap(), vec![]));
    let w = World::new("c-st");
    let evs = lifetime(&w, 1, true);
    let mut sink = HttpAuditSink::new(
        "c-st",
        sink_cfg(s.url("/a")),
        Box::new(PlainHttp::default()),
    )
    .unwrap();
    for (code, retryable) in [
        (503, true),
        (429, true),
        (408, true),
        (400, false),
        (401, false),
        (404, false),
    ] {
        *status.lock().unwrap() = code;
        match sink.append(&evs[..2]) {
            Err(AuditError::Http { retryable: r, .. }) => assert_eq!(r, retryable, "{code}"),
            other => panic!("{code}: {other:?}"),
        }
        assert_eq!(sink.tail().next_seq, 0);
    }
    *status.lock().unwrap() = 409;
    assert!(matches!(
        sink.append(&evs[..2]),
        Err(AuditError::Chain { .. })
    ));
    *status.lock().unwrap() = 200;
    sink.append(&evs[..2]).unwrap();
    assert_eq!(sink.tail().next_seq, 2);
    // A replay of the same batch is refused locally, before any request.
    let n = s.seen().len();
    assert!(matches!(
        sink.append(&evs[..2]),
        Err(AuditError::Discontinuity { .. })
    ));
    assert_eq!(s.seen().len(), n);
}

#[test]
fn an_anchor_is_posted_as_the_signed_note_and_a_conflict_is_not_retried() {
    let status = Arc::new(Mutex::new(200u16));
    let st = status.clone();
    let s = Server::start(move |_| Resp::Status(*st.lock().unwrap(), vec![]));
    let w = World::new("c-anc");
    lifetime(&w, 1, true);
    let anchors = parse_anchor_file(&w.anchors(), &std::fs::read(w.anchors()).unwrap())
        .unwrap()
        .anchors;
    let mut sink = HttpAnchorSink::new(sink_cfg(s.url("/anchors")), Box::new(PlainHttp::default()));
    sink.publish(&anchors[0]).unwrap();
    sink.publish(&anchors[0]).unwrap(); // idempotent locally
    let seen = s.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].body, anchors[0].to_bytes());
    assert_eq!(seen[0].header("idempotency-key"), Some("c-anc/0"));
    assert_eq!(seen[0].header("x-anchor-seq"), Some("0"));
    // The body is exactly what a C2SP signed-note verifier expects.
    assert_eq!(SignedAnchor::parse(&seen[0].body).unwrap(), anchors[0]);
    *status.lock().unwrap() = 409;
    assert!(matches!(
        sink.publish(&anchors[1]),
        Err(AuditError::AnchorConflict { seq: 1 })
    ));
    *status.lock().unwrap() = 502;
    assert!(matches!(
        sink.publish(&anchors[1]),
        Err(AuditError::Http {
            retryable: true,
            ..
        })
    ));
}

/// A receiver that stores batches idempotently by webhook-id, like the contract says, and fails
/// the first `outage` requests with 503.
struct Receiver {
    events: Mutex<BTreeMap<u64, Event>>,
    anchors: Mutex<BTreeMap<u64, Vec<u8>>>,
    outage: Mutex<u32>,
}

#[test]
fn the_replicator_ships_through_an_outage_and_the_receivers_copy_verifies_on_its_own() {
    let rx = Arc::new(Receiver {
        events: Mutex::new(BTreeMap::new()),
        anchors: Mutex::new(BTreeMap::new()),
        outage: Mutex::new(6),
    });
    let r2 = rx.clone();
    let server = Server::start(move |req| {
        {
            let mut o = r2.outage.lock().unwrap();
            if *o > 0 {
                *o -= 1;
                return Resp::Status(503, vec![]);
            }
        }
        if req.path.starts_with("/audit") {
            #[derive(serde::Deserialize)]
            struct B {
                events: Vec<Event>,
            }
            let b: B = serde_json::from_slice(&req.body).unwrap();
            let mut g = r2.events.lock().unwrap();
            for e in b.events {
                if let Some(old) = g.get(&e.seq) {
                    if *old != e {
                        return Resp::Status(409, vec![]);
                    }
                }
                g.insert(e.seq, e);
            }
            Resp::Status(200, vec![])
        } else {
            let a = SignedAnchor::parse(&req.body).unwrap();
            let mut g = r2.anchors.lock().unwrap();
            if let Some(old) = g.get(&a.anchor.seq) {
                if old != &req.body {
                    return Resp::Status(409, vec![]);
                }
            }
            g.insert(a.anchor.seq, req.body.clone());
            Resp::Status(200, vec![])
        }
    });
    let w = World::new("c-repl");
    let local = lifetime(&w, 4, true);
    let fast = ReplicatorConfig {
        interval: Duration::from_millis(20),
        batch_events: 5,
        backoff_max: Duration::from_millis(100),
        ..ReplicatorConfig::default()
    };
    let rep = Replicator::spawn(
        w.log(),
        w.anchors(),
        Some(Box::new(
            HttpAuditSink::new(
                "c-repl",
                sink_cfg(server.url("/audit")),
                Box::new(PlainHttp::default()),
            )
            .unwrap(),
        )),
        Some(Box::new(HttpAnchorSink::new(
            sink_cfg(server.url("/anchors")),
            Box::new(PlainHttp::default()),
        ))),
        fast,
    );
    let t = Instant::now();
    while !rep.is_done() {
        assert!(
            t.elapsed() < Duration::from_secs(30),
            "stats: {:?}",
            rep.stats()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let stats = rep.stats();
    assert!(
        stats.failures.load(std::sync::atomic::Ordering::Relaxed) >= 1,
        "the outage was exercised"
    );
    rep.shutdown();
    // The receiver now holds a complete copy, and it verifies without ever touching the local files.
    let events: Vec<Event> = rx.events.lock().unwrap().values().cloned().collect();
    assert_eq!(events, local);
    let anchors: Vec<SignedAnchor> = rx
        .anchors
        .lock()
        .unwrap()
        .values()
        .map(|b| SignedAnchor::parse(b).unwrap())
        .collect();
    let remote_log = parse_log(std::path::Path::new("remote"), &{
        let mut b = std::fs::read(w.log()).unwrap();
        b.truncate(b.iter().position(|c| *c == b'\n').unwrap() + 1);
        for e in &events {
            b.extend_from_slice(serde_json::to_string(e).unwrap().as_bytes());
            b.push(b'\n');
        }
        b
    })
    .unwrap();
    let report =
        verify_with_anchor(&remote_log, &anchors, &VerifyOptions::new(w.trusted())).unwrap();
    assert!(report.sealed);
    assert_eq!(report.events, local.len() as u64);
}

#[test]
fn the_replicator_notices_when_the_receiver_holds_different_history() {
    let server = Server::start(|_| Resp::Status(409, vec![]));
    let w = World::new("c-fork");
    lifetime(&w, 1, true);
    let rep = Replicator::spawn(
        w.log(),
        w.anchors(),
        Some(Box::new(
            HttpAuditSink::new(
                "c-fork",
                sink_cfg(server.url("/audit")),
                Box::new(PlainHttp::default()),
            )
            .unwrap(),
        )),
        None,
        ReplicatorConfig {
            interval: Duration::from_millis(10),
            batch_events: 100,
            backoff_max: Duration::from_millis(50),
            ..ReplicatorConfig::default()
        },
    );
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        !rep.is_done(),
        "a refused history is never reported as shipped"
    );
    assert!(
        rep.stats()
            .failures
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 2
    );
    assert!(rep
        .stats()
        .last_error
        .lock()
        .unwrap()
        .as_deref()
        .unwrap()
        .contains("different events"));
    rep.shutdown();
}
