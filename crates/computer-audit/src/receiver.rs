//! The reference audit receiver: what the platform's audit-chain service endpoint has to do, small
//! enough to read in one sitting and strict enough to test the whole shipping path against.
//!
//! ```text
//! POST /v1/audit     {"computer","first_seq","events":[...],"tenant"?}      shipped batches
//! POST /v1/anchors   the signed note (text)                                shipped anchors
//! GET  /v1/audit?computer=ID        {"events":[...]}                       what is stored
//! GET  /v1/anchors?computer=ID      the anchor file (one base64 note per line)
//! GET  /v1/verify?computer=ID       verify_with_anchor over what is stored
//! GET  /healthz
//! ```
//!
//! # Rules
//!
//! * **Authentication first.** A bearer token and/or a Standard Webhooks signature (`webhook-id`,
//!   `webhook-timestamp`, `webhook-signature: v1,<base64 HMAC-SHA256 of "{id}.{ts}.{body}">`, five
//!   minutes of clock tolerance). The body is not parsed before it passes. Refusals are `401`.
//! * **Events are idempotent by sequence number and content.** An event whose sequence number the
//!   receiver holds must be byte-for-byte the same event (the hash covers every field) or the
//!   answer is `409 {"error":"conflict"}` and an `ALARM` file is written: two histories exist.
//!   Events beyond what the receiver holds must continue its chain exactly. A batch that starts
//!   *after* what the receiver holds is `409 {"error":"gap","expected":N}`: the sender is ahead of
//!   the receiver (the receiver was restored from a backup) and starts over from the beginning.
//!   Re-sending a stored batch is `200` with `stored: 0`.
//! * **Anchors are checked on arrival** with the same ingredients `verify_with_anchor` uses: the
//!   signature under the trusted keys at the anchor's own time ([`crate::TrustSet`]), the series
//!   rules (next sequence number, link to the previous anchor, nothing after a seal), and the
//!   anchored head against the event stored at that position. An anchor that covers events the
//!   receiver does not hold yet is `425` (the sender ships events first and will retry). An anchor
//!   that contradicts the stored events is `409 {"error":"contradicts_log"}` plus an `ALARM`.
//!   When the sealing anchor arrives the whole record is verified with [`crate::verify_with_anchor`]
//!   and the verdict is stored (`verified.json`); `GET /v1/verify` runs it on demand.
//! * **Append-only.** Events and anchors go through the same `fsync`ed, `flock`ed files the
//!   gateway uses (`audit.log`, `anchors.log` per Computer). Nothing is ever rewritten. Every
//!   accepted request leaves a line in `receipts.log` with the receipt time, for forensics.
//! * **Tenant boundary.** The first batch for a Computer fixes its tenant; a batch naming another
//!   is `403`.
//!
//! What it is not: a database, a multi-node service, or a rate limiter. See `docs/desktop/computers/audit.md`.

use crate::anchor::{check_publish, parse_anchor_file, PublishAction, SignedAnchor};
use crate::appendfile::AppendFile;
use crate::error::AuditError;
use crate::fsutil::create_dir_all_private;
use crate::http::WebhookSecret;
use crate::httpd::{RequestHandler, ServerRequest, ServerResponse};
use crate::sink::{parse_log, validate_context, AuditSink, FileAuditSink};
use crate::trust::TrustSet;
use crate::util::{b64_decode, b64_encode, hex, SystemWallClock, WallClock};
use crate::verify::{verify_with_anchor, VerifyOptions};
use crate::{AnchorSink, FileAnchorSink, KeyRejection};
use computer_takeover::{genesis, Digest, Event, State};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

/// Most events in one batch.
pub const MAX_BATCH_EVENTS: usize = 4096;

/// Configuration of a [`Receiver`].
pub struct ReceiverConfig {
    /// Where the records live: `<root>/<computer>/{audit.log, anchors.log, receipts.log, ...}`.
    pub root: PathBuf,
    /// The keys anchors must be signed by, with their windows.
    pub trust: TrustSet,
    /// `Authorization: Bearer` token, if required.
    pub bearer: Option<Zeroizing<String>>,
    /// Standard Webhooks secret, if required.
    pub webhook_secret: Option<WebhookSecret>,
    /// Neither of the two above is required (tests and loopback only).
    pub allow_anonymous: bool,
    /// Largest request body.
    pub max_body: usize,
    /// Most Computers.
    pub max_computers: usize,
    /// How far `webhook-timestamp` may be from the clock, in seconds.
    pub timestamp_tolerance_secs: u64,
}

