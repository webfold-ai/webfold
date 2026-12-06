//! The `Computer` handle: one desktop, one arbiter, one injector, one token store, one audit trail,
//! behind a single lock.
//!
//! **One lock is the design.** Deciding that an actor may inject, and injecting, happen while the
//! same mutex is held, and so does every takeover transition. A takeover therefore cannot land
//! between an agent's authorisation and its keystroke: the keystroke is either fully before the
//! transition or refused after it. The fencing epoch protects the other case (an action issued
//! before a takeover that reaches the lock after it).

use crate::backend::{HardeningReport, Instance, WorkloadId, WorkloadSpec, WorkloadStatus};
use crate::capability::{MintedToken, Scope, TokenError, TokenStore, Verified};
use crate::clock::Clock;
use crate::enforcement::EnforcementReport;
use crate::ids::{ComputerId, TenantId};
use crate::lane::{lane_lock, pack_size, unpack_size, Lane, RfbTouchAdapter, SharedLane};
use computer_display::{FrameSource, InputSink, SinkError};
use computer_mobile::{DeviceCtl, DeviceKind, UiTreeSource};
use computer_takeover::{
    Actor, AnchorSummary, AuditHook, Config as TakeoverConfig, Digest, Epoch, Event, Flush, Grant,
    HookError, Principal, Refusal, State, Takeover,
};
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

#[path = "computer_ops.rs"]
mod ops;
pub use ops::{GuardReport, RevokedAll};

#[path = "computer_touch.rs"]
mod touch;
pub use touch::{AgentTouch, DeviceOpError, TouchError};
#[path = "computer_settings.rs"]
mod settings_ops;
pub use settings_ops::{ApplyError, SettingsOutcome};

/// Most live tokens per Computer.
const MAX_LIVE_TOKENS: usize = 64;
/// Longest token lifetime.
const MAX_TOKEN_TTL: Duration = Duration::from_secs(4 * 3600);
/// Reduces untrusted text naming an actor to a bounded, log-safe string.
fn audit_actor(text: &str) -> String {
    let mut out: String = text
        .chars()
        .take(96)
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | ':' | '@' | '/' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        out.push_str("unknown");
    }
    out
}

/// Audit events kept before transitions fail closed (see `computer-takeover`).
const MAX_AUDIT_EVENTS: usize = 100_000;

/// Why an operation on a Computer failed.
#[derive(Debug)]
pub enum ComputerError {
    /// The audit trail could not be made durable (at creation: the Computer was not started).
    Audit(String),
    /// The token was refused.
    Token(TokenError),
    /// The arbiter refused.
    Refused(Refusal),
    /// The token's scope does not allow this.
    WrongScope,
    /// The Computer is closed.
    Closed,
    /// The backend failed.
    Backend(String),
}

impl fmt::Display for ComputerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ComputerError::Audit(m) => write!(f, "audit: {m}"),
            ComputerError::Token(e) => write!(f, "token: {e}"),
            ComputerError::Refused(r) => write!(f, "refused: {r}"),
            ComputerError::WrongScope => f.write_str("the token's scope does not allow this"),
            ComputerError::Closed => f.write_str("the Computer is closed"),
            ComputerError::Backend(m) => write!(f, "backend: {m}"),
        }
    }
}

impl std::error::Error for ComputerError {}

impl From<Refusal> for ComputerError {
    fn from(r: Refusal) -> Self {
        ComputerError::Refused(r)
    }
}

impl From<TokenError> for ComputerError {
    fn from(e: TokenError) -> Self {
        ComputerError::Token(e)
    }
}

/// Why an input event did not reach the desktop.
#[derive(Debug, PartialEq, Eq)]
pub enum InputError {
    /// The token's scope is view-only (or operator): the event was dropped and logged.
    ViewOnly,
    /// The arbiter refused (not the holder, wrong epoch, ...).
    Refused(Refusal),
    /// The token is no longer valid.
    Token(TokenError),
    /// The Computer is closed.
    Closed,
    /// The injector itself refused or failed.
    Sink(SinkError),
}

/// Counters, all monotonically increasing.
#[derive(Debug, Default)]
pub struct Metrics {
    /// Human input events injected.
    pub human_input_accepted: AtomicU64,
    /// Human input events the arbiter refused.
    pub human_input_refused: AtomicU64,
    /// Input events dropped because the token was view-only.
    pub view_input_dropped: AtomicU64,
    /// Agent actions authorised.
    pub agent_accepted: AtomicU64,
    /// Agent actions refused.
    pub agent_refused: AtomicU64,
    /// Settings changes applied.
    pub settings_applied: AtomicU64,
    /// Settings changes refused.
    pub settings_refused: AtomicU64,
    /// Screen resizes refused because they came too fast.
    pub resizes_rate_limited: AtomicU64,
}

