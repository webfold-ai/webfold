#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Shipping end to end: the real gateway-side pipeline and replicator against the reference
//! receiver over real HTTP (and HTTPS). Outages, restarts, duplicates, reordering, tampering,
//! wrong signatures and a receiver that lost its data.

mod common;

use common::*;
use computer_audit::{
    parse_anchor_text, AuditSink, DurableAudit, FileAnchorSink, FileAuditSink, HttpAnchorSink,
    HttpAuditSink, HttpRequest, HttpResponse, HttpServer, HttpSinkConfig, HttpTransport,
    KeyRejection, KeyWindow, PlainHttp, Receiver, ReceiverConfig, Replicator, ReplicatorConfig,
    RequestHandler, ServerLimits, ServerRequest, ShipState, SignedAnchor, SoftKey, TlsHttp,
    TlsOptions, TrustSet, WebhookSecret,
};
use computer_takeover::{AuditHook, Event, Flush, Principal};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const WHSEC: &str = "whsec_dGVzdC1zZWNyZXQtdmFsdWUtMDEyMzQ1Njc4OQ==";
const BEARER: &str = "rx-bearer-0123456789abcdef";

type Seen = Arc<Mutex<Vec<(String, String, Option<u64>, usize)>>>;

struct Rx {
    root: PathBuf,
    _dir: tempfile::TempDir,
    server: Option<HttpServer>,
    /// Every request that reached the handler: (method, path, first_seq if a batch).
    seen: Seen,
    addr: SocketAddr,
}

fn receiver_cfg(root: &Path, trust: TrustSet) -> ReceiverConfig {
    let mut c = ReceiverConfig::new(root.to_path_buf(), trust);
    c.bearer = Some(Zeroizing::new(BEARER.to_string()));
    c.webhook_secret = Some(WebhookSecret::parse(WHSEC).unwrap());
    c
}

impl Rx {
    fn start(w: &World) -> Rx {
        Self::start_at(w, None, None)
    }

    /// `root`/`addr` given: restart a receiver over the same store on the same port.
    fn start_at(
        w: &World,
        root: Option<(PathBuf, tempfile::TempDir)>,
        addr: Option<SocketAddr>,
    ) -> Rx {
        let (root, dir) = match root {
            Some((r, d)) => (r, d),
            None => {
                let d = tempfile::tempdir().unwrap();
                (d.path().join("rx"), d)
            }
        };
        let trust = TrustSet::forever(&w.trusted());
        let receiver = Arc::new(Receiver::new(receiver_cfg(&root, trust)).unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (inner, s2) = (receiver.handler(), seen.clone());
        let handler: Arc<dyn RequestHandler> = Arc::new(move |req: &ServerRequest| {
            let first = serde_json::from_slice::<Value>(&req.body)
                .ok()
                .and_then(|v| v["first_seq"].as_u64());
            s2.lock()
                .unwrap()
                .push((req.method.clone(), req.path.clone(), first, req.body.len()));
            inner.handle(req)
        });
        let server = HttpServer::bind(
            addr.unwrap_or_else(|| "127.0.0.1:0".parse().unwrap()),
            ServerLimits::default(),
            handler,
        )
        .unwrap();
        let addr = server.local_addr();
        Rx {
            root,
            _dir: dir,
            server: Some(server),
            seen,
            addr,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    fn stop(&mut self) {
        self.server.take();
    }

    fn max_batch_body(&self) -> usize {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p, _, _)| m == "POST" && p == "/v1/audit")
            .map(|(_, _, _, n)| *n)
            .max()
            .unwrap_or(0)
    }

    fn batches(&self) -> Vec<u64> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p, _, _)| m == "POST" && p == "/v1/audit")
            .filter_map(|(_, _, f, _)| *f)
            .collect()
    }
}

fn cfg_for(url: String, tenant: Option<&str>) -> HttpSinkConfig {
    HttpSinkConfig {
        url,
        bearer: Some(BEARER.into()),
        secret: Some(WebhookSecret::parse(WHSEC).unwrap()),
        tenant: tenant.map(str::to_string),
    }
}

fn sinks(
    rx_addr: SocketAddr,
    computer: &str,
) -> (Box<dyn AuditSink>, Box<dyn computer_audit::AnchorSink>) {
    let base = format!("http://{rx_addr}");
    (
        Box::new(
            HttpAuditSink::new(
                computer,
                cfg_for(format!("{base}/v1/audit"), Some("acme")),
                Box::new(PlainHttp::default()),
            )
            .unwrap(),
        ),
        Box::new(
            HttpAnchorSink::new(
                cfg_for(format!("{base}/v1/anchors"), None),
                Box::new(PlainHttp::default()),
            )
            .for_computer(computer),
        ),
    )
}

fn fast(state: Option<PathBuf>) -> ReplicatorConfig {
    ReplicatorConfig {
        interval: Duration::from_millis(10),
        batch_events: 5,
        backoff_max: Duration::from_millis(120),
        jitter_seed: Some(11),
        state_path: state,
        ..ReplicatorConfig::default()
    }
}