impl ReceiverConfig {
    /// A configuration for `root` trusting `trust`, with sensible limits and no authentication
    /// configured (set `bearer` / `webhook_secret`, or `allow_anonymous`).
    pub fn new(root: PathBuf, trust: TrustSet) -> Self {
        Self {
            root,
            trust,
            bearer: None,
            webhook_secret: None,
            allow_anonymous: false,
            max_body: 4 * 1024 * 1024,
            max_computers: 100_000,
            timestamp_tolerance_secs: 300,
        }
    }
}

struct HeldEvent {
    hash: Digest,
    epoch: u64,
    to: State,
}

struct Store {
    dir: PathBuf,
    audit: FileAuditSink,
    anchors: FileAnchorSink,
    receipts: AppendFile,
    held: Vec<HeldEvent>,
    anchor_count: u64,
    last_anchor: Option<SignedAnchor>,
    tenant: Option<String>,
}

/// The receiver. Cheap to share: wrap in an [`Arc`] and call [`Receiver::handler`].
pub struct Receiver {
    cfg: ReceiverConfig,
    wall: Arc<dyn WallClock>,
    computers: Mutex<HashMap<String, Arc<Mutex<Store>>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    computer: String,
    first_seq: u64,
    events: Vec<Event>,
    #[serde(default)]
    tenant: Option<String>,
}

fn err(status: u16, code: &str) -> ServerResponse {
    ServerResponse::json(status, &json!({ "error": code }))
}

fn query_param(path: &str, name: &str) -> Option<String> {
    let q = path.split_once('?')?.1;
    q.split('&').find_map(|p| {
        let (k, v) = p.split_once('=')?;
        (k == name).then(|| v.to_string())
    })
}

fn route(path: &str) -> &str {
    path.split('?').next().unwrap_or("")
}

impl Receiver {
    /// Opens (creating) the receiver's root. Refuses a configuration with no authentication
    /// unless `allow_anonymous` is set.
    pub fn new(cfg: ReceiverConfig) -> Result<Self, AuditError> {
        if cfg.bearer.is_none() && cfg.webhook_secret.is_none() && !cfg.allow_anonymous {
            return Err(AuditError::Key(
                "the receiver needs a bearer token or a webhook secret (or allow_anonymous)".into(),
            ));
        }
        create_dir_all_private(&cfg.root).map_err(|e| AuditError::io(&cfg.root, e))?;
        Ok(Self {
            cfg,
            wall: Arc::new(SystemWallClock),
            computers: Mutex::new(HashMap::new()),
        })
    }

    /// Replaces the clock (tests).
    pub fn with_clock(mut self, wall: Arc<dyn WallClock>) -> Self {
        self.wall = wall;
        self
    }

    /// The HTTP handler for [`crate::HttpServer`].
    pub fn handler(self: &Arc<Self>) -> Arc<dyn RequestHandler> {
        let me = self.clone();
        Arc::new(move |req: &ServerRequest| me.handle(req))
    }

    fn authenticate(&self, req: &ServerRequest) -> bool {
        if self.cfg.allow_anonymous
            && self.cfg.bearer.is_none()
            && self.cfg.webhook_secret.is_none()
        {
            return true;
        }
        if let Some(want) = &self.cfg.bearer {
            let got = req
                .header("authorization")
                .and_then(|h| h.strip_prefix("Bearer "))
                .unwrap_or("");
            // Compare digests so neither the length nor the content leaks through timing.
            let (a, b) = (
                Sha256::digest(got.as_bytes()),
                Sha256::digest(want.as_bytes()),
            );
            if !bool::from(a.ct_eq(&b)) {
                return false;
            }
        }
        if let Some(secret) = &self.cfg.webhook_secret {
            let (Some(id), Some(ts), Some(sig)) = (
                req.header("webhook-id"),
                req.header("webhook-timestamp"),
                req.header("webhook-signature"),
            ) else {
                return false;
            };
            let Ok(ts_n) = ts.parse::<i64>() else {
                return false;
            };
            let now = i64::try_from(self.wall.now_ms() / 1000).unwrap_or(0);
            if now.abs_diff(ts_n) > self.cfg.timestamp_tolerance_secs {
                return false;
            }
            let Ok(want) = secret.sign(id, ts_n, &req.body) else {
                return false;
            };
            // `sig` may hold several space-separated `v1,...` values (key rotation at the sender).
            let ok = sig
                .split(' ')
                .any(|s| bool::from(s.as_bytes().ct_eq(want.as_bytes())));
            if !ok {
                return false;
            }
        }
        true
    }