/// A snapshot for status endpoints.
#[derive(Clone, Debug)]
pub struct Status {
    /// Computer id.
    pub id: String,
    /// Arbitration state.
    pub state: State,
    /// Current fencing epoch.
    pub epoch: Epoch,
    /// Token id of the human holder, if any.
    pub holder: Option<String>,
    /// Why it closed, once closed.
    pub closed: Option<String>,
    /// Screen size.
    pub size: (u16, u16),
    /// Milliseconds until `max_lifetime` closes it.
    pub remaining_ms: u64,
    /// Workloads.
    pub workloads: Vec<WorkloadStatus>,
    /// Hardening in force.
    pub hardening: HardeningReport,
    /// What is enforced and what is not, with stable codes (Landlock rights, seccomp, cgroups).
    pub enforcement: EnforcementReport,
    /// Audit events recorded so far.
    pub audit_events: u64,
    /// Durability of the audit trail.
    pub audit: AuditStatus,
    /// Process ids of the desktop and workloads.
    pub pids: Vec<u32>,
    /// What kind of device this is.
    pub kind: DeviceKind,
    /// The device preset, for a mobile Computer.
    pub profile: Option<String>,
    /// The device is itself a VM guest (see [`Instance::vm_guest`]).
    pub vm_guest: bool,
}

/// The audit trail plus what is needed to verify it.
#[derive(Clone, Debug)]
pub struct AuditExport {
    /// The chain context (the Computer id).
    pub context: String,
    /// Every event, oldest first: those already durable, then those not yet flushed.
    pub events: Vec<Event>,
    /// Digest of the newest event: anchor it where the writer cannot rewrite it.
    pub head: Digest,
    /// The newest published anchor, if the audit is durable.
    pub anchor: Option<AnchorSummary>,
    /// Whether the audit is made durable at all.
    pub durable: bool,
}

/// How the audit trail is faring.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditStatus {
    /// Whether a durable, anchored audit is attached.
    pub durable: bool,
    /// The last persistence failure, while it lasts.
    pub degraded: Option<String>,
    /// Events held in memory that are not durable yet.
    pub unflushed_events: usize,
    /// The newest published anchor.
    pub anchor: Option<AnchorSummary>,
}

struct Core {
    /// The settings in force (display, viewport, stream, input, limits).
    settings: crate::settings::ComputerSettings,
    /// Changes the screen without the Computer's lock, when the backend can.
    display: Option<Arc<dyn crate::backend::DisplayControl>>,
    machine: Takeover,
    instance: Box<dyn Instance>,
    human_input: Box<dyn InputSink>,
    human_holding: bool,
    tokens: TokenStore,
    grants: HashMap<String, Epoch>,
    last_activity_ms: u64,
    closed: Option<String>,
    audit: Option<Box<dyn AuditHook>>,
    audit_degraded: Option<String>,
    /// The touch lane of a mobile Computer (`None` for a desktop).
    touch: Option<SharedLane>,
    /// The control plane of a mobile Computer.
    device: Option<Arc<dyn DeviceCtl>>,
    /// The UI-tree reader of a mobile Computer.
    tree: Option<Arc<dyn UiTreeSource>>,
}

/// An injection running longer than this means the display is wedged (stopped or stuck): the tick
/// closes the Computer, which kills the display and so releases the injector.
const WEDGE_MS: u64 = 2_000;

struct Shared {
    /// Set once closed; readable without the lock so lookups never queue behind an injector.
    closed_flag: std::sync::atomic::AtomicBool,
    /// Clock time (+1) at which the current injection started, or 0 when none is running.
    injecting_since: AtomicU64,
    terminator: crate::backend::Terminator,
    id: ComputerId,
    tenant: TenantId,
    clock: Arc<dyn Clock>,
    created_ms: u64,
    max_lifetime_ms: AtomicU64,
    idle_timeout_ms: AtomicU64,
    /// Counts applied settings changes.
    settings_gen: AtomicU64,
    /// One settings change at a time (the display is changed outside the Computer's lock).
    settings_gate: Mutex<()>,
    /// Limits how often the screen geometry may change.
    resize_bucket: Mutex<settings_ops::ResizeBucket>,
    /// The live screen size, `width << 16 | height`. A rotation or a settings change moves it;
    /// the touch lane reads it to convert coordinates.
    size: Arc<AtomicU32>,
    kind: DeviceKind,
    profile: Option<String>,
    core: Mutex<Core>,
    metrics: Metrics,
}