fn wait(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn rx_get(rx: &Rx, path: &str) -> HttpResponse {
    let (id, ts) = ("get:read", 0);
    let _ = (id, ts);
    let secret = WebhookSecret::parse(WHSEC).unwrap();
    let now = (computer_audit::SystemWallClock.now_ms() / 1000) as i64;
    let headers = vec![
        ("Authorization".to_string(), format!("Bearer {BEARER}")),
        ("webhook-id".to_string(), "r".to_string()),
        ("webhook-timestamp".to_string(), now.to_string()),
        (
            "webhook-signature".to_string(),
            secret.sign("r", now, b"").unwrap(),
        ),
    ];
    PlainHttp::default()
        .send(&HttpRequest {
            method: "GET",
            url: &rx.url(path),
            headers: &headers,
            body: b"",
        })
        .unwrap()
}

use computer_audit::WallClock as _;

fn post(
    rx: &Rx,
    path: &str,
    body: &[u8],
    tweak: impl FnOnce(&mut Vec<(String, String)>),
) -> HttpResponse {
    let secret = WebhookSecret::parse(WHSEC).unwrap();
    let now = (computer_audit::SystemWallClock.now_ms() / 1000) as i64;
    let mut headers = vec![
        ("Authorization".to_string(), format!("Bearer {BEARER}")),
        ("webhook-id".to_string(), "p".to_string()),
        ("webhook-timestamp".to_string(), now.to_string()),
        (
            "webhook-signature".to_string(),
            secret.sign("p", now, body).unwrap(),
        ),
    ];
    tweak(&mut headers);
    PlainHttp::default()
        .send(&HttpRequest {
            method: "POST",
            url: &rx.url(path),
            headers: &headers,
            body,
        })
        .unwrap()
}

fn batch_body(computer: &str, events: &[Event], tenant: Option<&str>) -> Vec<u8> {
    let mut v = json!({ "computer": computer, "first_seq": events[0].seq, "events": events });
    if let Some(t) = tenant {
        v["tenant"] = json!(t);
    }
    computer_audit::canonical_json(&v).into_bytes()
}

fn jstr(r: &HttpResponse) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(Value::Null)
}

// ---- the whole path ------------------------------------------------------------------------------