    /// Handles one request.
    pub fn handle(&self, req: &ServerRequest) -> ServerResponse {
        if route(&req.path) == "/healthz" {
            return ServerResponse::json(200, &json!({ "ok": true }));
        }
        if !self.authenticate(req) {
            return err(401, "unauthorized");
        }
        match (req.method.as_str(), route(&req.path)) {
            ("POST", "/v1/audit") => self.post_audit(req),
            ("POST", "/v1/anchors") => self.post_anchor(req),
            ("GET", "/v1/audit") => self.get_audit(req),
            ("GET", "/v1/anchors") => self.get_anchors(req),
            ("GET", "/v1/verify") => self.get_verify(req),
            _ => err(404, "not_found"),
        }
    }

    fn store(&self, computer: &str) -> Result<Arc<Mutex<Store>>, ServerResponse> {
        validate_context(computer).map_err(|_| err(422, "bad_computer"))?;
        let mut map = self.computers.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(s) = map.get(computer) {
            return Ok(s.clone());
        }
        if map.len() >= self.cfg.max_computers {
            return Err(err(503, "too_many_computers"));
        }
        let dir = self.cfg.root.join(computer);
        let open = || -> Result<Store, AuditError> {
            create_dir_all_private(&dir).map_err(|e| AuditError::io(&dir, e))?;
            let audit = FileAuditSink::open(&dir.join("audit.log"), computer)?;
            let anchors = FileAnchorSink::open(&dir.join("anchors.log"))?;
            let held = audit
                .read_all()?
                .iter()
                .map(|e| HeldEvent {
                    hash: e.hash,
                    epoch: e.epoch,
                    to: e.to,
                })
                .collect();
            let existing = anchors.read_all()?;
            let anchor_count = existing.len() as u64;
            let last_anchor = existing.last().cloned();
            let (receipts, _, _) = AppendFile::open(&dir.join("receipts.log"))?;
            let tenant = std::fs::read_to_string(dir.join("tenant"))
                .ok()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty());
            Ok(Store {
                dir: dir.clone(),
                audit,
                anchors,
                receipts,
                held,
                anchor_count,
                last_anchor,
                tenant,
            })
        };
        match open() {
            Ok(s) => {
                let s = Arc::new(Mutex::new(s));
                map.insert(computer.to_string(), s.clone());
                Ok(s)
            }
            Err(_) => Err(err(503, "store_unavailable")),
        }
    }

    fn alarm(&self, s: &Store, why: &str) {
        let line = format!("{} {why}\n", self.wall.now_ms());
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(s.dir.join("ALARM"))
        {
            let _ = std::io::Write::write_all(&mut f, line.as_bytes());
            let _ = f.sync_all();
        }
    }

    fn receipt(&self, s: &mut Store, kind: &str, detail: Value, body: &[u8]) {
        let line = json!({
            "at_ms": self.wall.now_ms(),
            "kind": kind,
            "detail": detail,
            "body_sha256": hex(&Sha256::digest(body)),
        });
        if let Ok(mut b) = serde_json::to_vec(&line) {
            b.push(b'\n');
            let _ = s.receipts.append(&b);
        }
    }

    fn post_audit(&self, req: &ServerRequest) -> ServerResponse {
        if req.body.len() > self.cfg.max_body {
            return err(413, "too_large");
        }
        let Ok(batch) = serde_json::from_slice::<Batch>(&req.body) else {
            return err(422, "bad_batch");
        };
        if batch.events.is_empty()
            || batch.events.len() > MAX_BATCH_EVENTS
            || batch.events[0].seq != batch.first_seq
        {
            return err(422, "bad_batch");
        }
        // Every event must be self-consistent before it is compared with anything.
        for e in &batch.events {
            if e.compute_hash() != e.hash {
                return err(422, "chain_broken");
            }
        }
        let store = match self.store(&batch.computer) {
            Ok(s) => s,
            Err(r) => return r,
        };
        let mut s = store.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(t) = &batch.tenant {
            match &s.tenant {
                Some(have) if have != t => return err(403, "tenant_mismatch"),
                Some(_) => {}
                None => {
                    if t.len() > 64 || t.bytes().any(|b| !(0x21..=0x7e).contains(&b)) {
                        return err(422, "bad_batch");
                    }
                    let path = s.dir.join("tenant");
                    if std::fs::write(&path, t).is_err() {
                        return err(503, "store_unavailable");
                    }
                    s.tenant = Some(t.clone());
                }
            }
        }
        let have = s.held.len() as u64;
        if batch.first_seq > have {
            return ServerResponse::json(409, &json!({ "error": "gap", "expected": have }));
        }
        let skip = usize::try_from(have - batch.first_seq).unwrap_or(usize::MAX);
        for (i, e) in batch.events.iter().take(skip).enumerate() {
            let at = usize::try_from(batch.first_seq).unwrap_or(0) + i;
            if s.held.get(at).map(|h| h.hash) != Some(e.hash) {
                self.alarm(&s, &format!("conflicting event at seq {}", e.seq));
                return ServerResponse::json(409, &json!({ "error": "conflict", "seq": e.seq }));
            }
        }
        let fresh = &batch.events[skip.min(batch.events.len())..];
        if !fresh.is_empty() {
            if let Err(e) = s.audit.append(fresh) {
                return match e {
                    AuditError::Chain { .. } | AuditError::Discontinuity { .. } => {
                        err(422, "chain_broken")
                    }
                    AuditError::Sealed => err(409, "sealed"),
                    _ => err(503, "store_unavailable"),
                };
            }
            for e in fresh {
                s.held.push(HeldEvent {
                    hash: e.hash,
                    epoch: e.epoch,
                    to: e.to,
                });
            }
            self.receipt(
                &mut s,
                "events",
                json!({ "first_seq": fresh[0].seq, "count": fresh.len() }),
                &req.body,
            );
        }
        ServerResponse::json(
            200,
            &json!({ "stored": fresh.len(), "next_seq": s.held.len() }),
        )
    }

    fn post_anchor(&self, req: &ServerRequest) -> ServerResponse {
        let Ok(note) = SignedAnchor::parse(&req.body) else {
            return err(422, "bad_note");
        };
        // Signature, under a key believed at the anchor's own time.
        match note.verify_in(&self.cfg.trust) {
            Ok(()) => {}
            Err(None) => return err(422, "bad_signature"),
            Err(Some(r)) => {
                let code = match r {
                    KeyRejection::Revoked { .. } => "key_revoked",
                    KeyRejection::Expired { .. } => "key_expired",
                    KeyRejection::NotYetValid { .. } => "key_not_yet_valid",
                };
                return err(422, code);
            }
        }
        let a = &note.anchor;
        let store = match self.store(&a.computer) {
            Ok(s) => s,
            Err(r) => return r,
        };
        let mut s = store.lock().unwrap_or_else(|p| p.into_inner());
        // Series rules.
        match check_publish(s.last_anchor.as_ref(), &note) {
            Ok(PublishAction::AlreadyStored) => {
                return ServerResponse::json(
                    200,
                    &json!({ "stored": false, "next_seq": s.anchor_count }),
                )
            }
            Ok(PublishAction::Append) => {}
            Err(AuditError::AnchorConflict { .. }) => {
                self.alarm(&s, &format!("conflicting anchor at seq {}", a.seq));
                return ServerResponse::json(409, &json!({ "error": "conflict", "seq": a.seq }));
            }
            Err(_) => {
                if a.seq > s.anchor_count {
                    return ServerResponse::json(
                        409,
                        &json!({ "error": "gap", "expected": s.anchor_count }),
                    );
                }
                self.alarm(
                    &s,
                    &format!("anchor {} does not continue the series", a.seq),
                );
                return ServerResponse::json(409, &json!({ "error": "conflict", "seq": a.seq }));
            }
        }
        // The events it covers must be here, and carry its head.
        let have = s.held.len() as u64;
        if a.size > have {
            return ServerResponse::json(
                425,
                &json!({ "error": "events_behind", "have": have, "need": a.size }),
            );
        }
        let consistent = match a.size.checked_sub(1) {
            None => a.head == genesis(&a.computer),
            Some(i) => usize::try_from(i)
                .ok()
                .and_then(|i| s.held.get(i))
                .is_some_and(|h| h.hash == a.head && h.epoch == a.epoch && h.to == a.state),
        };
        if !consistent {
            self.alarm(
                &s,
                &format!("anchor {} contradicts the stored events", a.seq),
            );
            return ServerResponse::json(409, &json!({ "error": "contradicts_log", "seq": a.seq }));
        }
        if s.anchors.publish(&note).is_err() {
            return err(503, "store_unavailable");
        }
        s.anchor_count += 1;
        s.last_anchor = Some(note.clone());
        self.receipt(
            &mut s,
            "anchor",
            json!({ "seq": a.seq, "size": a.size, "trigger": format!("{:?}", a.trigger) }),
            &req.body,
        );
        let mut out = json!({ "stored": true, "next_seq": s.anchor_count });
        if a.trigger == crate::AnchorTrigger::Final {
            let verdict = self.verify_locked(&s, true);
            let ok = verdict.get("ok") == Some(&Value::Bool(true));
            if !ok {
                self.alarm(&s, "the sealed record failed full verification");
            }
            let _ = std::fs::write(s.dir.join("verified.json"), verdict.to_string());
            out["sealed_verified"] = Value::Bool(ok);
        }
        ServerResponse::json(200, &out)
    }

    /// Full `verify_with_anchor` over what is stored.
    fn verify_locked(&self, s: &Store, require_sealed: bool) -> Value {
        let log_path = s.dir.join("audit.log");
        let anchor_path = s.dir.join("anchors.log");
        let log_bytes = std::fs::read(&log_path).unwrap_or_default();
        let anchor_bytes = std::fs::read(&anchor_path).unwrap_or_default();
        let parsed = match parse_log(&log_path, &log_bytes) {
            Ok(p) => p,
            Err(e) => return json!({ "ok": false, "error": e.to_string() }),
        };
        let anchors = match parse_anchor_file(&anchor_path, &anchor_bytes) {
            Ok(a) => a.anchors,
            Err(e) => return json!({ "ok": false, "error": e.to_string() }),
        };
        let mut o = VerifyOptions::with_trust(self.cfg.trust.clone());
        o.require_sealed = require_sealed;
        // The receiver lags the sender: events arrive before their anchors, so the staleness
        // window is the sender's promise plus one full batch.
        o.max_unanchored = Some(u64::MAX);
        match verify_with_anchor(&parsed, &anchors, &o) {
            Ok(r) => json!({ "ok": true, "report": r }),
            Err(e) => {
                json!({ "ok": false, "error": { "code": e.code(), "message": e.to_string() } })
            }
        }
    }

    fn computer_from(&self, req: &ServerRequest) -> Result<Arc<Mutex<Store>>, ServerResponse> {
        let Some(id) = query_param(&req.path, "computer") else {
            return Err(err(422, "computer_required"));
        };
        // Do not create a store just because someone asked about it.
        validate_context(&id).map_err(|_| err(422, "bad_computer"))?;
        if !self.cfg.root.join(&id).exists() {
            return Err(err(404, "not_found"));
        }
        self.store(&id)
    }

    fn get_audit(&self, req: &ServerRequest) -> ServerResponse {
        let store = match self.computer_from(req) {
            Ok(s) => s,
            Err(r) => return r,
        };
        let s = store.lock().unwrap_or_else(|p| p.into_inner());
        match s.audit.read_all() {
            Ok(events) => ServerResponse::json(200, &json!({ "events": events })),
            Err(_) => err(503, "store_unavailable"),
        }
    }

    fn get_anchors(&self, req: &ServerRequest) -> ServerResponse {
        let store = match self.computer_from(req) {
            Ok(s) => s,
            Err(r) => return r,
        };
        let s = store.lock().unwrap_or_else(|p| p.into_inner());
        match s.anchors.read_all() {
            Ok(list) => {
                let mut text = String::new();
                for a in list {
                    text.push_str(&b64_encode(a.to_bytes()));
                    text.push('\n');
                }
                ServerResponse::text(200, &text)
            }
            Err(_) => err(503, "store_unavailable"),
        }
    }

    fn get_verify(&self, req: &ServerRequest) -> ServerResponse {
        let store = match self.computer_from(req) {
            Ok(s) => s,
            Err(r) => return r,
        };
        let s = store.lock().unwrap_or_else(|p| p.into_inner());
        ServerResponse::json(200, &self.verify_locked(&s, false))
    }
}

/// The base64 text of one anchor, as the receiver stores and serves it (one line).
pub fn anchor_line(a: &SignedAnchor) -> String {
    b64_encode(a.to_bytes())
}

/// Decodes anchors out of the text `GET /v1/anchors` returns.
pub fn parse_anchor_text(text: &str) -> Result<Vec<SignedAnchor>, AuditError> {
    text.lines()
        .map(|l| {
            let raw = b64_decode(l).ok_or_else(|| AuditError::AnchorFormat("not base64".into()))?;
            SignedAnchor::parse(&raw)
        })
        .collect()
}