fn lock(m: &Mutex<Core>) -> MutexGuard<'_, Core> {
    // A poisoned lock means a panic elsewhere while holding it; the state is still the best we
    // have and closing/refusing paths must keep working.
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Core {
    /// Makes the audit trail durable (and anchored, when the policy says so). Never blocks input
    /// on a retry: a failure leaves the events in memory for the next flush.
    fn flush_audit(&mut self, why: Flush) -> Result<(), HookError> {
        let Some(h) = self.audit.as_mut() else {
            return Ok(());
        };
        match h.flush(&mut self.machine, why) {
            Ok(()) => {
                self.audit_degraded = None;
                Ok(())
            }
            Err(e) => {
                self.audit_degraded = Some(e.to_string());
                Err(e)
            }
        }
    }

    /// After anything that may have moved the arbiter: if the human no longer holds control,
    /// everything they had pressed is released.
    fn sync_human(&mut self) {
        if self.human_holding && self.machine.state() != State::HumanControl {
            self.human_input.release_all();
            self.human_holding = false;
        }
        self.sync_touch();
    }

    /// After anything that may have moved the arbiter: a touch gesture that began under an older
    /// epoch is cancelled on the device at once, whoever held it.
    fn sync_touch(&mut self) {
        let epoch = self.machine.epoch();
        if let Some(l) = &self.touch {
            lane_lock(l).cancel_if_stale(epoch);
        }
    }

    /// Cancels every touch that is down and releases every key (close, drop).
    fn release_touch(&mut self) {
        if let Some(l) = &self.touch {
            lane_lock(l).cancel_all();
        }
    }
}

/// A running sandbox Computer. Cheap to clone; the last clone dropping destroys the desktop.
#[derive(Clone)]
pub struct Computer {
    shared: Arc<Shared>,
}

impl fmt::Debug for Computer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Computer")
            .field("id", &self.shared.id)
            .field("tenant", &self.shared.tenant)
            .finish()
    }
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

impl Computer {
    /// Wraps a created instance. Used by the manager.
    pub(crate) fn start(
        id: ComputerId,
        tenant: TenantId,
        instance: Box<dyn Instance>,
        spec: &crate::backend::ComputerSpec,
        clock: Arc<dyn Clock>,
        audit: Option<Box<dyn AuditHook>>,
    ) -> Result<Computer, ComputerError> {
        let now = clock.now_ms();
        let mut settings = crate::settings::ComputerSettings::for_spec(spec)
            .map_err(|e| ComputerError::Backend(format!("settings: {e}")))?;
        let lim = &settings.limits;
        let machine = Takeover::new(
            id.as_str(),
            TakeoverConfig {
                idle_timeout_ms: settings_ops::exact_ms(
                    spec.takeover_idle_timeout,
                    lim.takeover_idle_timeout_secs,
                ),
                max_takeover_ms: settings_ops::exact_ms(spec.max_takeover, lim.max_takeover_secs),
                max_undrained_events: MAX_AUDIT_EVENTS,
            },
            now,
        )?;
        if spec.kind.is_mobile() {
            // The device's own size is the truth for a phone; the spec's width and height are not.
            let (w, h) = instance.size();
            settings.display.width = w;
            settings.display.height = h;
        }
        let live_size = Arc::new(AtomicU32::new(pack_size(
            settings.display.width,
            settings.display.height,
        )));
        let terminator = instance.terminator();
        // A touch device routes all input through its fenced lane; a desktop has an input sink.
        let touch_sink = instance
            .touch_sink()
            .map_err(|e| ComputerError::Backend(e.to_string()))?;
        let (human_input, touch): (Box<dyn InputSink>, Option<SharedLane>) = match touch_sink {
            Some(sink) => {
                let lane: SharedLane = Arc::new(Mutex::new(Lane::new(sink, live_size.clone())));
                (Box::new(RfbTouchAdapter { lane: lane.clone() }), Some(lane))
            }
            None => (
                instance
                    .input_sink()
                    .map_err(|e| ComputerError::Backend(e.to_string()))?,
                None,
            ),
        };
        let device = instance.device_ctl();
        let tree = instance.perception();
        let max_lifetime_ms = settings_ops::exact_ms(spec.max_lifetime, lim.max_lifetime_secs);
        let idle_timeout_ms = settings_ops::exact_ms(spec.idle_timeout, lim.idle_timeout_secs);
        let display = instance.display_control();
        let resize_bucket = settings_ops::ResizeBucket::new(&settings, now);
        let mut core = Core {
            settings,
            display,
            machine,
            instance,
            human_input,
            human_holding: false,
            tokens: TokenStore::new(MAX_LIVE_TOKENS, ms(MAX_TOKEN_TTL)),
            grants: HashMap::new(),
            last_activity_ms: now,
            closed: None,
            audit,
            audit_degraded: None,
            touch,
            device,
            tree,
        };
        // The record of a Computer's existence is durable (and anchored) before anyone can use it.
        if let Err(e) = core.flush_audit(Flush::Transition) {
            // Nothing was handed out yet: tear the desktop down again rather than leak it.
            core.instance.destroy();
            return Err(ComputerError::Audit(e.to_string()));
        }
        Ok(Computer {
            shared: Arc::new(Shared {
                closed_flag: std::sync::atomic::AtomicBool::new(false),
                injecting_since: AtomicU64::new(0),
                terminator,
                id,
                tenant,
                clock,
                created_ms: now,
                max_lifetime_ms: AtomicU64::new(max_lifetime_ms),
                idle_timeout_ms: AtomicU64::new(idle_timeout_ms),
                settings_gen: AtomicU64::new(0),
                settings_gate: Mutex::new(()),
                resize_bucket: Mutex::new(resize_bucket),
                size: live_size,
                kind: spec.kind,
                profile: spec.profile.clone(),
                core: Mutex::new(core),
                metrics: Metrics::default(),
            }),
        })
    }

