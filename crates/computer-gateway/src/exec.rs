//! The headless exec route: run a program in a sandbox with no Computer, no desktop and no human.
//!
//! * `POST /v1/exec` admits an exec and answers `{exec_id, existing}`.
//! * `GET /v1/exec/{id}/events?from=N` streams its events as resumable Server-Sent Events. Each
//!   frame's `id` is the event's sequence number, so a client resumes with `from = last id + 1`. A
//!   reader that asks for an event that has already been evicted receives a `gap` event naming the
//!   missing range.
//! * `POST /v1/exec/{id}/cancel` stops it.
//!
//! **Credentials.** Bearer tokens of the `exec` scope: `tcx1.<16 hex id>.<64 hex secret>`. The
//! configuration holds, per token, the tenant it belongs to, an optional expiry and
//! `SHA-256(domain || len(tenant) || tenant || secret)`. The secret itself is never stored. A
//! token works only for its own tenant, and every exec and event lookup is scoped to that tenant.
//! The trust model for `X-Ptyktos-Tenant` is the same as for the Computer routes: it is read only
//! from a trusted proxy.
//!
//! **Tiers.** This route runs the WASM tier only. It refuses nothing based on the Computer backend,
//! because it never touches one; the process tier's refusal applies to the Computer-bound route.

#![allow(clippy::result_large_err)]

use crate::app::{bearer, err, prelude, unauthorized, AppState, Peer};
use axum::body::{Body, Bytes};
use axum::extract::{Extension, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use computer_exec::audit::{Auditor, FileAudit, MemoryAudit};
use computer_exec::{
    Admit, AuditDetail, CancelReason, ExecError, ExecId, ExecManager, ExecRequest, ExecRequestWire,
    ManagerConfig,
};
use computer_exec::wasm::egress::{
    Egress, EgressPolicy, FetchLimits, HostRule, SystemResolver, TcpConnector,
};
use computer_exec::wasm::engine::{EngineConfig, WasmEngine};
use computer_exec::wasm::{Preopen, Profile, WasmBackend};
use futures_util::stream;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;

const TOKEN_PREFIX: &str = "tcx1.";
const HASH_DOMAIN: &[u8] = b"ptyktos.computer-gateway.exec-token.v1";

/// `[exec]` in the gateway configuration. Off unless `enabled` is set.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ExecSection {
    /// Serve the exec routes.
    pub enabled: bool,
    /// Directory of `<sha256-hex>.wasm` modules the operator (or `hosting-runtime`) populated.
    pub artifact_dir: Option<PathBuf>,
    /// Parent of the per-exec scratch directories (needed by profiles with `scratch`).
    pub scratch_root: Option<PathBuf>,
    /// File of the exec audit chain (created `0600`). Absent: the chain is in memory only.
    pub audit_file: Option<PathBuf>,
    /// Execs running at once, all tenants.
    pub max_running_total: usize,
    /// Execs running at once, one tenant.
    pub max_running_per_tenant: usize,
    /// Largest `timeout_ms` a request may ask for.
    pub max_timeout_ms: u64,
    /// Largest request body (stdin is base64 inside it).
    pub max_body_bytes: usize,
    /// Largest linear memory the engine will ever give one guest, in MiB.
    pub max_memory_mib: u32,
    /// Capability profiles. Requests pick one by name; `default` (nothing granted) always exists.
    pub profiles: Vec<ExecProfileConfig>,
    /// Bearer tokens.
    pub tokens: Vec<ExecTokenConfig>,
}

impl Default for ExecSection {
    fn default() -> Self {
        Self {
            enabled: false,
            artifact_dir: None,
            scratch_root: None,
            audit_file: None,
            max_running_total: 64,
            max_running_per_tenant: 8,
            max_timeout_ms: 300_000,
            max_body_bytes: 2 << 20,
            max_memory_mib: 256,
            profiles: Vec::new(),
            tokens: Vec::new(),
        }
    }
}

