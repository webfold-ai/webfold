//! The HTTP surface.
//!
//! Trust model, in the order it is applied to every request:
//!
//! 1. The peer must be a configured trusted proxy. The tenant header is meaningful only because
//!    nothing else can reach this port; a request from anywhere else is refused outright.
//! 2. A per-address rate limit (the address is the proxy's `X-Forwarded-For` entry, which the
//!    trusted proxy appended).
//! 3. The tenant comes from the trusted header, **never** from the path or the body, and every
//!    Computer lookup is scoped to it: another tenant's Computer does not exist.
//! 4. Capability tokens (bearer header; query string for the WebSocket, which cannot set headers)
//!    are bound to the Computer and tenant and checked for scope. Every token problem answers the
//!    same `401 unauthorized`.

// The `Err` of the helpers below is the finished HTTP response, which the handler returns at once;
// boxing it would only add noise.
#![allow(clippy::result_large_err)]

use crate::config::{GatewayConfig, WorkloadPreset};
use crate::limits::{KeyedLimiter, StreamLimits};
use crate::metrics::GatewayMetrics;
use crate::revocations::Revocations;
use crate::stream;
use axum::body::{Body, Bytes};
use axum::extract::{Extension, Path, Query, State};
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::response::Response;
use axum::routing::{delete, get, patch, post};
use axum::Router;
use computer_session::{
    Computer, ComputerError, ComputerId, ComputerManager, ComputerSpec, Hardening, LandlockMode,
    ManagerError, RevokeOutcome, Scope, TenantId, Verified, WorkloadSpec, MAX_TOKEN_LEN,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

/// The TCP peer of a request (set per connection by the server loop).
#[derive(Clone, Copy, Debug)]
pub struct Peer(pub SocketAddr);

/// Shared state.
pub struct AppState {
    /// Configuration.
    pub cfg: GatewayConfig,
    /// The Computers.
    pub mgr: Arc<ComputerManager>,
    /// Ordinary-request limiter.
    pub req_limiter: KeyedLimiter<IpAddr>,
    /// Upgrade-attempt limiter.
    pub upgrade_limiter: KeyedLimiter<IpAddr>,
    /// Stream concurrency.
    pub streams: Arc<StreamLimits>,
    /// Counters.
    pub metrics: GatewayMetrics,
    /// Push notification of revocations to open streams.
    pub revocations: Revocations,
    /// Live settings, tuning and viewers of the Computers that have streams.
    pub live: crate::settings::Live,
    /// The headless exec service, when `[exec]` is enabled (set once at start).
    pub exec: std::sync::OnceLock<Arc<crate::exec::ExecService>>,
}

impl AppState {
    /// Builds the state from a config and a manager.
    pub fn new(cfg: GatewayConfig, mgr: Arc<ComputerManager>) -> Arc<Self> {
        let streams = StreamLimits::new(
            cfg.max_streams_total,
            cfg.max_streams_per_tenant,
            cfg.max_streams_per_computer,
        );
        Arc::new(Self {
            req_limiter: KeyedLimiter::new(cfg.rate_requests, 10_000),
            upgrade_limiter: KeyedLimiter::new(cfg.rate_upgrades, 10_000),
            streams,
            metrics: GatewayMetrics::default(),
            revocations: Revocations::default(),
            live: crate::settings::Live::default(),
            exec: std::sync::OnceLock::new(),
            cfg,
            mgr,
        })
    }
}

/// Builds the router.
pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/metrics", get(metrics))
        .route("/v1/computers", post(create).get(list_computers))
        .route("/v1/computers/{id}", get(status).delete(destroy))
        .route("/v1/computers/{id}/tokens", post(mint).get(list_tokens))
        .route(
            "/v1/computers/{id}/tokens/revoke-all",
            post(revoke_all_tokens),
        )
        .route("/v1/computers/{id}/tokens/{token_id}", delete(revoke_token))
        .route("/v1/computers/{id}/agent/resume", post(agent_resume))
        .route("/v1/computers/{id}/agent/guard", get(agent_guard))
        .route("/v1/computers/{id}/takeover", post(takeover))
        .route("/v1/computers/{id}/handback", post(handback))
        .route("/v1/computers/{id}/revoke", post(revoke))
        .route("/v1/computers/{id}/suspend", post(suspend))
        .route("/v1/computers/{id}/unsuspend", post(unsuspend))
        .route("/v1/computers/{id}/audit", get(audit))
        .route("/v1/computers/{id}/tree", get(crate::mobile::tree))
        .route("/v1/computers/{id}/display", patch(crate::mobile::display))
        .route("/v1/computers/{id}/stream", get(stream::handler))
        .route(
            "/v1/computers/{id}/settings",
            get(crate::settings::get_settings).patch(crate::settings::patch_settings),
        )
        .route("/v1/settings/schema", get(crate::settings::schema))
        .route(
            "/v1/computers/{id}/viewers",
            get(crate::viewport::list_viewers),
        )
        .route(
            "/v1/computers/{id}/viewers/{viewer}",
            axum::routing::patch(crate::viewport::patch_viewer),
        )
        .route("/v1/exec", post(crate::exec::submit))
        .route("/v1/exec/{id}/events", get(crate::exec::events))
        .route("/v1/exec/{id}/cancel", post(crate::exec::cancel))
        .fallback(|| async { err(StatusCode::NOT_FOUND, "not_found") })
        .layer(axum::middleware::map_response(harden_headers))
        .with_state(state)
}