    /// The Computer id.
    pub fn id(&self) -> &ComputerId {
        &self.shared.id
    }

    /// The tenant it belongs to.
    pub fn tenant(&self) -> &TenantId {
        &self.shared.tenant
    }

    /// Screen size now (a rotation changes it).
    pub fn size(&self) -> (u16, u16) {
        unpack_size(self.shared.size.load(Ordering::Acquire))
    }

    /// What kind of device this is.
    pub fn kind(&self) -> DeviceKind {
        self.shared.kind
    }

    /// The device preset, for a mobile Computer.
    pub fn profile(&self) -> Option<&str> {
        self.shared.profile.as_deref()
    }

    /// Counters.
    pub fn metrics(&self) -> &Metrics {
        &self.shared.metrics
    }

    fn now(&self) -> u64 {
        self.shared.clock.now_ms()
    }

    /// Mints a capability token for this Computer. Audited like every mint, with the actor
    /// `internal` (use [`Computer::mint_token_as`] to name who asked).
    pub fn mint_token(&self, scope: Scope, ttl: Duration) -> Result<MintedToken, ComputerError> {
        self.mint_token_as("internal", scope, ttl)
    }

    /// Mints a capability token for this Computer on behalf of `minter` (who asked: the tenant,
    /// and the user the platform proxy vouched for). **Every mint is an audit event**: who, which
    /// token id, scope and lifetime, for this Computer (the chain's context). The event never
    /// contains the token or its hash, and it is made durable (flushed) before the token is
    /// returned, so a token cannot exist whose minting is not in the record.
    ///
    /// `minter` is untrusted text: it is reduced to 1..=96 characters of `[A-Za-z0-9._:@/-]`
    /// (anything else becomes `_`), so it cannot forge another field of the log line.
    pub fn mint_token_as(
        &self,
        minter: &str,
        scope: Scope,
        ttl: Duration,
    ) -> Result<MintedToken, ComputerError> {
        let mut c = lock(&self.shared.core);
        if c.closed.is_some() {
            return Err(ComputerError::Closed);
        }
        let now = self.now();
        let t = c
            .tokens
            .mint(&self.shared.id, &self.shared.tenant, scope, ms(ttl), now)?;
        c.machine.record_token_minted(
            now,
            &audit_actor(minter),
            &format!(
                "token={} scope={} ttl_secs={}",
                t.id,
                scope.as_str(),
                ttl.as_secs()
            ),
        );
        if let Err(e) = c.flush_audit(Flush::Transition) {
            // The mint is not in the durable record, so the token must not exist: withdraw it
            // (the withdrawal is itself recorded) and refuse. Fail closed, like creation.
            let _ = c.tokens.revoke_outcome(&t.id, now);
            c.machine.record_token_revoked(
                now,
                "system",
                &format!("token={} withdrawn=audit_not_durable", t.id),
            );
            return Err(ComputerError::Audit(e.to_string()));
        }
        Ok(t)
    }