/// One capability profile.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ExecProfileConfig {
    /// The name a request uses.
    pub name: String,
    /// Mount a fresh scratch directory at `/scratch` (needs `scratch_root`).
    pub scratch: bool,
    /// Mount this host directory read-only at `/data`.
    pub read_only_dir: Option<PathBuf>,
    /// HTTP egress: exact host names and ports.
    pub egress: Vec<EgressRuleConfig>,
    /// Memory when a request names none, in MiB.
    pub default_memory_mib: u32,
    /// Largest memory a request may ask for, in MiB.
    pub max_memory_mib: u32,
}

/// One egress rule.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct EgressRuleConfig {
    /// Exact host name.
    pub host: String,
    /// Ports.
    pub ports: Vec<u16>,
}

/// One bearer token: its tenant and the hash of its secret.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecTokenConfig {
    /// 16 lower-case hex digits.
    pub id: String,
    /// The tenant the token belongs to.
    pub tenant: String,
    /// `SHA-256(domain || len(tenant) || tenant || secret)` as 64 hex digits; see [`secret_hash`].
    pub secret_sha256: String,
    /// Unix seconds after which the token is refused.
    #[serde(default)]
    pub expires_at_unix: Option<u64>,
}

/// The hash stored in configuration for a token secret (operator tooling uses this to prepare
/// the config file; the gateway uses it to check a presented token).
pub fn secret_hash(tenant: &str, secret: &str) -> String {
    let mut h = Sha256::new();
    h.update(HASH_DOMAIN);
    h.update((tenant.len() as u64).to_be_bytes());
    h.update(tenant.as_bytes());
    h.update(secret.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn is_hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The running exec service: its manager and its tokens.
pub struct ExecService {
    mgr: ExecManager,
    tokens: HashMap<String, ExecTokenConfig>,
    max_body: usize,
}

impl ExecService {
    /// Builds the engine, profiles, audit and manager from the configuration.
    pub fn build(cfg: &ExecSection) -> Result<Self, String> {
        let mut tokens = HashMap::new();
        for t in &cfg.tokens {
            if !is_hex(&t.id, 16) || !is_hex(&t.secret_sha256, 64) || t.tenant.is_empty() {
                return Err(
                    "exec: a token needs a 16-hex id, a tenant and a 64-hex secret_sha256".into(),
                );
            }
            if tokens.insert(t.id.clone(), t.clone()).is_some() {
                return Err("exec: duplicate token id".into());
            }
        }
        let engine = WasmEngine::new(EngineConfig {
            max_memory_bytes: (cfg.max_memory_mib as usize) << 20,
            artifact_dir: cfg.artifact_dir.clone(),
            ..EngineConfig::default()
        })
        .map_err(|e| e.to_string())?;
        let mut profiles = Vec::new();
        for p in &cfg.profiles {
            let preopen = match (p.scratch, &p.read_only_dir) {
                (true, _) => Some(Preopen::Scratch {
                    root: cfg
                        .scratch_root
                        .clone()
                        .ok_or("exec: a scratch profile needs scratch_root")?,
                }),
                (false, Some(h)) => Some(Preopen::ReadOnly { host: h.clone() }),
                (false, None) => None,
            };
            let egress = if p.egress.is_empty() {
                None
            } else {
                let rules = p
                    .egress
                    .iter()
                    .map(|r| HostRule::new(&r.host, &r.ports))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| format!("exec: egress: {e}"))?;
                let policy = EgressPolicy::new(rules).map_err(|e| format!("exec: egress: {e}"))?;
                Some(Arc::new(Egress::new(
                    policy,
                    Arc::new(SystemResolver),
                    Arc::new(TcpConnector),
                    FetchLimits::default(),
                )))
            };
            profiles.push(Profile {
                name: p.name.clone(),
                preopen,
                egress,
                default_memory_mib: p.default_memory_mib.max(1),
                max_memory_mib: p.max_memory_mib.clamp(1, cfg.max_memory_mib.max(1)),
            });
        }
        let backend = Arc::new(WasmBackend::new(Arc::new(engine), profiles));
        let auditor = match &cfg.audit_file {
            Some(path) => {
                let (sink, tail) =
                    FileAudit::open(path, "exec").map_err(|e| format!("exec audit: {e}"))?;
                Auditor::resume("exec", Box::new(sink), tail, AuditDetail::Hash)
            }
            None => {
                tracing::warn!("exec audit is in memory only: a restart loses it");
                Auditor::new("exec", Box::new(MemoryAudit::new()), AuditDetail::Hash)
            }
        };
        let mgr = ExecManager::new(
            backend,
            Arc::new(auditor),
            ManagerConfig {
                max_total: cfg.max_running_total,
                max_per_tenant: cfg.max_running_per_tenant,
                max_timeout_ms: cfg.max_timeout_ms,
                ..ManagerConfig::default()
            },
        );
        Ok(Self {
            mgr,
            tokens,
            max_body: cfg.max_body_bytes,
        })
    }

    /// The token id if `bearer` is a valid, unexpired exec token of `tenant`.
    fn authorise(&self, bearer: &str, tenant: &str, now_unix: u64) -> Option<String> {
        let rest = bearer.strip_prefix(TOKEN_PREFIX)?;
        let (id, secret) = rest.split_once('.')?;
        if !is_hex(id, 16) || !is_hex(secret, 64) {
            return None;
        }
        let entry = self.tokens.get(id);
        // Spend the same work for unknown ids, as the Computer tokens do.
        let want = entry.map_or_else(|| "0".repeat(64), |e| e.secret_sha256.clone());
        let tenant_of = entry.map_or("unknown", |e| e.tenant.as_str());
        let got = secret_hash(tenant_of, secret);
        let same = got.as_bytes().ct_eq(want.as_bytes());
        let entry = entry?;
        let fresh = entry.expires_at_unix.is_none_or(|t| now_unix < t);
        (bool::from(same) && entry.tenant == tenant && fresh).then(|| id.to_string())
    }

    /// The manager (for tests and for the operator surface).
    pub fn manager(&self) -> &ExecManager {
        &self.mgr
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn json_response(status: StatusCode, body: &Value) -> Response {
    let mut r = Response::new(Body::from(serde_json::to_vec(body).unwrap_or_default()));
    *r.status_mut() = status;
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    h.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    r
}

fn exec_err(e: ExecError) -> Response {
    match e {
        ExecError::Invalid { field, .. } => json_response(
            StatusCode::BAD_REQUEST,
            &json!({"error": "invalid_request", "field": field}),
        ),
        ExecError::Unsupported(_) => json_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!({"error": "unsupported"}),
        ),
        ExecError::Busy(_) => {
            json_response(StatusCode::TOO_MANY_REQUESTS, &json!({"error": "busy"}))
        }
        ExecError::AuditUnavailable => json_response(
            StatusCode::SERVICE_UNAVAILABLE,
            &json!({"error": "audit_unavailable"}),
        ),
        ExecError::NotFound => json_response(StatusCode::NOT_FOUND, &json!({"error": "not_found"})),
        ExecError::ClientRefConflict => json_response(
            StatusCode::CONFLICT,
            &json!({"error": "client_ref_conflict"}),
        ),
        ExecError::Artifact(_) => json_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!({"error": "artifact"}),
        ),
        ExecError::Backend(_) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &json!({"error": "backend_error"}),
        ),
        _ => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &json!({"error": "internal"}),
        ),
    }
}