#[test]
fn a_receiver_that_is_down_and_comes_back_ends_up_with_the_whole_verified_record() {
    let w = World::new("c-outage");
    let local = lifetime(&w, 4, true);
    // Reserve a port, leave it closed: the receiver is down.
    let addr = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let state = w.dir.path().join("ship.state");
    let (ev, an) = sinks(addr, "c-outage");
    let rep = Replicator::spawn(
        w.log(),
        w.anchors(),
        Some(ev),
        Some(an),
        fast(Some(state.clone())),
    );
    let stats = rep.stats();
    wait("several failed attempts", || {
        stats.failures.load(Ordering::Relaxed) >= 4
    });
    assert!(!rep.is_done());
    // The pauses are chosen from the jittered band, never zero and never above the cap.
    let pause = stats.last_pause_ms.load(Ordering::Relaxed);
    assert!((5..=120).contains(&pause), "{pause}");
    assert_eq!(stats.acked_events.load(Ordering::Relaxed), 0);

    // The receiver comes up on the same port; shipping resumes by itself.
    let rx = Rx::start_at(&w, None, Some(addr));
    wait(&format!("shipping to finish {:?}", stats), || rep.is_done());
    rep.shutdown();
    let remote: Value = jstr(&rx_get(&rx, "/v1/audit?computer=c-outage"));
    let remote_events: Vec<Event> = serde_json::from_value(remote["events"].clone()).unwrap();
    assert_eq!(remote_events, local);
    let anchors = parse_anchor_text(
        &String::from_utf8(rx_get(&rx, "/v1/anchors?computer=c-outage").body).unwrap(),
    )
    .unwrap();
    let local_anchors =
        computer_audit::parse_anchor_file(&w.anchors(), &std::fs::read(w.anchors()).unwrap())
            .unwrap()
            .anchors;
    assert_eq!(anchors, local_anchors);
    // The receiver verified the sealed record itself, with verify_with_anchor.
    let v = jstr(&rx_get(&rx, "/v1/verify?computer=c-outage"));
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["report"]["sealed"], true);
    let marker: Value = serde_json::from_str(
        &std::fs::read_to_string(rx.root.join("c-outage/verified.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(marker["ok"], true);
    assert!(!rx.root.join("c-outage/ALARM").exists());
    // The persisted position says done.
    let st = ShipState::load(&state);
    assert!(st.done && st.events.next_seq == local.len() as u64);
}

/// A Computer that stays open, so a test can keep adding to its record between shipper runs.
struct Live<'a> {
    w: &'a World,
    m: computer_takeover::Takeover,
    a: DurableAudit,
    t: u64,
}

impl<'a> Live<'a> {
    fn new(w: &'a World) -> Self {
        let mut m = machine(&w.computer);
        let mut a = DurableAudit::create(
            &w.computer,
            Box::new(FileAuditSink::open(&w.log(), &w.computer).unwrap()),
            Box::new(FileAnchorSink::open(&w.anchors()).unwrap()),
            w.key.clone(),
            w.cfg(),
            Arc::new(w.wall.clone()),
        )
        .unwrap();
        a.flush(&mut m, Flush::Transition).unwrap();
        Live { w, m, a, t: 10 }
    }

    fn cycle(&mut self) {
        let alice = Principal::new("alice").unwrap();
        for step in 0..3 {
            match step {
                0 => self
                    .m
                    .request_takeover(self.t, &alice, "x")
                    .map(|_| ())
                    .unwrap(),
                1 => self.m.release(self.t, &alice).map(|_| ()).unwrap(),
                _ => self.m.agent_request_resume(self.t).map(|_| ()).unwrap(),
            }
            self.a.flush(&mut self.m, Flush::Transition).unwrap();
            self.t += 10;
        }
        self.w.wall.advance(1000);
    }

    fn seal(&mut self) {
        self.m.close(self.t, "deleted").unwrap();
        self.a.flush(&mut self.m, Flush::Seal).unwrap();
    }
}

#[test]
fn after_a_restart_shipping_resumes_at_the_acknowledged_position_not_the_start() {
    let w = World::new("c-resume");
    let mut live = Live::new(&w);
    for _ in 0..4 {
        live.cycle();
    }
    let rx = Rx::start(&w);
    let state = w.dir.path().join("ship.state");
    let (ev, an) = sinks(rx.addr, "c-resume");
    let rep = Replicator::spawn(
        w.log(),
        w.anchors(),
        Some(ev),
        Some(an),
        fast(Some(state.clone())),
    );
    let stats = rep.stats();
    wait("everything so far acknowledged", || {
        stats.acked_events.load(Ordering::Relaxed) >= 13
            && stats.acked_anchors.load(Ordering::Relaxed) >= 13
    });
    rep.shutdown(); // the gateway stops
    let acked = ShipState::load(&state).events.next_seq;
    assert_eq!(acked, 13);
    let before = rx.batches().len();

    // The Computer carries on and is closed; a new process picks the shipping up.
    for _ in 0..3 {
        live.cycle();
    }
    live.seal();
    let (ev, an) = sinks(rx.addr, "c-resume");
    let rep = Replicator::spawn(
        w.log(),
        w.anchors(),
        Some(ev),
        Some(an),
        fast(Some(state.clone())),
    );
    wait("shipping to finish", || rep.is_done());
    rep.shutdown();
    let after: Vec<u64> = rx.batches()[before..].to_vec();
    assert_eq!(
        after[0], acked,
        "the first batch after the restart starts where the last ended: {after:?}"
    );
    assert!(
        after.iter().all(|f| *f >= acked),
        "nothing already acknowledged was sent again: {after:?}"
    );
    let local = live.a.persisted().unwrap();
    let remote: Value = jstr(&rx_get(&rx, "/v1/audit?computer=c-resume"));
    let remote_events: Vec<Event> = serde_json::from_value(remote["events"].clone()).unwrap();
    assert_eq!(remote_events, local);
    let v = jstr(&rx_get(&rx, "/v1/verify?computer=c-resume"));
    assert_eq!(v["ok"], true, "{v}");
}

#[test]
fn a_state_file_that_does_not_match_the_log_is_ignored_and_shipping_starts_over() {
    let w = World::new("c-stale");
    let local = lifetime(&w, 2, true);
    let rx = Rx::start(&w);
    let state = w.dir.path().join("ship.state");
    // Claims 500 events acknowledged at offsets that do not hold the event it names.
    let s = ShipState {
        v: 1,
        events: computer_audit::StreamPosition {
            offset: 999_999,
            next_seq: 500,
            last_offset: 999_000,
        },
        ..ShipState::default()
    };
    s.store(&state).unwrap();
    let (ev, an) = sinks(rx.addr, "c-stale");
    let rep = Replicator::spawn(w.log(), w.anchors(), Some(ev), Some(an), fast(Some(state)));
    wait("shipping to finish", || rep.is_done());
    rep.shutdown();
    assert_eq!(rx.batches()[0], 0);
    let remote: Value = jstr(&rx_get(&rx, "/v1/audit?computer=c-stale"));
    assert_eq!(
        serde_json::from_value::<Vec<Event>>(remote["events"].clone()).unwrap(),
        local
    );
    // A damaged state file is the same: start over.
    std::fs::write(w.dir.path().join("junk.state"), "{\"v\":1,").unwrap();
    assert_eq!(
        ShipState::load(&w.dir.path().join("junk.state"))
            .events
            .next_seq,
        0
    );
}

#[test]
fn a_receiver_that_lost_its_data_is_refilled_automatically() {
    // An unsealed record: the shipper keeps running, like a live Computer.
    let w = World::new("c-amnesia");
    let mut m = machine(&w.computer);
    let mut a = DurableAudit::create(
        &w.computer,
        Box::new(FileAuditSink::open(&w.log(), &w.computer).unwrap()),
        Box::new(FileAnchorSink::open(&w.anchors()).unwrap()),
        w.key.clone(),
        w.cfg(),
        Arc::new(w.wall.clone()),
    )
    .unwrap();
    a.flush(&mut m, Flush::Transition).unwrap();
    let alice = Principal::new("alice").unwrap();
    let mut t = 10;
    let cycle = |a: &mut DurableAudit, m: &mut computer_takeover::Takeover, t: &mut u64| {
        m.request_takeover(*t, &alice, "x").unwrap();
        a.flush(m, Flush::Transition).unwrap();
        *t += 10;
        m.release(*t, &alice).unwrap();
        a.flush(m, Flush::Transition).unwrap();
        *t += 10;
        m.agent_request_resume(*t).unwrap();
        a.flush(m, Flush::Transition).unwrap();
        *t += 10;
        w.wall.advance(1000);
    };
    for _ in 0..3 {
        cycle(&mut a, &mut m, &mut t);
    }
    let mut rx = Rx::start(&w);
    let addr = rx.addr;
    let (ev, an) = sinks(addr, "c-amnesia");
    let rep = Replicator::spawn(w.log(), w.anchors(), Some(ev), Some(an), fast(None));
    let stats = rep.stats();
    wait("the first ten events", || {
        stats.acked_events.load(Ordering::Relaxed) >= 10
    });
    // The receiver is restored from an empty backup: new store, same address.
    rx.stop();
    let fresh = Rx::start_at(&w, None, Some(addr));
    for _ in 0..2 {
        cycle(&mut a, &mut m, &mut t); // new events make the shipper talk to it again
    }
    wait("the rewind", || stats.rewinds.load(Ordering::Relaxed) >= 1);
    let total = FileAuditSink::open_readonly_count(&w);
    wait("the receiver to hold everything again", || {
        let r = rx_get(&fresh, "/v1/audit?computer=c-amnesia");
        r.status == 200 && jstr(&r)["events"].as_array().map_or(0, Vec::len) as u64 >= total
    });
    let local: Vec<Event> = a.persisted().unwrap();
    let remote: Value = jstr(&rx_get(&fresh, "/v1/audit?computer=c-amnesia"));
    let remote_events: Vec<Event> = serde_json::from_value(remote["events"].clone()).unwrap();
    assert_eq!(remote_events, local);
    rep.shutdown();
}

trait CountEvents {
    fn open_readonly_count(w: &World) -> u64;
}
impl CountEvents for FileAuditSink {
    fn open_readonly_count(w: &World) -> u64 {
        let bytes = std::fs::read(w.log()).unwrap();
        computer_audit::parse_log(&w.log(), &bytes)
            .unwrap()
            .events
            .len() as u64
    }
}

// ---- the receiver's rules -----------------------------------------------------------------------

#[test]
fn a_batch_delivered_twice_is_stored_once_and_both_deliveries_succeed() {
    let w = World::new("c-dup");
    let events = lifetime(&w, 2, false);
    let rx = Rx::start(&w);
    let body = batch_body("c-dup", &events, Some("acme"));
    let r1 = post(&rx, "/v1/audit", &body, |_| {});
    assert_eq!(
        (r1.status, jstr(&r1)["stored"].as_u64()),
        (200, Some(events.len() as u64))
    );
    let r2 = post(&rx, "/v1/audit", &body, |_| {});
    assert_eq!((r2.status, jstr(&r2)["stored"].as_u64()), (200, Some(0)));
    // An overlapping batch (a retry with more events in it) stores only the new tail.
    let more = lifetime_more(&w, &events);
    let r3 = post(
        &rx,
        "/v1/audit",
        &batch_body("c-dup", &more, Some("acme")),
        |_| {},
    );
    assert_eq!(r3.status, 200, "{}", String::from_utf8_lossy(&r3.body));
    assert_eq!(
        jstr(&r3)["stored"].as_u64(),
        Some((more.len() - events.len()) as u64)
    );
    let stored: Value = jstr(&rx_get(&rx, "/v1/audit?computer=c-dup"));
    assert_eq!(stored["events"].as_array().unwrap().len(), more.len());
}

/// The same record, a few events longer (a second machine run over the same context).
fn lifetime_more(w: &World, prefix: &[Event]) -> Vec<Event> {
    let mut b = ChainBuilder::continuing(&w.computer, prefix.last().unwrap().clone());
    b.extend(4, "more");
    let mut all = prefix.to_vec();
    all.extend_from_slice(&b.events[1..]);
    all
}

#[test]
fn out_of_order_delivery_is_refused_with_where_the_receiver_stands() {
    let w = World::new("c-order");
    let events = lifetime(&w, 3, true);
    let rx = Rx::start(&w);
    // Batch 2 before batch 1: a gap.
    let (first, second) = events.split_at(4);
    let r = post(
        &rx,
        "/v1/audit",
        &batch_body("c-order", second, None),
        |_| {},
    );
    assert_eq!(
        (
            r.status,
            jstr(&r)["error"].as_str(),
            jstr(&r)["expected"].as_u64()
        ),
        (409, Some("gap"), Some(0))
    );
    // An anchor whose events are not here yet: too early, retryable.
    let anchors =
        computer_audit::parse_anchor_file(&w.anchors(), &std::fs::read(w.anchors()).unwrap())
            .unwrap()
            .anchors;
    let r = post(&rx, "/v1/anchors", anchors[0].to_bytes(), |_| {});
    assert_eq!(
        (r.status, jstr(&r)["error"].as_str()),
        (425, Some("events_behind")),
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    // Once its events are here it is accepted; an anchor skipping ahead in the series is a gap.
    assert_eq!(
        post(
            &rx,
            "/v1/audit",
            &batch_body("c-order", first, None),
            |_| {}
        )
        .status,
        200
    );
    assert_eq!(
        post(&rx, "/v1/anchors", anchors[0].to_bytes(), |_| {}).status,
        200
    );
    let r = post(&rx, "/v1/anchors", anchors[3].to_bytes(), |_| {});
    assert_eq!(
        (
            r.status,
            jstr(&r)["error"].as_str(),
            jstr(&r)["expected"].as_u64()
        ),
        (409, Some("gap"), Some(1))
    );
    // An anchor that is stored twice is fine.
    assert_eq!(
        post(&rx, "/v1/anchors", anchors[0].to_bytes(), |_| {}).status,
        200
    );
    // In order, everything is accepted.
    assert_eq!(
        post(
            &rx,
            "/v1/audit",
            &batch_body("c-order", first, None),
            |_| {}
        )
        .status,
        200
    );
    assert_eq!(
        post(
            &rx,
            "/v1/audit",
            &batch_body("c-order", second, None),
            |_| {}
        )
        .status,
        200
    );
    for a in &anchors[1..] {
        let r = post(&rx, "/v1/anchors", a.to_bytes(), |_| {});
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    }
    let v = jstr(&rx_get(&rx, "/v1/verify?computer=c-order"));
    assert_eq!(v["ok"], true, "{v}");
}

#[test]
fn a_tampered_body_is_refused_whether_or_not_the_signature_was_redone() {
    let w = World::new("c-tamper");
    let events = lifetime(&w, 2, false);
    let rx = Rx::start(&w);
    let body = batch_body("c-tamper", &events, None);
    // (a) A byte changed in transit: the webhook signature no longer matches the body.
    let secret = WebhookSecret::parse(WHSEC).unwrap();
    let now = (computer_audit::SystemWallClock.now_ms() / 1000) as i64;
    let sig = secret.sign("p", now, &body).unwrap();
    let mut mutated = body.clone();
    let i = mutated.iter().position(|b| *b == b'h').unwrap();
    mutated[i] = b'H';
    let r = post(&rx, "/v1/audit", &mutated, |h| {
        h.retain(|(n, _)| n != "webhook-signature");
        h.push(("webhook-signature".into(), sig.clone()));
    });
    assert_eq!(r.status, 401);
    // (b) The attacker also re-signs (they have the secret) but edits an event without rehashing it.
    let mut edited = events.clone();
    edited[1].detail = "edited".into();
    let r = post(
        &rx,
        "/v1/audit",
        &batch_body("c-tamper", &edited, None),
        |_| {},
    );
    assert_eq!(
        (r.status, jstr(&r)["error"].as_str()),
        (422, Some("chain_broken"))
    );
    // (c) ... or rehashes that one event but breaks the link to its successor.
    let mut relinked = events.clone();
    relinked[1].detail = "edited".into();
    relinked[1].hash = relinked[1].compute_hash();
    let r = post(
        &rx,
        "/v1/audit",
        &batch_body("c-tamper", &relinked, None),
        |_| {},
    );
    assert_eq!(
        (r.status, jstr(&r)["error"].as_str()),
        (422, Some("chain_broken"))
    );
    assert!(
        rx_get(&rx, "/v1/audit?computer=c-tamper").status == 404
            || jstr(&rx_get(&rx, "/v1/audit?computer=c-tamper"))["events"]
                .as_array()
                .unwrap()
                .is_empty(),
        "nothing tampered was stored"
    );
    // (d) A whole valid alternative history for a sequence number the receiver already holds.
    assert_eq!(post(&rx, "/v1/audit", &body, |_| {}).status, 200);
    let mut alt = ChainBuilder::new("c-tamper");
    alt.push(
        computer_takeover::Op::RequestTakeover,
        computer_takeover::State::AgentControl,
        computer_takeover::State::HumanControl,
        "human:mallory",
        "rewritten",
        false,
    );
    let r = post(
        &rx,
        "/v1/audit",
        &batch_body("c-tamper", &alt.events, None),
        |_| {},
    );
    assert_eq!(
        (r.status, jstr(&r)["error"].as_str()),
        (409, Some("conflict"))
    );
    assert!(
        rx.root.join("c-tamper/ALARM").exists(),
        "a second history raises an alarm"
    );
    // What was stored is still the original.
    let stored: Value = jstr(&rx_get(&rx, "/v1/audit?computer=c-tamper"));
    assert_eq!(
        serde_json::from_value::<Vec<Event>>(stored["events"].clone()).unwrap(),
        events
    );
}

#[test]
fn wrong_signatures_wrong_tokens_and_wrong_keys_are_refused() {
    let w = World::new("c-auth");
    let events = lifetime(&w, 1, true);
    let rx = Rx::start(&w);
    let body = batch_body("c-auth", &events, None);
    // Webhook secret wrong.
    let other = WebhookSecret::parse("whsec_YW5vdGhlci1zZWNyZXQtYW5vdGhlci1zZWNyZXQ=").unwrap();
    let now = (computer_audit::SystemWallClock.now_ms() / 1000) as i64;
    let r = post(&rx, "/v1/audit", &body, |h| {
        h.retain(|(n, _)| n != "webhook-signature");
        h.push((
            "webhook-signature".into(),
            other.sign("p", now, &body).unwrap(),
        ));
    });
    assert_eq!(r.status, 401);
    // Bearer wrong or missing.
    assert_eq!(
        post(&rx, "/v1/audit", &body, |h| h[0].1 = "Bearer nope".into()).status,
        401
    );
    assert_eq!(
        post(&rx, "/v1/audit", &body, |h| h
            .retain(|(n, _)| n != "Authorization"))
        .status,
        401
    );
    // Signature headers missing, or a timestamp from an hour ago (a captured request replayed).
    assert_eq!(
        post(&rx, "/v1/audit", &body, |h| h
            .retain(|(n, _)| n != "webhook-signature"))
        .status,
        401
    );
    let secret = WebhookSecret::parse(WHSEC).unwrap();
    let old = now - 3600;
    let r = post(&rx, "/v1/audit", &body, |h| {
        h.retain(|(n, _)| !n.starts_with("webhook-"));
        h.push(("webhook-id".into(), "p".into()));
        h.push(("webhook-timestamp".into(), old.to_string()));
        h.push((
            "webhook-signature".into(),
            secret.sign("p", old, &body).unwrap(),
        ));
    });
    assert_eq!(r.status, 401);
    // Nothing was stored by any of that.
    assert_eq!(rx_get(&rx, "/v1/audit?computer=c-auth").status, 404);

    // Anchors: signed by a key nobody trusts, and by a trusted key that has been revoked.
    assert_eq!(post(&rx, "/v1/audit", &body, |_| {}).status, 200);
    let anchors =
        computer_audit::parse_anchor_file(&w.anchors(), &std::fs::read(w.anchors()).unwrap())
            .unwrap()
            .anchors;
    let evil = SoftKey::from_seed(computer_audit::DEFAULT_KEY_NAME, [66; 32]).unwrap();
    let forged = SignedAnchor::sign(anchors[0].anchor.clone(), &evil).unwrap();
    let r = post(&rx, "/v1/anchors", forged.to_bytes(), |_| {});
    assert_eq!(
        (r.status, jstr(&r)["error"].as_str()),
        (422, Some("bad_signature"))
    );
    let r = post(&rx, "/v1/anchors", b"not a note", |_| {});
    assert_eq!(
        (r.status, jstr(&r)["error"].as_str()),
        (422, Some("bad_note"))
    );
    // The same anchor against a receiver that has revoked the key from before the anchor's time.
    let mut trust = TrustSet::new();
    trust.pin(w.trusted()[0].clone(), KeyWindow::FOREVER);
    trust.revoke(&w.trusted()[0], anchors[0].anchor.time_ms);
    let dir = tempfile::tempdir().unwrap();
    let strict = Receiver::new(receiver_cfg(&dir.path().join("r"), trust)).unwrap();
    let strict = Arc::new(strict);
    let srv = HttpServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        ServerLimits::default(),
        strict.handler(),
    )
    .unwrap();
    let rx2 = Rx {
        root: dir.path().join("r"),
        _dir: dir,
        server: Some(srv),
        seen: Arc::new(Mutex::new(vec![])),
        addr: "0.0.0.0:0".parse().unwrap(),
    };
    let rx2 = Rx {
        addr: rx2.server.as_ref().unwrap().local_addr(),
        ..rx2
    };
    assert_eq!(post(&rx2, "/v1/audit", &body, |_| {}).status, 200);
    let r = post(&rx2, "/v1/anchors", anchors[0].to_bytes(), |_| {});
    assert_eq!(
        (r.status, jstr(&r)["error"].as_str()),
        (422, Some("key_revoked"))
    );
    let _ = KeyRejection::Revoked { revoked_at_ms: 0 };
}

#[test]
fn an_anchor_that_contradicts_the_stored_events_is_refused_and_raises_an_alarm() {
    let w = World::new("c-fork2");
    let events = lifetime(&w, 2, false);
    let rx = Rx::start(&w);
    assert_eq!(
        post(
            &rx,
            "/v1/audit",
            &batch_body("c-fork2", &events, None),
            |_| {}
        )
        .status,
        200
    );
    // A genuinely signed anchor whose head is not the stored chain's: a fork signed by the key.
    let mut a =
        computer_audit::parse_anchor_file(&w.anchors(), &std::fs::read(w.anchors()).unwrap())
            .unwrap()
            .anchors[0]
            .anchor
            .clone();
    a.head = computer_takeover::Digest([9; 32]);
    let signed = SignedAnchor::sign(a, w.key.as_ref()).unwrap();
    let r = post(&rx, "/v1/anchors", signed.to_bytes(), |_| {});
    assert_eq!(
        (r.status, jstr(&r)["error"].as_str()),
        (409, Some("contradicts_log"))
    );
    assert!(rx.root.join("c-fork2/ALARM").exists());
}

#[test]
fn the_first_batch_fixes_the_tenant_and_other_inputs_are_bounded() {
    let w = World::new("c-bounds");
    let events = lifetime(&w, 1, false);
    let rx = Rx::start(&w);
    assert_eq!(
        post(
            &rx,
            "/v1/audit",
            &batch_body("c-bounds", &events[..2], Some("acme")),
            |_| {}
        )
        .status,
        200
    );
    let r = post(
        &rx,
        "/v1/audit",
        &batch_body("c-bounds", &events[2..], Some("globex")),
        |_| {},
    );
    assert_eq!(
        (r.status, jstr(&r)["error"].as_str()),
        (403, Some("tenant_mismatch"))
    );
    // Hostile Computer ids never touch the filesystem.
    for bad in ["../x", "a/b", "", "x y"] {
        let body = json!({ "computer": bad, "first_seq": 0, "events": [events[0]] }).to_string();
        let r = post(&rx, "/v1/audit", body.as_bytes(), |_| {});
        assert_eq!(r.status, 422, "{bad:?}");
    }
    assert!(!rx.root.join("x").exists());
    // Oversize and malformed bodies.
    let big = vec![b'x'; 5 * 1024 * 1024];
    let secret = WebhookSecret::parse(WHSEC).unwrap();
    let now = (computer_audit::SystemWallClock.now_ms() / 1000) as i64;
    let headers = vec![
        ("Authorization".to_string(), format!("Bearer {BEARER}")),
        ("webhook-id".to_string(), "p".to_string()),
        ("webhook-timestamp".to_string(), now.to_string()),
        (
            "webhook-signature".to_string(),
            secret.sign("p", now, &big).unwrap(),
        ),
    ];
    // Refused before the body is read: either the 413 arrives or the connection is reset.
    if let Ok(r) = PlainHttp::default().send(&HttpRequest {
        method: "POST",
        url: &rx.url("/v1/audit"),
        headers: &headers,
        body: &big,
    }) {
        assert!(r.status == 413 || r.status == 400, "{}", r.status);
    }
    assert_eq!(post(&rx, "/v1/audit", b"{}", |_| {}).status, 422);
    assert_eq!(post(&rx, "/v1/audit", b"[1,2]", |_| {}).status, 422);
    // Unknown routes and a status page that needs no authentication.
    assert_eq!(post(&rx, "/v1/other", b"", |_| {}).status, 404);
    let r = PlainHttp::default()
        .send(&HttpRequest {
            method: "GET",
            url: &rx.url("/healthz"),
            headers: &[],
            body: b"",
        })
        .unwrap();
    assert_eq!(r.status, 200);
    // A receiver with no authentication configured refuses to start.
    let d = tempfile::tempdir().unwrap();
    assert!(Receiver::new(ReceiverConfig::new(d.path().join("r"), TrustSet::new())).is_err());
}

#[test]
fn a_receiver_with_a_different_history_leaves_the_shipper_stuck_and_loud_not_done() {
    let w = World::new("c-diverge");
    let local = lifetime(&w, 2, true);
    let rx = Rx::start(&w);
    // The receiver already holds another history for this Computer id.
    let mut alt = ChainBuilder::new("c-diverge");
    alt.extend(3, "elsewhere");
    assert_eq!(
        post(
            &rx,
            "/v1/audit",
            &batch_body("c-diverge", &alt.events, None),
            |_| {}
        )
        .status,
        200
    );
    let (ev, an) = sinks(rx.addr, "c-diverge");
    let rep = Replicator::spawn(w.log(), w.anchors(), Some(ev), Some(an), fast(None));
    let stats = rep.stats();
    wait("the conflict to be noticed", || {
        stats.stuck.load(Ordering::Relaxed)
    });
    assert!(!rep.is_done());
    assert!(stats
        .last_error
        .lock()
        .unwrap()
        .as_deref()
        .unwrap()
        .contains("different events"));
    assert!(rx.root.join("c-diverge/ALARM").exists());
    // It backs off to the longest pause instead of hammering.
    let before = rx.batches().len();
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        rx.batches().len() - before <= 8,
        "{} retries in 500 ms",
        rx.batches().len() - before
    );
    rep.shutdown();
    let _ = local;
}