/// Every response, including the router's own 404/405, carries the same safe headers.
async fn harden_headers(mut r: Response) -> Response {
    let h = r.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    h.insert(
        header::REFERRER_POLICY,
        header::HeaderValue::from_static("no-referrer"),
    );
    r
}

// ---- responses -------------------------------------------------------------------------------

pub(crate) fn respond(status: StatusCode, body: &Value) -> Response {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let mut r = Response::new(Body::from(bytes));
    *r.status_mut() = status;
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        "application/json"
            .parse()
            .unwrap_or_else(|_| header::HeaderValue::from_static("application/json")),
    );
    h.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    r
}

/// An error response with a stable machine-readable code and no detail an attacker could use.
pub(crate) fn err(status: StatusCode, code: &str) -> Response {
    respond(status, &json!({ "error": code }))
}

// ---- common prelude --------------------------------------------------------------------------

pub(crate) struct Ctx {
    pub tenant: TenantId,
}

/// Peer trust, address, rate limit. Does not need a tenant (health and metrics use it).
fn peer_prelude(
    state: &AppState,
    peer: Peer,
    headers: &HeaderMap,
    upgrade: bool,
) -> Result<IpAddr, Response> {
    state.metrics.requests.fetch_add(1, Ordering::Relaxed);
    if !state.cfg.trusted_proxies.contains(&peer.0.ip()) {
        state.metrics.untrusted_peer.fetch_add(1, Ordering::Relaxed);
        return Err(err(StatusCode::FORBIDDEN, "untrusted_peer"));
    }
    // The proxy appends the client address it saw; the rightmost entry is the only one it vouches for.
    let ip = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next())
        .and_then(|v| v.trim().parse::<IpAddr>().ok())
        .unwrap_or_else(|| peer.0.ip());
    let limiter = if upgrade {
        &state.upgrade_limiter
    } else {
        &state.req_limiter
    };
    if !limiter.allow(&ip) {
        state.metrics.rate_limited.fetch_add(1, Ordering::Relaxed);
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "rate_limited"));
    }
    Ok(ip)
}

pub(crate) fn prelude(
    state: &AppState,
    peer: Peer,
    headers: &HeaderMap,
    upgrade: bool,
) -> Result<Ctx, Response> {
    peer_prelude(state, peer, headers, upgrade)?;
    let mut values = headers.get_all(state.cfg.tenant_header.as_str()).iter();
    let (Some(v), None) = (values.next(), values.next()) else {
        return Err(err(StatusCode::UNAUTHORIZED, "tenant_required"));
    };
    let tenant = v
        .to_str()
        .ok()
        .and_then(|s| TenantId::new(s).ok())
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "tenant_required"))?;
    Ok(Ctx { tenant })
}