/// The exec service and the caller's authorisation, or the response that refuses it.
fn gate(
    state: &AppState,
    peer: Peer,
    headers: &HeaderMap,
) -> Result<(Arc<ExecService>, String, String), Response> {
    let Some(svc) = state.exec.get().cloned() else {
        return Err(err(StatusCode::NOT_FOUND, "not_found"));
    };
    let ctx = prelude(state, peer, headers, false)?;
    let tenant = ctx.tenant.as_str().to_string();
    let token = bearer(headers).ok_or_else(|| unauthorized(state))?;
    let token_id = svc
        .authorise(token, &tenant, now_unix())
        .ok_or_else(|| unauthorized(state))?;
    Ok((svc, tenant, token_id))
}

/// `POST /v1/exec`.
pub async fn submit(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (svc, tenant, token_id) = match gate(&state, peer, &headers) {
        Ok(g) => g,
        Err(r) => return r,
    };
    let bytes: Bytes = match axum::body::to_bytes(body, svc.max_body).await {
        Ok(b) => b,
        Err(_) => return err(StatusCode::PAYLOAD_TOO_LARGE, "body_too_large"),
    };
    let wire: ExecRequestWire = match serde_json::from_slice(&bytes) {
        Ok(w) => w,
        Err(_) => return err(StatusCode::BAD_REQUEST, "bad_json"),
    };
    let req = match ExecRequest::try_from(wire) {
        Ok(r) => r,
        Err(e) => return exec_err(e),
    };
    let who = Admit {
        tenant,
        token_id,
        computer: None,
        epoch: 0,
    };
    match svc.mgr.submit(&who, req) {
        Ok(s) => json_response(
            if s.existing {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            },
            &json!({"exec_id": s.exec_id.as_str(), "existing": s.existing}),
        ),
        Err(e) => exec_err(e),
    }
}

