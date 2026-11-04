//! Settings over HTTP, and the live state that carries a change to the streams that are open.
//!
//! * `GET /v1/computers/{id}/settings`: every setting, any live token of the Computer.
//! * `PATCH /v1/computers/{id}/settings`: a partial update. A `control` or `operator` token may
//!   ask; which fields each may change, and the rule that hardening only tightens, are
//!   `computer_session::settings`'s. The change is applied (the display, the cgroup, the arbiter),
//!   audited, and published to every open stream before the call returns.
//! * `GET /v1/settings/schema`: every field with its range, default, scope, effect and hardening
//!   direction (tenant header only; it describes the API, not a Computer).
//!
//! Errors are `{"error": <code>, "field": <dotted name>, "detail": <short text>}`:
//! `400` for a value that is wrong (`bad_type`, `unknown_field`, `out_of_range`, `inconsistent`),
//! `403 forbidden_field` when the token's scope may not change that field, `409` for
//! `immutable_field`, `loosens_hardening`, `size_locked` and `unsupported`, `429 rate_limited` for
//! screen changes that come too fast, and `500 apply_failed` when the backend could not do it
//! (nothing was changed).

// The `Err` of the helpers below is the finished HTTP response, which the handler returns at once.
#![allow(clippy::result_large_err)]