/// Resolves a Computer for the tenant. Unknown, malformed and foreign ids are all `404`.
pub(crate) fn fetch(state: &AppState, ctx: &Ctx, id: &str) -> Result<Computer, Response> {
    let not_found = || {
        state.metrics.not_found.fetch_add(1, Ordering::Relaxed);
        err(StatusCode::NOT_FOUND, "not_found")
    };
    let id = ComputerId::parse(id).map_err(|_| not_found())?;
    state.mgr.get(&ctx.tenant, &id).map_err(|e| match e {
        // Quarantined is not "gone": a client must not read it as a reason to create another.
        ManagerError::Quarantined(why) => respond(
            StatusCode::GONE,
            &json!({ "error": "quarantined", "reason": why }),
        ),
        _ => not_found(),
    })
}

pub(crate) fn bearer(headers: &HeaderMap) -> Option<&str> {
    // Exactly one credential: two Authorization headers are an ambiguity attack, not a request.
    let mut all = headers.get_all(header::AUTHORIZATION).iter();
    let (Some(first), None) = (all.next(), all.next()) else {
        return None;
    };
    let v = first.to_str().ok()?;
    let t = v.strip_prefix("Bearer ")?;
    (t.len() <= MAX_TOKEN_LEN).then_some(t)
}

pub(crate) fn unauthorized(state: &AppState) -> Response {
    state.metrics.unauthorized.fetch_add(1, Ordering::Relaxed);
    err(StatusCode::UNAUTHORIZED, "unauthorized")
}

pub(crate) fn authn(
    state: &AppState,
    c: &Computer,
    headers: &HeaderMap,
    scopes: &[Scope],
) -> Result<Verified, Response> {
    let token = bearer(headers).ok_or_else(|| unauthorized(state))?;
    c.authenticate(token, scopes)
        .map_err(|_| unauthorized(state))
}

pub(crate) async fn read_json<T: for<'de> Deserialize<'de> + Default>(
    state: &AppState,
    body: Body,
) -> Result<T, Response> {
    let limit = state.cfg.max_body_bytes;
    let timeout = Duration::from_millis(state.cfg.body_read_timeout_ms);
    let bytes: Bytes = match tokio::time::timeout(timeout, axum::body::to_bytes(body, limit)).await
    {
        Ok(Ok(b)) => b,
        Ok(Err(_)) => return Err(err(StatusCode::PAYLOAD_TOO_LARGE, "body_too_large")),
        Err(_) => return Err(err(StatusCode::REQUEST_TIMEOUT, "body_timeout")),
    };
    if bytes.is_empty() {
        return Ok(T::default());
    }
    // A body is a JSON object. serde would also build a struct from an array (`[true]`), which no
    // client has a reason to send and a parser-differential attack would love.
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| err(StatusCode::BAD_REQUEST, "bad_json"))?;
    if !value.is_object() {
        return Err(err(StatusCode::BAD_REQUEST, "bad_json"));
    }
    serde_json::from_value(value).map_err(|_| err(StatusCode::BAD_REQUEST, "bad_json"))
}

fn status_json(c: &Computer) -> Value {
    let s = c.status();
    json!({
        "id": s.id,
        "state": s.state,
        "epoch": s.epoch,
        "holder": s.holder,
        "closed": s.closed,
        "size": { "width": s.size.0, "height": s.size.1 },
        "kind": s.kind.as_str(),
        "profile": s.profile,
        "remaining_ms": s.remaining_ms,
        "workloads": s.workloads.iter().map(|w| json!({
            "id": w.id.0, "running": w.running, "exit_code": w.exit_code
        })).collect::<Vec<_>>(),
        "isolation": {
            "tier": s.hardening.tier,
            "shared_kernel": s.hardening.shared_kernel,
            "network_isolated": s.hardening.network_isolated,
            "pid_isolated": s.hardening.pid_isolated,
        },
        "vm_guest": s.vm_guest,
        "enforcement": s.enforcement.to_json(),
        "hardening": {
            "no_new_privs": s.hardening.no_new_privs,
            "process_group": s.hardening.process_group,
            "env_scrubbed": s.hardening.env_scrubbed,
            "fds_closed": s.hardening.fds_closed,
            "rlimits": s.hardening.rlimits,
            "landlock": match &s.hardening.landlock {
                computer_session::LandlockStatus::Off => json!({ "status": "off" }),
                computer_session::LandlockStatus::Unavailable(why) => json!({ "status": "unavailable", "reason": why }),
                computer_session::LandlockStatus::Enforced { abi, fully } => json!({ "status": "enforced", "abi": abi, "fully": fully }),
            },
        },
        "audit_events": s.audit_events,
        "audit": {
            "durable": s.audit.durable,
            "degraded": s.audit.degraded,
            "unflushed_events": s.audit.unflushed_events,
            "anchor": s.audit.anchor.as_ref().map(anchor_json),
        },
    })
}