#[test]
fn memory_is_bounded_by_the_batch_limits_whatever_the_backlog() {
    let w = World::new("c-big");
    let local = lifetime(&w, 120, true); // 361 events
    let rx = Rx::start(&w);
    let sizes = Arc::new(Mutex::new(Vec::<usize>::new()));
    let (ev, an) = sinks(rx.addr, "c-big");
    let state = w.dir.path().join("ship.state");
    let rep = Replicator::spawn(
        w.log(),
        w.anchors(),
        Some(ev),
        Some(an),
        ReplicatorConfig {
            batch_events: 1000,
            max_batch_bytes: 10_000,
            read_chunk: 20_000,
            ..fast(Some(state))
        },
    );
    wait("shipping to finish", || rep.is_done());
    rep.shutdown();
    let _ = sizes;
    let batches = rx.batches();
    // Each batch fits the byte cap (a few hundred bytes per event), so there are many of them.
    assert!(
        batches.len() >= local.len() * 250 / 10_000,
        "{} batches",
        batches.len()
    );
    assert!(
        batches.windows(2).all(|p| p[0] < p[1]),
        "strictly increasing: in order"
    );
    assert!(rx.max_batch_body() <= 11_000, "{}", rx.max_batch_body());
    let remote: Value = jstr(&rx_get(&rx, "/v1/audit?computer=c-big"));
    assert_eq!(remote["events"].as_array().unwrap().len(), local.len());
}