    /// Verifies a presented token against this Computer and its tenant, and requires one of
    /// `scopes`. Counts as activity.
    pub fn authenticate(
        &self,
        presented: &str,
        scopes: &[Scope],
    ) -> Result<Verified, ComputerError> {
        let mut c = lock(&self.shared.core);
        if c.closed.is_some() {
            return Err(ComputerError::Closed);
        }
        let now = self.now();
        let v = c
            .tokens
            .verify(presented, &self.shared.id, &self.shared.tenant, now)?;
        if !scopes.contains(&v.scope) {
            return Err(ComputerError::WrongScope);
        }
        c.last_activity_ms = now;
        Ok(v)
    }

    /// Re-checks an already authenticated token (expiry, revocation, closure). Streams call this
    /// about once a second so a revoked or expired token drops an open connection quickly.
    pub fn revalidate(&self, token: &Verified) -> Result<(), ComputerError> {
        let c = lock(&self.shared.core);
        if c.closed.is_some() {
            return Err(ComputerError::Closed);
        }
        Ok(c.tokens.check_live(&token.id, self.now())?)
    }

    /// Revokes one token by id. If it belongs to the current holder, control is handed back at once.
    pub fn revoke_token(&self, id: &str) -> bool {
        let mut c = lock(&self.shared.core);
        let now = self.now();
        let outcome = c.tokens.revoke_outcome(id, now);
        if outcome == crate::capability::RevokeOutcome::Revoked {
            c.machine
                .record_token_revoked(now, "system", &format!("token={id}"));
        }
        self.release_dead_holder(&mut c);
        let _ = c.flush_audit(Flush::Transition);
        outcome != crate::capability::RevokeOutcome::Unknown
    }

    /// If the human who holds control no longer has a live token, take control away from them.
    fn release_dead_holder(&self, c: &mut Core) {
        let now = self.now();
        let dead = c
            .machine
            .holder()
            .map(|h| h.as_str().to_string())
            .filter(|id| c.tokens.check_live(id, now).is_err());
        if let Some(id) = dead {
            if let Ok(who) = Principal::new(id) {
                let _ = c.machine.release(now, &who);
            }
            c.sync_human();
        }
    }

    /// A human takes control. Requires a `control` token.
    pub fn takeover(&self, token: &Verified, reason: &str) -> Result<Grant, ComputerError> {
        if token.scope != Scope::Control {
            return Err(ComputerError::WrongScope);
        }
        let mut c = lock(&self.shared.core);
        self.live(&c, token)?;
        let who = Principal::new(token.id.clone())?;
        let now = self.now();
        // Apply timeouts first, so a previous holder who timed out has their keys released before
        // the new holder is granted control of the shared injector.
        c.machine.tick(now);
        c.sync_human();
        let grant = c.machine.request_takeover(now, &who, reason);
        // The agent's gesture, if any, ends with the agent's grant.
        c.sync_touch();
        let _ = c.flush_audit(Flush::Transition);
        let grant = grant?;
        c.grants.insert(token.id.clone(), grant.epoch);
        c.human_holding = true;
        c.last_activity_ms = now;
        Ok(grant)
    }

    /// The holder hands control back. Requires a `control` token.
    pub fn handback(&self, token: &Verified) -> Result<(), ComputerError> {
        if token.scope != Scope::Control {
            return Err(ComputerError::WrongScope);
        }
        let mut c = lock(&self.shared.core);
        self.live(&c, token)?;
        let who = Principal::new(token.id.clone())?;
        let r = c.machine.release(self.now(), &who);
        c.sync_human();
        let _ = c.flush_audit(Flush::Transition);
        Ok(r?)
    }

    /// An operator removes the human holder.
    pub fn force_revoke(&self, token: &Verified, reason: &str) -> Result<(), ComputerError> {
        self.operator(token, |m, now, who| m.force_revoke(now, who, reason))
    }

    /// An operator freezes the Computer.
    pub fn suspend(&self, token: &Verified, reason: &str) -> Result<(), ComputerError> {
        self.operator(token, |m, now, who| m.suspend(now, who, reason))
    }

    /// An operator lifts a suspension.
    pub fn unsuspend(&self, token: &Verified, reason: &str) -> Result<(), ComputerError> {
        self.operator(token, |m, now, who| m.unsuspend(now, who, reason))
    }

    fn operator(
        &self,
        token: &Verified,
        f: impl FnOnce(&mut Takeover, u64, &Principal) -> Result<(), Refusal>,
    ) -> Result<(), ComputerError> {
        if token.scope != Scope::Operator {
            return Err(ComputerError::WrongScope);
        }
        let mut c = lock(&self.shared.core);
        self.live(&c, token)?;
        let who = Principal::new(token.id.clone())?;
        let now = self.now();
        let r = f(&mut c.machine, now, &who);
        c.sync_human();
        let _ = c.flush_audit(Flush::Transition);
        Ok(r?)
    }