fn anchor_json(a: &computer_takeover::AnchorSummary) -> Value {
    json!({ "seq": a.seq, "size": a.size, "head": a.head, "wall_ms": a.wall_ms, "sealed": a.sealed })
}

fn computer_err(state: &AppState, e: ComputerError) -> Response {
    match e {
        ComputerError::Audit(_) => err(StatusCode::SERVICE_UNAVAILABLE, "audit_unavailable"),
        ComputerError::Token(_) | ComputerError::WrongScope => unauthorized(state),
        ComputerError::Refused(r) => respond(
            StatusCode::CONFLICT,
            &json!({ "error": "refused", "reason": r.code() }),
        ),
        ComputerError::Closed => err(StatusCode::GONE, "closed"),
        ComputerError::Backend(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "backend_error"),
    }
}

// ---- handlers --------------------------------------------------------------------------------

async fn healthz() -> Response {
    respond(StatusCode::OK, &json!({ "ok": true }))
}

async fn metrics(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = peer_prelude(&state, peer, &headers, false) {
        return r;
    }
    let gauges = [
        (
            "computers_live",
            "Computers alive.",
            state.mgr.live() as u64,
        ),
        ("streams_open", "Streams open.", state.streams.open() as u64),
    ];
    let mut text = state.metrics.render(&gauges);
    text.push_str(&computer_session::render_hardening_metrics());
    // Per-Computer counters are summed over live Computers only; they reset when one closes.
    let (mut hi, mut hr, mut vd, mut aa, mut ar) = (0, 0, 0, 0, 0);
    for (tenant, _) in state.mgr.per_tenant() {
        for c in state.mgr.list(&tenant) {
            let m = c.metrics();
            hi += m.human_input_accepted.load(Ordering::Relaxed);
            hr += m.human_input_refused.load(Ordering::Relaxed);
            vd += m.view_input_dropped.load(Ordering::Relaxed);
            aa += m.agent_accepted.load(Ordering::Relaxed);
            ar += m.agent_refused.load(Ordering::Relaxed);
        }
    }
    for (n, h, v) in [
        (
            "human_input_accepted",
            "Human input events injected (live Computers).",
            hi,
        ),
        (
            "human_input_refused",
            "Human input events the arbiter refused (live Computers).",
            hr,
        ),
        (
            "view_input_dropped",
            "Input events dropped from view-only tokens (live Computers).",
            vd,
        ),
        (
            "agent_actions_accepted",
            "Agent actions authorised (live Computers).",
            aa,
        ),
        (
            "agent_actions_refused",
            "Agent actions refused (live Computers).",
            ar,
        ),
    ] {
        text.push_str(&format!("# HELP computer_gateway_{n} {h}\n# TYPE computer_gateway_{n} gauge\ncomputer_gateway_{n} {v}\n"));
    }
    let mut r = Response::new(Body::from(text));
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/plain; version=0.0.4"),
    );
    r
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct CreateBody {
    width: Option<u16>,
    height: Option<u16>,
    workload: Option<String>,
    max_lifetime_secs: Option<u64>,
    idle_timeout_secs: Option<u64>,
    /// `desktop` (default), `android`. `ios` is not built.
    kind: Option<String>,
    /// The device preset of a mobile Computer (`pixel-6`, ...). Fixes the screen.
    profile: Option<String>,
    /// Settings beyond the above: the JSON form of `PATCH …/settings` plus the create-only fields.
    settings: Option<Value>,
    /// Create-time hardening request: `landlock`, `seccomp`, `seccomp_profile`, `cgroup`.
    hardening: Option<Value>,
    /// The fleet segment to place the Computer in (checked by stage-2 admission).
    segment: Option<String>,
    /// The image class to run (checked by stage-2 admission).
    image_class: Option<String>,
}