#[test]
fn https_end_to_end_with_a_private_ca() {
    use common::tls;
    let w = World::new("c-tlsrx");
    let local = lifetime(&w, 2, true);
    let dir = tempfile::tempdir().unwrap();
    let ca = tls::ca("receiver CA");
    let leaf = tls::leaf(&ca, &["localhost"], -1, 30);
    let cert = tls::write_pem(dir.path(), "chain.pem", &leaf.cert_pem);
    let key = tls::write_pem(dir.path(), "tls.key", &leaf.key_pem);
    let receiver = Arc::new(
        Receiver::new(receiver_cfg(
            &dir.path().join("rx"),
            TrustSet::forever(&w.trusted()),
        ))
        .unwrap(),
    );
    let server = HttpServer::bind_tls(
        "127.0.0.1:0".parse().unwrap(),
        ServerLimits::default(),
        receiver.handler(),
        computer_audit::tls_server_config(&cert, &key).unwrap(),
    )
    .unwrap();
    let bundle = tls::write_pem(dir.path(), "ca.pem", &ca.pem);
    let tls_http = || {
        Box::new(
            TlsHttp::new(TlsOptions {
                ca_bundle: Some(bundle.clone()),
                ..TlsOptions::default()
            })
            .unwrap(),
        )
    };
    let base = format!("https://localhost:{}", server.local_addr().port());
    let ev: Box<dyn AuditSink> = Box::new(
        HttpAuditSink::new(
            "c-tlsrx",
            cfg_for(format!("{base}/v1/audit"), None),
            tls_http(),
        )
        .unwrap(),
    );
    let an: Box<dyn computer_audit::AnchorSink> = Box::new(HttpAnchorSink::new(
        cfg_for(format!("{base}/v1/anchors"), None),
        tls_http(),
    ));
    let rep = Replicator::spawn(w.log(), w.anchors(), Some(ev), Some(an), fast(None));
    wait("shipping over TLS", || rep.is_done());
    rep.shutdown();
    let bytes = std::fs::read(dir.path().join("rx/c-tlsrx/audit.log")).unwrap();
    let stored = computer_audit::parse_log(Path::new("x"), &bytes).unwrap();
    assert_eq!(stored.events, local);
    // A sender that does not trust the CA never gets a byte through.
    let wrong_ca = tls::write_pem(dir.path(), "wrong.pem", &tls::ca("someone else").pem);
    let strict = TlsHttp::new(TlsOptions {
        ca_bundle: Some(wrong_ca),
        ..TlsOptions::default()
    })
    .unwrap();
    assert!(strict
        .send(&HttpRequest {
            method: "GET",
            url: &format!("{base}/healthz"),
            headers: &[],
            body: b""
        })
        .is_err());
}