/// Holds an SSE stream open. When the client goes away, a `kill_on_disconnect` exec is cancelled.
struct Watch {
    svc: Arc<ExecService>,
    tenant: String,
    id: ExecId,
    kill: bool,
}

impl Drop for Watch {
    fn drop(&mut self) {
        if self.kill {
            let _ = self
                .svc
                .mgr
                .cancel(&self.tenant, &self.id, CancelReason::Disconnect);
        }
    }
}

/// `GET /v1/exec/{id}/events?from=N`.
pub async fn events(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let (svc, tenant, _) = match gate(&state, peer, &headers) {
        Ok(g) => g,
        Err(r) => return r,
    };
    let Ok(exec_id) = ExecId::parse(&id) else {
        return err(StatusCode::NOT_FOUND, "not_found");
    };
    let from: u64 = match q.get("from") {
        None => 0,
        Some(s) => match s.parse() {
            Ok(v) => v,
            Err(_) => return err(StatusCode::BAD_REQUEST, "bad_from"),
        },
    };
    let view = match svc.mgr.get(&tenant, &exec_id) {
        Ok(v) => v,
        Err(_) => return err(StatusCode::NOT_FOUND, "not_found"),
    };
    let watch = Watch {
        svc: svc.clone(),
        tenant,
        id: exec_id,
        kill: view.kill_on_disconnect,
    };
    // Each step waits (off the async workers) for the next events, yields them as SSE frames, and
    // ends the body after the terminal event. Dropping the body (client gone) drops `watch`.
    let body = stream::unfold(Some((view.log, from, watch)), |state| async move {
        let (log, seq, watch) = state?;
        let l2 = log.clone();
        let r =
            tokio::task::spawn_blocking(move || l2.wait_from(seq, 256, Duration::from_millis(500)))
                .await
                .ok()?;
        let mut out = String::new();
        for e in &r.events {
            out.push_str(&e.to_sse());
        }
        let next = (!r.done).then_some((log, r.next, watch));
        Some((Ok::<Bytes, Infallible>(Bytes::from(out)), next))
    });
    let mut resp = Response::new(Body::from_stream(body));
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/event-stream"),
    );
    h.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    resp
}

/// `POST /v1/exec/{id}/cancel`.
pub async fn cancel(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let (svc, tenant, _) = match gate(&state, peer, &headers) {
        Ok(g) => g,
        Err(r) => return r,
    };
    let Ok(exec_id) = ExecId::parse(&id) else {
        return err(StatusCode::NOT_FOUND, "not_found");
    };
    match svc.mgr.cancel(&tenant, &exec_id, CancelReason::Client) {
        Ok(()) => json_response(StatusCode::ACCEPTED, &json!({"outcome": "requested"})),
        Err(_) => err(StatusCode::NOT_FOUND, "not_found"),
    }
}