/// The spec a create request starts from; also the warm pool's class. It carries the gateway's own
/// settings (the same patch a create with no `settings` gets), so such a create has exactly the
/// pool's class and can be served from the pool.
pub fn default_spec(cfg: &GatewayConfig) -> Result<ComputerSpec, computer_session::SettingsError> {
    Ok(ComputerSpec {
        hardening: Hardening {
            landlock: landlock_mode(&cfg.landlock),
            seccomp: cfg.hardening.seccomp_policy(),
            cgroup: cfg.hardening.cgroup_policy(),
            ..Hardening::default()
        },
        settings: crate::settings::spec_settings(cfg, None)?,
        ..ComputerSpec::default()
    })
}

fn landlock_mode(s: &str) -> LandlockMode {
    match s {
        "off" => LandlockMode::Off,
        "required" => LandlockMode::Required,
        _ => LandlockMode::BestEffort,
    }
}

fn workload_spec(p: &WorkloadPreset) -> WorkloadSpec {
    let mut w = WorkloadSpec::new(p.program.clone(), &[]);
    w.args = p.args.clone();
    w.env = p.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    w
}

async fn create(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    req: Request<Body>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let body: CreateBody = match read_json(&state, req.into_body()).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let mut spec = match default_spec(&state.cfg) {
        Ok(s) => s,
        Err(e) => return crate::settings::settings_error(&e),
    };
    match crate::mobile::apply_kind(&mut spec, body.kind.as_deref(), body.profile.as_deref()) {
        Ok(()) => {}
        Err(code) => return err(StatusCode::BAD_REQUEST, code),
    }
    match crate::settings::spec_settings(&state.cfg, body.settings.as_ref()) {
        Ok(p) => spec.settings = p,
        Err(e) => return crate::settings::settings_error(&e),
    }
    if let Err(e) =
        crate::settings::hardening_request(&state.cfg, body.hardening.as_ref(), &mut spec.hardening)
    {
        return crate::settings::settings_error(&e);
    }
    if spec.kind.is_mobile()
        && (body.width.is_some() || body.height.is_some() || body.workload.is_some())
    {
        // The preset fixes the screen, and a mobile Computer runs APKs by digest, not programs.
        return err(StatusCode::BAD_REQUEST, "invalid_spec");
    }
    if let Some(w) = body.width {
        spec.width = w;
    }
    if let Some(h) = body.height {
        spec.height = h;
    }
    if let Some(s) = body.max_lifetime_secs {
        spec.max_lifetime = Duration::from_secs(s);
    }
    if let Some(s) = body.idle_timeout_secs {
        spec.idle_timeout = Duration::from_secs(s);
    }
    if let Err(e) = computer_session::ComputerSettings::for_spec(&spec) {
        return crate::settings::settings_error(&e);
    }
    let preset = match body.workload.as_deref() {
        None => None,
        Some(name) => match state.cfg.workloads.get(name) {
            Some(p) => Some(workload_spec(p)),
            None => return err(StatusCode::BAD_REQUEST, "unknown_workload"),
        },
    };
    // The dial key is a credential: a header only, never a body field or a log line.
    let placement = computer_session::Placement {
        segment: body.segment.clone(),
        image_class: body.image_class.clone(),
        dialkey: headers
            .get("x-dial-key")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string),
    };
    let mgr = state.mgr.clone();
    let tenant = ctx.tenant.clone();
    let made = tokio::task::spawn_blocking(move || {
        mgr.create_placed(&tenant, &spec, preset.as_ref(), &placement)
    })
    .await;
    match made {
        Ok(Ok(c)) => {
            state
                .metrics
                .computers_created
                .fetch_add(1, Ordering::Relaxed);
            respond(StatusCode::CREATED, &status_json(&c))
        }
        Ok(Err(ManagerError::Limit(_))) => err(StatusCode::TOO_MANY_REQUESTS, "computer_limit"),
        Ok(Err(ManagerError::Refused(r))) => {
            use computer_session::RefusedReason as R;
            tracing::warn!(reason = r.reason.as_str(), detail = %r.detail, "create refused by stage-2 admission");
            let status = match r.reason {
                R::Capacity | R::IdRangeExhausted => StatusCode::TOO_MANY_REQUESTS,
                R::MissingDialKey | R::DialKeyRejected => StatusCode::FORBIDDEN,
                R::Segment | R::ImageClass | R::NoPoolOwns => StatusCode::UNPROCESSABLE_ENTITY,
            };
            // The reason is named; the detail (which lists what this host serves) stays in the log.
            respond(
                status,
                &json!({ "error": "refused", "reason": r.reason.as_str() }),
            )
        }
        Ok(Err(ManagerError::Journal(m))) => {
            tracing::error!(error = %m, "a Computer was not started: the journal cannot record it");
            err(StatusCode::SERVICE_UNAVAILABLE, "journal_unavailable")
        }
        Ok(Err(ManagerError::Overloaded(r))) => {
            tracing::warn!(
                reason = r.reason.as_str(),
                "create refused: host overloaded"
            );
            err(StatusCode::TOO_MANY_REQUESTS, "overloaded")
        }
        Ok(Err(ManagerError::Computer(ComputerError::Audit(m)))) => {
            tracing::error!(error = %m, "a Computer was not started: its audit cannot be made durable");
            err(StatusCode::SERVICE_UNAVAILABLE, "audit_unavailable")
        }
        Ok(Err(ManagerError::HardeningRefused(r))) => {
            tracing::warn!(error = %r, "a Computer was refused: required hardening cannot be enforced");
            respond(
                StatusCode::SERVICE_UNAVAILABLE,
                &json!({
                    "error": "hardening_unavailable",
                    "gaps": r.gaps.iter().map(|g| json!({ "control": g.control, "code": g.code.as_str() })).collect::<Vec<_>>(),
                }),
            )
        }
        Ok(Err(ManagerError::Backend(m))) if m.contains("invalid request") => {
            err(StatusCode::BAD_REQUEST, "invalid_spec")
        }
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "create failed");
            err(StatusCode::INTERNAL_SERVER_ERROR, "create_failed")
        }
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "create_failed"),
    }
}