    fn live(&self, c: &Core, token: &Verified) -> Result<(), ComputerError> {
        if c.closed.is_some() {
            return Err(ComputerError::Closed);
        }
        Ok(c.tokens.check_live(&token.id, self.now())?)
    }

    /// Injects human input through `f` if (and only if) the token's holder currently has control.
    ///
    /// The scope check, token re-check, arbiter decision, and the injection all happen under the
    /// one lock. A `view` token's input is dropped and recorded.
    pub fn human_input(
        &self,
        token: &Verified,
        f: impl FnOnce(&mut dyn InputSink) -> Result<(), SinkError>,
    ) -> Result<(), InputError> {
        let mut c = lock(&self.shared.core);
        if c.closed.is_some() {
            return Err(InputError::Closed);
        }
        let now = self.now();
        if let Err(e) = c.tokens.check_live(&token.id, now) {
            self.release_dead_holder(&mut c);
            let _ = c.flush_audit(Flush::Transition);
            return Err(InputError::Token(e));
        }
        if token.scope != Scope::Control {
            c.machine
                .record_refusal(now, &format!("viewer:{}", token.id), "view_only");
            self.shared
                .metrics
                .view_input_dropped
                .fetch_add(1, Ordering::Relaxed);
            return Err(InputError::ViewOnly);
        }
        let Ok(who) = Principal::new(token.id.clone()) else {
            return Err(InputError::Token(TokenError::Malformed));
        };
        let epoch = c.grants.get(&token.id).copied().unwrap_or(0);
        let verdict = c.machine.authorize_input(now, &Actor::Human(who), epoch);
        c.sync_human();
        if let Err(r) = verdict {
            self.shared
                .metrics
                .human_input_refused
                .fetch_add(1, Ordering::Relaxed);
            return Err(InputError::Refused(r));
        }
        c.last_activity_ms = now;
        // A touch device's adapter injects under the verdict just decided.
        if let Some(l) = &c.touch {
            lane_lock(l).set_ctx(Some((
                computer_takeover::input::Holder::Human(touch::holder_key(&token.id)),
                computer_takeover::input::Verdict::Permit {
                    epoch: c.machine.epoch(),
                },
            )));
        }
        self.shared.injecting_since.store(now + 1, Ordering::SeqCst);
        let r = f(c.human_input.as_mut());
        self.shared.injecting_since.store(0, Ordering::SeqCst);
        if let Some(l) = &c.touch {
            lane_lock(l).set_ctx(None);
        }
        match r {
            Ok(()) => {
                self.shared
                    .metrics
                    .human_input_accepted
                    .fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
            Err(e) => Err(InputError::Sink(e)),
        }
    }

    /// A handle for the agent side. It starts with the current agent grant.
    pub fn agent_handle(&self) -> Result<AgentHandle, ComputerError> {
        let h = AgentHandle {
            shared: self.shared.clone(),
            epoch: Arc::new(AtomicU64::new(0)),
        };
        h.resume()?;
        Ok(h)
    }

    /// A new frame source for a viewer.
    pub fn frame_source(&self) -> Result<Box<dyn FrameSource>, ComputerError> {
        let c = lock(&self.shared.core);
        if c.closed.is_some() {
            return Err(ComputerError::Closed);
        }
        c.instance
            .frame_source()
            .map_err(|e| ComputerError::Backend(e.to_string()))
    }

    /// The X11 address and cookie of the desktop, for wiring an in-process agent actuator
    /// (`atspi_perception::x11::X11Bridge::from_connection`). The cookie grants full control of the display:
    /// never serialise it, log it, or hand it to a viewer.
    pub fn x11_addr(&self) -> Option<computer_display::x11::DisplayAddr> {
        lock(&self.shared.core).instance.x11_addr()
    }

    /// Address of the Computer's private accessibility bus, when it has one (`ComputerSpec::a11y`).
    /// It is a path inside the Computer's private directory: never serialise it to a viewer.
    pub fn a11y_address(&self) -> Option<String> {
        lock(&self.shared.core).instance.a11y_address()
    }

    /// Starts a workload (platform-internal: the gateway only starts configured presets).
    pub fn exec(&self, spec: &WorkloadSpec) -> Result<WorkloadId, ComputerError> {
        let mut c = lock(&self.shared.core);
        if c.closed.is_some() {
            return Err(ComputerError::Closed);
        }
        c.instance
            .exec(spec)
            .map_err(|e| ComputerError::Backend(e.to_string()))
    }

    /// Kills one workload of this Computer (see [`Instance::kill_workload`]). `false` when there is
    /// no such workload or the backend cannot kill one.
    pub fn kill_workload(&self, id: WorkloadId) -> bool {
        let mut c = lock(&self.shared.core);
        c.instance.kill_workload(id)
    }

    /// The audit trail.
    pub fn audit(&self) -> AuditExport {
        let c = lock(&self.shared.core);
        let mut events = match &c.audit {
            Some(h) => h.persisted().unwrap_or_default(),
            None => Vec::new(),
        };
        events.extend_from_slice(c.machine.events());
        AuditExport {
            context: self.shared.id.as_str().to_string(),
            events,
            head: c.machine.head(),
            anchor: c.audit.as_ref().and_then(|h| h.last_anchor()),
            durable: c.audit.is_some(),
        }
    }

    /// Current status.
    pub fn status(&self) -> Status {
        let mut c = lock(&self.shared.core);
        let now = self.now();
        let age = now.saturating_sub(self.shared.created_ms);
        Status {
            id: self.shared.id.as_str().to_string(),
            state: c.machine.state(),
            epoch: c.machine.epoch(),
            holder: c.machine.holder().map(|p| p.as_str().to_string()),
            closed: c.closed.clone(),
            size: self.size(),
            remaining_ms: self
                .shared
                .max_lifetime_ms
                .load(Ordering::Relaxed)
                .saturating_sub(age),
            workloads: c.instance.workloads(),
            hardening: c.instance.hardening(),
            enforcement: c.instance.enforcement(),
            audit_events: c.machine.event_count(),
            audit: AuditStatus {
                durable: c.audit.is_some(),
                degraded: c.audit_degraded.clone(),
                unflushed_events: c.machine.events().len(),
                anchor: c.audit.as_ref().and_then(|h| h.last_anchor()),
            },
            pids: c.instance.process_ids(),
            kind: self.shared.kind,
            profile: self.shared.profile.clone(),
            vm_guest: c.instance.vm_guest(),
        }
    }

    /// What the Computer consumes, as measured by its isolation boundary (`None`: unknown, or
    /// the Computer is closed).
    pub fn usage(&self) -> Option<crate::ResourceUsage> {
        let mut c = lock(&self.shared.core);
        if c.closed.is_some() {
            return None;
        }
        c.instance.usage()
    }

    /// Applies timeouts: takeover idle/max duration, Computer idle timeout and maximum lifetime,
    /// and a dead desktop. Returns true once the Computer is closed.
    pub fn tick(&self) -> bool {
        // Never wait for a Computer whose lock is held (an injector stuck on a wedged display):
        // the next tick tries again, and `close` has its own way around the lock.
        let mut c = match self.shared.core.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                // Held by an injection that has run too long: the display is wedged.
                let since = self.shared.injecting_since.load(Ordering::SeqCst);
                if since != 0 && self.now().saturating_add(1).saturating_sub(since) > WEDGE_MS {
                    self.close("wedged_display");
                    return true;
                }
                return false;
            }
        };
        if c.closed.is_some() {
            return true;
        }
        let now = self.now();
        c.machine.tick(now);
        c.sync_human();
        self.release_dead_holder(&mut c);
        // Refusals, timeouts and anything an input path recorded become durable here at the latest;
        // a sink that has failed for longer than it tolerates closes the Computer rather than let it
        // run unaudited.
        let audit_fatal = matches!(c.flush_audit(Flush::Periodic), Err(HookError::Fatal(_)));
        let reason = if audit_fatal {
            Some("audit_unavailable")
        } else if now.saturating_sub(self.shared.created_ms)
            >= self.shared.max_lifetime_ms.load(Ordering::Relaxed)
        {
            Some("max_lifetime")
        } else if now.saturating_sub(c.last_activity_ms)
            >= self.shared.idle_timeout_ms.load(Ordering::Relaxed)
        {
            Some("idle")
        } else if !c.instance.is_alive() {
            Some(c.instance.fault().map_or("desktop_died", |f| f.reason()))
        } else {
            None
        };
        if let Some(r) = reason {
            Self::close_locked(&mut c, &self.shared.closed_flag, now, r);
            return true;
        }
        false
    }

    /// Closes the Computer: revokes every token, releases held input, kills every process and the
    /// desktop, removes its files. Idempotent.
    pub fn close(&self, reason: &str) {
        // Kill the processes first, without the lock: if another thread is blocked writing to a
        // stopped or wedged display while holding it, killing the display is what lets it go.
        (self.shared.terminator)();
        let mut c = lock(&self.shared.core);
        let now = self.now();
        Self::close_locked(&mut c, &self.shared.closed_flag, now, reason);
    }

    fn close_locked(
        c: &mut Core,
        shared_closed: &std::sync::atomic::AtomicBool,
        now: u64,
        reason: &str,
    ) {
        if c.closed.is_some() {
            return;
        }
        let _ = c.machine.close(now, reason);
        // The final sealed record: the Close event, then the sealing anchor.
        let _ = c.flush_audit(Flush::Seal);
        c.closed = Some(reason.to_string());
        shared_closed.store(true, Ordering::SeqCst);
        c.tokens.revoke_all();
        c.human_input.release_all();
        c.human_holding = false;
        c.release_touch();
        c.instance.destroy();
    }

    /// The primary pid the backend names (if any) and every pid of the Computer, for the stage-2 exit
    /// watch.
    pub(crate) fn pids(&self) -> (Option<u32>, Vec<u32>) {
        let c = lock(&self.shared.core);
        (c.instance.primary_pid(), c.instance.process_ids())
    }

    /// When the Computer was last used, on the manager's clock. `None` while its lock is busy (a
    /// caller that must not wait on a wedged display asks again next tick).
    pub(crate) fn last_activity_ms(&self) -> Option<u64> {
        match self.shared.core.try_lock() {
            Ok(c) => Some(c.last_activity_ms),
            Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner().last_activity_ms),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    /// True once closed.
    pub fn is_closed(&self) -> bool {
        self.shared.closed_flag.load(Ordering::SeqCst)
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let now = self.clock.now_ms();
        let c = self.core.get_mut().unwrap_or_else(|p| p.into_inner());
        if c.closed.is_none() {
            let _ = c.machine.close(now, "dropped");
            let _ = c.flush_audit(Flush::Seal);
            c.human_input.release_all();
            c.release_touch();
            c.instance.destroy();
        }
    }
}