use crate::app::{err, fetch, prelude, unauthorized, AppState, Ctx, Peer};
use crate::config::GatewayConfig;
use axum::body::{Body, Bytes};
use axum::extract::{Extension, Path, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use computer_display::StreamTuning;
use computer_session::{
    ApplyError, Computer, ComputerError, ComputerSettings, EnforceMode, Field, Hardening, Scope,
    SeccompProfile, SettingsCode, SettingsError, SettingsPatch, Val, Verified, PRESETS,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;

// ---- the live state ---------------------------------------------------------------------------

/// Who asked for the latest screen resize, and how many there have been (see
/// `computer_display::DesktopControl::last_resize`).
#[derive(Default)]
pub struct Ledger(Mutex<(u64, Option<u64>)>);

impl Ledger {
    /// Records a resize asked for by `viewer` (`None`: the API).
    pub fn bump(&self, viewer: Option<u64>) {
        let mut l = self.0.lock().unwrap_or_else(|p| p.into_inner());
        l.0 += 1;
        l.1 = viewer;
    }

    /// `(count, latest asker)`.
    pub fn get(&self) -> (u64, Option<u64>) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// What the streams of one Computer share.
pub(crate) struct Entry {
    pub(crate) settings: watch::Sender<Arc<ComputerSettings>>,
    pub(crate) tuning: watch::Sender<StreamTuning>,
    pub(crate) ledger: Arc<Ledger>,
    pub(crate) viewers: Vec<crate::viewport::ViewerSlot>,
    pub(crate) next_viewer: u64,
}

/// The live state of every Computer that has had a stream or a settings change: the current
/// settings (to watch), the tuning the RFB layer follows, the resize ledger and the viewers.
#[derive(Default)]
pub struct Live {
    pub(crate) map: Mutex<HashMap<String, Entry>>,
}

/// More entries than this and the ones nobody is watching are dropped when a new one is made.
const PRUNE_ABOVE: usize = 256;

/// A Computer's live channels, for one stream.
pub struct Attached {
    /// The settings, updated on every change.
    pub settings: watch::Receiver<Arc<ComputerSettings>>,
    /// The streaming tuning derived from them.
    pub tuning: watch::Receiver<StreamTuning>,
    /// The resize ledger.
    pub ledger: Arc<Ledger>,
}

impl Live {
    /// Joins the live state of `c`, creating it from the Computer's current settings.
    pub fn attach(&self, c: &Computer) -> Attached {
        let mut m = self.map.lock().unwrap_or_else(|p| p.into_inner());
        if !m.contains_key(c.id().as_str()) && m.len() >= PRUNE_ABOVE {
            m.retain(|_, e| e.settings.receiver_count() > 0 || !e.viewers.is_empty());
        }
        let e = m.entry(c.id().as_str().to_string()).or_insert_with(|| {
            let s = c.settings();
            Entry {
                tuning: watch::channel(s.tuning()).0,
                settings: watch::channel(Arc::new(s)).0,
                ledger: Arc::new(Ledger::default()),
                viewers: Vec::new(),
                next_viewer: 1,
            }
        });
        Attached {
            settings: e.settings.subscribe(),
            tuning: e.tuning.subscribe(),
            ledger: e.ledger.clone(),
        }
    }

    /// The resize ledger of `c`.
    pub fn ledger(&self, c: &Computer) -> Arc<Ledger> {
        self.attach(c).ledger
    }

    /// Tells every open stream of `c` its settings changed: the settings channel, the tuning
    /// the RFB layer follows, and the view of each viewer that has not chosen one of its own.
    pub fn publish(&self, c: &Computer) {
        let s = c.settings();
        let mut m = self.map.lock().unwrap_or_else(|p| p.into_inner());
        let Some(e) = m.get_mut(c.id().as_str()) else {
            return; // no stream has ever looked: the next one reads the Computer
        };
        e.tuning.send_replace(s.tuning());
        let view = s.default_view();
        for v in e.viewers.iter_mut().filter(|v| v.own.is_none()) {
            v.tx.send_replace(view);
        }
        e.settings.send_replace(Arc::new(s));
    }

    /// Forgets a Computer that was deleted.
    pub fn forget(&self, id: &str) {
        self.map
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(id);
    }

    /// How many Computers have live state.
    pub fn tracked(&self) -> usize {
        self.map.lock().unwrap_or_else(|p| p.into_inner()).len()
    }
}

// ---- responses --------------------------------------------------------------------------------

pub(crate) fn respond(status: StatusCode, body: &Value) -> Response {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let mut r = Response::new(Body::from(bytes));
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
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    r
}

/// The HTTP form of a refused settings change.
pub(crate) fn settings_error(e: &SettingsError) -> Response {
    let status = match e.code {
        SettingsCode::BadType
        | SettingsCode::UnknownField
        | SettingsCode::OutOfRange
        | SettingsCode::Inconsistent => StatusCode::BAD_REQUEST,
        SettingsCode::Forbidden => StatusCode::FORBIDDEN,
        SettingsCode::Immutable
        | SettingsCode::Loosens
        | SettingsCode::SizeLocked
        | SettingsCode::Unsupported => StatusCode::CONFLICT,
        SettingsCode::RateLimited => StatusCode::TOO_MANY_REQUESTS,
        SettingsCode::ApplyFailed => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let mut r = respond(
        status,
        &json!({ "error": e.code.as_str(), "field": e.field, "detail": e.detail }),
    );
    if e.code == SettingsCode::RateLimited {
        r.headers_mut()
            .insert(header::RETRY_AFTER, header::HeaderValue::from_static("2"));
    }
    r
}

fn computer_error(state: &AppState, e: &ComputerError) -> Response {
    match e {
        ComputerError::Closed => err(StatusCode::GONE, "closed"),
        ComputerError::Token(_) | ComputerError::WrongScope => unauthorized(state),
        ComputerError::Audit(_) => err(StatusCode::SERVICE_UNAVAILABLE, "audit_unavailable"),
        _ => err(StatusCode::INTERNAL_SERVER_ERROR, "backend_error"),
    }
}

pub(crate) fn apply_error(state: &AppState, e: &ApplyError) -> Response {
    match e {
        ApplyError::Settings(s) => settings_error(s),
        ApplyError::Computer(c) => computer_error(state, c),
    }
}

/// One bearer credential, checked against this Computer for one of `scopes`.
pub(crate) fn authenticate(
    state: &AppState,
    c: &Computer,
    headers: &HeaderMap,
    scopes: &[Scope],
) -> Result<Verified, Response> {
    let mut all = headers.get_all(header::AUTHORIZATION).iter();
    let token = match (all.next(), all.next()) {
        (Some(first), None) => first
            .to_str()
            .ok()
            .and_then(|v| v.strip_prefix("Bearer "))
            .filter(|t| t.len() <= computer_session::MAX_TOKEN_LEN),
        _ => None,
    };
    let token = token.ok_or_else(|| unauthorized(state))?;
    c.authenticate(token, scopes)
        .map_err(|_| unauthorized(state))
}

/// A JSON object body of at most `max_body_bytes`, read within the body timeout.
pub(crate) async fn json_body(state: &AppState, body: Body) -> Result<Value, Response> {
    let limit = state.cfg.max_body_bytes;
    let timeout = Duration::from_millis(state.cfg.body_read_timeout_ms);
    let bytes: Bytes = match tokio::time::timeout(timeout, axum::body::to_bytes(body, limit)).await
    {
        Ok(Ok(b)) => b,
        Ok(Err(_)) => return Err(err(StatusCode::PAYLOAD_TOO_LARGE, "body_too_large")),
        Err(_) => return Err(err(StatusCode::REQUEST_TIMEOUT, "body_timeout")),
    };
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| err(StatusCode::BAD_REQUEST, "bad_json"))?;
    if !value.is_object() {
        return Err(err(StatusCode::BAD_REQUEST, "bad_json"));
    }
    Ok(value)
}

// ---- handlers ---------------------------------------------------------------------------------

fn settings_body(c: &Computer, s: &ComputerSettings, state: &AppState) -> Value {
    let _ = state;
    json!({
        "settings": s.to_json(),
        "generation": c.settings_generation(),
        "capabilities": { "display": c.can_change_display() },
        "presets": PRESETS.iter().map(|p| json!({"name": p.name, "width": p.width, "height": p.height})).collect::<Vec<_>>(),
    })
}

/// `GET /v1/computers/{id}/settings`.
pub async fn get_settings(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let ctx: Ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let v = match authenticate(
        &state,
        &c,
        &headers,
        &[Scope::View, Scope::Control, Scope::Operator, Scope::Agent],
    ) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match c.read_settings(&v) {
        Ok(s) => respond(StatusCode::OK, &settings_body(&c, &s, &state)),
        Err(e) => computer_error(&state, &e),
    }
}

/// `PATCH /v1/computers/{id}/settings`.
pub async fn patch_settings(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let ctx: Ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    // Who may ask at all. What each may change is decided per field, and a refusal is audited.
    let v = match authenticate(&state, &c, &headers, &[Scope::Control, Scope::Operator]) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let body = match json_body(&state, req.into_body()).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let patch = match SettingsPatch::from_json(&body) {
        Ok(p) => p,
        Err(e) => return settings_error(&e),
    };
    let c2 = c.clone();
    let applied = tokio::task::spawn_blocking(move || c2.apply_settings(&v, &patch)).await;
    let out = match applied {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => return apply_error(&state, &e),
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "apply_failed"),
    };
    if !out.plan.is_noop() {
        if out.plan.changes_geometry() {
            state.live.ledger(&c).bump(None);
        }
        state.live.publish(&c);
    }
    let mut body = settings_body(&c, &out.plan.next, &state);
    body["changes"] = out.plan.changes_json();
    body["generation"] = json!(out.generation);
    respond(StatusCode::OK, &body)
}

/// `GET /v1/settings/schema`.
pub async fn schema(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = prelude(&state, peer, &headers, false) {
        return r;
    }
    let defaults = ComputerSettings::default();
    let fields: Vec<Value> = Field::ALL
        .iter()
        .map(|f| {
            let i = f.info();
            json!({
                "name": i.name,
                "default": defaults.get(*f).to_json(),
                "range": i.range.map(|(lo, hi)| json!({"min": lo, "max": hi})),
                "create_only": i.create_only,
                "min_scope": i.min_scope,
                "effect": i.effect.as_str(),
                "hardening": i.hardening,
                "adjustable_key": i.adjustable_key.map(|k| k.as_str()),
            })
        })
        .collect();
    respond(
        StatusCode::OK,
        &json!({
            "fields": fields,
            "presets": PRESETS.iter().map(|p| json!({"name": p.name, "width": p.width, "height": p.height})).collect::<Vec<_>>(),
            "adjustable": computer_session::AdjKey::ALL.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
        }),
    )
}

// ---- creation ---------------------------------------------------------------------------------

/// The settings a new Computer starts with: what the gateway's own configuration says, then the
/// operator's `computer_defaults`, then the caller's `settings` (highest wins).
pub fn spec_settings(
    cfg: &GatewayConfig,
    requested: Option<&Value>,
) -> Result<SettingsPatch, SettingsError> {
    let clamp = |f: Field, n: u64| -> Val {
        let (lo, hi) = f.info().range.unwrap_or((n, n));
        Val::U(n.clamp(lo, hi))
    };
    let mut p = SettingsPatch::default()
        .with(
            Field::StreamMaxFps,
            clamp(Field::StreamMaxFps, u64::from(cfg.max_fps)),
        )
        .with(
            Field::StreamPingIntervalMs,
            clamp(Field::StreamPingIntervalMs, cfg.ping_interval_ms),
        )
        .with(
            Field::StreamIdleTimeoutMs,
            clamp(Field::StreamIdleTimeoutMs, cfg.stream_idle_timeout_ms),
        )
        .with(
            Field::InputRatePerSecond,
            clamp(Field::InputRatePerSecond, cfg.rate_input.per_second as u64),
        )
        .with(
            Field::InputRateBurst,
            clamp(Field::InputRateBurst, cfg.rate_input.burst as u64),
        )
        .with(
            Field::LimitsMaxStreams,
            clamp(Field::LimitsMaxStreams, cfg.max_streams_per_computer as u64),
        );
    for layer in [cfg.computer_defaults.as_ref(), requested]
        .into_iter()
        .flatten()
    {
        let q = SettingsPatch::from_json(layer)?;
        p.set.extend(q.set);
        if q.adjustable.is_some() {
            p.adjustable = q.adjustable;
        }
    }
    Ok(p)
}

fn parse_mode(v: &Value, field: &str) -> Result<EnforceMode, SettingsError> {
    match v.as_str() {
        Some("off") => Ok(EnforceMode::Off),
        Some("best_effort") => Ok(EnforceMode::BestEffort),
        Some("required") => Ok(EnforceMode::Required),
        Some(_) => Err(SettingsError {
            field: field.into(),
            code: SettingsCode::OutOfRange,
            detail: "off, best_effort or required".into(),
        }),
        None => Err(SettingsError {
            field: field.into(),
            code: SettingsCode::BadType,
            detail: "a mode name".into(),
        }),
    }
}

fn rank(m: EnforceMode) -> u8 {
    match m {
        EnforceMode::Off => 0,
        EnforceMode::BestEffort => 1,
        EnforceMode::Required => 2,
    }
}

/// Applies the create-time `hardening` request to `h`: `landlock`, `seccomp`, `seccomp_profile`
/// and `cgroup` modes. A caller may ask for more than the gateway's floor (the configured
/// `landlock` mode; `best_effort` for the others) and never for less.
pub fn hardening_request(
    cfg: &GatewayConfig,
    requested: Option<&Value>,
    h: &mut Hardening,
) -> Result<(), SettingsError> {
    let Some(v) = requested else {
        return Ok(());
    };
    let Value::Object(o) = v else {
        return Err(SettingsError {
            field: "hardening".into(),
            code: SettingsCode::BadType,
            detail: "an object".into(),
        });
    };
    let weaker = |field: &str| SettingsError {
        field: field.into(),
        code: SettingsCode::Loosens,
        detail: "weaker than the gateway's policy".into(),
    };
    for (k, val) in o {
        let field = format!("hardening.{k}");
        match k.as_str() {
            "landlock" => {
                let m = parse_mode(val, &field)?;
                let floor = match cfg.landlock.as_str() {
                    "off" => EnforceMode::Off,
                    "required" => EnforceMode::Required,
                    _ => EnforceMode::BestEffort,
                };
                if rank(m) < rank(floor) {
                    return Err(weaker(&field));
                }
                h.landlock = match m {
                    EnforceMode::Off => computer_session::LandlockMode::Off,
                    EnforceMode::BestEffort => computer_session::LandlockMode::BestEffort,
                    EnforceMode::Required => computer_session::LandlockMode::Required,
                };
            }
            "seccomp" => {
                let m = parse_mode(val, &field)?;
                if rank(m) < rank(h.seccomp.mode) {
                    return Err(weaker(&field));
                }
                h.seccomp.mode = m;
            }
            "seccomp_profile" => match val.as_str() {
                Some("desktop") => {}
                Some("strict") => h.seccomp.profile = SeccompProfile::Strict,
                _ => {
                    return Err(SettingsError {
                        field,
                        code: SettingsCode::OutOfRange,
                        detail: "desktop or strict".into(),
                    })
                }
            },
            "cgroup" => {
                let m = parse_mode(val, &field)?;
                if rank(m) < rank(h.cgroup.mode) {
                    return Err(weaker(&field));
                }
                h.cgroup.mode = m;
            }
            _ => {
                return Err(SettingsError {
                    field,
                    code: SettingsCode::UnknownField,
                    detail: "no such setting".into(),
                })
            }
        }
    }
    Ok(())
}