/// `GET /v1/computers`: the live Computers of the authenticated tenant, in id order. The tenant comes from
/// the trusted header only (never a query or path), and each entry is the same `status_json` the single-
/// Computer route returns, which carries no token, path or pid.
async fn list_computers(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let mut live = state.mgr.list(&ctx.tenant);
    live.sort_by_key(|c| c.status().id);
    let computers: Vec<Value> = live.iter().map(status_json).collect();
    respond(StatusCode::OK, &json!({ "computers": computers }))
}

async fn status(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    match fetch(&state, &ctx, &id) {
        Ok(c) => respond(StatusCode::OK, &status_json(&c)),
        Err(r) => r,
    }
}

async fn destroy(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let Ok(cid) = ComputerId::parse(&id) else {
        return err(StatusCode::NOT_FOUND, "not_found");
    };
    let mgr = state.mgr.clone();
    let tenant = ctx.tenant.clone();
    let cid_text = cid.as_str().to_string();
    let r = tokio::task::spawn_blocking(move || mgr.destroy(&tenant, &cid, "deleted")).await;
    match r {
        Ok(Ok(())) => {
            // The Computer is closed (and its audit sealed): end its streams now.
            state.revocations.notify(&cid_text);
            state.live.forget(&cid_text);
            state
                .metrics
                .computers_destroyed
                .fetch_add(1, Ordering::Relaxed);
            respond(StatusCode::OK, &json!({ "deleted": true }))
        }
        _ => {
            state.metrics.not_found.fetch_add(1, Ordering::Relaxed);
            err(StatusCode::NOT_FOUND, "not_found")
        }
    }
}