/// The agent's side of the arbiter.
///
/// The agent holds a fencing epoch. Every action goes through [`AgentHandle::guarded`], which
/// authorises it with that epoch and runs it under the Computer's lock. After a takeover the epoch
/// is stale and every action is refused until the agent calls [`AgentHandle::resume`] (which it
/// should only do after re-observing the desktop, because the human changed it).
#[derive(Clone)]
pub struct AgentHandle {
    shared: Arc<Shared>,
    epoch: Arc<AtomicU64>,
}

impl fmt::Debug for AgentHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentHandle")
            .field("epoch", &self.epoch.load(Ordering::SeqCst))
            .finish()
    }
}

impl AgentHandle {
    /// The epoch this handle will present.
    pub fn epoch(&self) -> Epoch {
        self.epoch.load(Ordering::SeqCst)
    }

    /// Asks to resume control after a handback (or to learn the current grant). Refused while a
    /// human holds control.
    pub fn resume(&self) -> Result<Epoch, Refusal> {
        let mut c = lock(&self.shared.core);
        let now = self.shared.clock.now_ms();
        let g = c.machine.agent_request_resume(now);
        c.sync_human();
        let _ = c.flush_audit(Flush::Transition);
        let g = g?;
        self.epoch.store(g.epoch, Ordering::SeqCst);
        Ok(g.epoch)
    }

    /// Runs `f` (which injects the agent's input) if and only if the agent is currently authorised
    /// with its epoch. The decision and `f` happen under one lock.
    pub fn guarded<R>(&self, f: impl FnOnce() -> R) -> Result<R, Refusal> {
        self.guarded_with(self.epoch(), f)
    }

    /// Like [`AgentHandle::guarded`] with an explicit epoch (for tests and proxies that carry
    /// their own).
    pub fn guarded_with<R>(&self, epoch: Epoch, f: impl FnOnce() -> R) -> Result<R, Refusal> {
        let mut c = lock(&self.shared.core);
        let now = self.shared.clock.now_ms();
        let verdict = c.machine.authorize_input(now, &Actor::Agent, epoch);
        c.sync_human();
        match verdict {
            Ok(()) => {
                c.last_activity_ms = now;
                self.shared
                    .metrics
                    .agent_accepted
                    .fetch_add(1, Ordering::Relaxed);
                Ok(f())
            }
            Err(r) => {
                self.shared
                    .metrics
                    .agent_refused
                    .fetch_add(1, Ordering::Relaxed);
                Err(r)
            }
        }
    }
}