/// The user the trusted proxy named in the actor header (exactly one value), if any.
fn actor_from(state: &AppState, headers: &HeaderMap) -> Option<String> {
    if state.cfg.actor_header.is_empty() {
        return None;
    }
    let mut values = headers.get_all(state.cfg.actor_header.as_str()).iter();
    match (values.next(), values.next()) {
        (Some(v), None) => v.to_str().ok().map(str::to_string),
        _ => None,
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct MintBody {
    scope: String,
    ttl_secs: Option<u64>,
}

async fn mint(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
    req: Request<Body>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let body: MintBody = match read_json(&state, req.into_body()).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let Some(scope) = Scope::parse(&body.scope) else {
        return err(StatusCode::BAD_REQUEST, "bad_scope");
    };
    let ttl = body
        .ttl_secs
        .unwrap_or(900)
        .clamp(1, state.cfg.max_token_ttl_secs);
    // Who asked: the tenant the trusted proxy vouched for and, when it names one, the user.
    let minter = match actor_from(&state, &headers) {
        Some(u) => format!("tenant:{}/{u}", ctx.tenant.as_str()),
        None => format!("tenant:{}", ctx.tenant.as_str()),
    };
    match c.mint_token_as(&minter, scope, Duration::from_secs(ttl)) {
        Ok(t) => respond(
            StatusCode::CREATED,
            &json!({
                "token": t.token,
                "token_id": t.id,
                "scope": scope.as_str(),
                "expires_in_secs": ttl,
                "stream_path": format!("/v1/computers/{}/stream", c.id()),
            }),
        ),
        Err(e) => computer_err(&state, e),
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct ReasonBody {
    reason: String,
}

async fn takeover(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
    req: Request<Body>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let v = match authn(&state, &c, &headers, &[Scope::Control]) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let body: ReasonBody = match read_json(&state, req.into_body()).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    match c.takeover(&v, &body.reason) {
        Ok(g) => {
            state.metrics.takeovers.fetch_add(1, Ordering::Relaxed);
            respond(
                StatusCode::OK,
                &json!({ "epoch": g.epoch, "state": g.state, "hard_deadline_ms": g.hard_deadline_ms }),
            )
        }
        Err(e) => computer_err(&state, e),
    }
}

async fn handback(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let v = match authn(&state, &c, &headers, &[Scope::Control]) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match c.handback(&v) {
        Ok(()) => {
            state.metrics.handbacks.fetch_add(1, Ordering::Relaxed);
            respond(StatusCode::OK, &json!({ "state": c.status().state }))
        }
        Err(e) => computer_err(&state, e),
    }
}

async fn operator_action(
    state: Arc<AppState>,
    peer: Peer,
    headers: HeaderMap,
    id: String,
    req: Request<Body>,
    f: fn(&Computer, &Verified, &str) -> Result<(), ComputerError>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let v = match authn(&state, &c, &headers, &[Scope::Operator]) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let body: ReasonBody = match read_json(&state, req.into_body()).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    match f(&c, &v, &body.reason) {
        Ok(()) => respond(StatusCode::OK, &json!({ "state": c.status().state })),
        Err(e) => computer_err(&state, e),
    }
}

async fn revoke(
    State(s): State<Arc<AppState>>,
    Extension(p): Extension<Peer>,
    h: HeaderMap,
    Path(id): Path<String>,
    req: Request<Body>,
) -> Response {
    operator_action(s, p, h, id, req, Computer::force_revoke).await
}

async fn suspend(
    State(s): State<Arc<AppState>>,
    Extension(p): Extension<Peer>,
    h: HeaderMap,
    Path(id): Path<String>,
    req: Request<Body>,
) -> Response {
    operator_action(s, p, h, id, req, Computer::suspend).await
}

async fn unsuspend(
    State(s): State<Arc<AppState>>,
    Extension(p): Extension<Peer>,
    h: HeaderMap,
    Path(id): Path<String>,
    req: Request<Body>,
) -> Response {
    operator_action(s, p, h, id, req, Computer::unsuspend).await
}

async fn audit(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    if let Err(r) = authn(&state, &c, &headers, &[Scope::Operator]) {
        return r;
    }
    let a = c.audit();
    respond(
        StatusCode::OK,
        &json!({
            "context": a.context,
            "head": a.head,
            "count": a.events.len(),
            "events": a.events,
            "durable": a.durable,
            "anchor": a.anchor.as_ref().map(anchor_json),
        }),
    )
}

// ---- tokens: list, revoke, revoke all ----------------------------------------------------------

/// A token id is exactly 16 lower-case hex digits; anything else is not worth looking up.
fn valid_token_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

async fn list_tokens(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let v = match authn(&state, &c, &headers, &[Scope::Operator]) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match c.list_tokens(&v) {
        Ok(list) => {
            let now = c.clock_ms();
            let tokens: Vec<Value> = list
                .iter()
                .map(|t| {
                    json!({
                        "token_id": t.id,
                        "scope": t.scope.as_str(),
                        "revoked": t.revoked,
                        "expires_in_ms": t.expires_at_ms.saturating_sub(now),
                    })
                })
                .collect();
            respond(StatusCode::OK, &json!({ "tokens": tokens }))
        }
        Err(e) => computer_err(&state, e),
    }
}

async fn revoke_token(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path((id, token_id)): Path<(String, String)>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let v = match authn(&state, &c, &headers, &[Scope::Operator]) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if !valid_token_id(&token_id) {
        return err(StatusCode::BAD_REQUEST, "bad_token_id");
    }
    match c.revoke_token_as(&v, &token_id) {
        Ok(outcome) => {
            let name = match outcome {
                RevokeOutcome::Revoked => {
                    state.metrics.tokens_revoked.fetch_add(1, Ordering::Relaxed);
                    "revoked"
                }
                RevokeOutcome::AlreadyRevoked => {
                    state
                        .metrics
                        .token_revocations_repeated
                        .fetch_add(1, Ordering::Relaxed);
                    "already_revoked"
                }
                RevokeOutcome::Unknown => {
                    state
                        .metrics
                        .token_revocations_repeated
                        .fetch_add(1, Ordering::Relaxed);
                    "unknown"
                }
            };
            // The revocation is in effect; wake the streams so they close now, not at the next tick.
            state.revocations.notify(c.id().as_str());
            respond(
                StatusCode::OK,
                &json!({ "token_id": token_id, "outcome": name }),
            )
        }
        Err(e) => computer_err(&state, e),
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct RevokeAllBody {
    include_self: bool,
}

async fn revoke_all_tokens(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
    req: Request<Body>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let v = match authn(&state, &c, &headers, &[Scope::Operator]) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let body: RevokeAllBody = match read_json(&state, req.into_body()).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    match c.revoke_all_tokens_as(&v, body.include_self) {
        Ok(done) => {
            state
                .metrics
                .tokens_revoked
                .fetch_add(done.revoked.len() as u64, Ordering::Relaxed);
            state.revocations.notify(c.id().as_str());
            respond(
                StatusCode::OK,
                &json!({ "revoked": done.revoked, "count": done.revoked.len(), "include_self": body.include_self }),
            )
        }
        Err(e) => computer_err(&state, e),
    }
}

// ---- the agent's endpoints ---------------------------------------------------------------------

async fn agent_resume(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let v = match authn(&state, &c, &headers, &[Scope::Agent]) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match c.agent_resume(&v) {
        Ok(g) => {
            state.metrics.agent_resumes.fetch_add(1, Ordering::Relaxed);
            respond(
                StatusCode::OK,
                &json!({ "epoch": g.epoch, "state": g.state }),
            )
        }
        Err(e) => computer_err(&state, e),
    }
}

/// Query string of the guard endpoint.
#[derive(Deserialize, Default)]
struct GuardQuery {
    /// The fencing epoch the agent holds (default: the current one).
    epoch: Option<String>,
}

async fn agent_guard(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<GuardQuery>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let v = match authn(&state, &c, &headers, &[Scope::Agent]) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let presented = match q.epoch.as_deref() {
        None => None,
        Some(t) => match t.parse::<u64>() {
            Ok(n) => Some(n),
            Err(_) => return err(StatusCode::BAD_REQUEST, "bad_epoch"),
        },
    };
    match c.agent_guard(&v, presented) {
        Ok(g) => {
            state.metrics.agent_guards.fetch_add(1, Ordering::Relaxed);
            respond(
                StatusCode::OK,
                &json!({
                    "may_inject": g.may_inject,
                    "reason": g.reason,
                    "state": g.state,
                    "epoch": g.epoch,
                    "presented_epoch": g.presented_epoch,
                }),
            )
        }
        Err(e) => computer_err(&state, e),
    }
}

/// Query string of the stream endpoint.
#[derive(Deserialize, Default)]
pub struct StreamQuery {
    /// The capability token.
    #[serde(default)]
    pub token: String,
}
