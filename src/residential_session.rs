//! `residential_session` — W-2 v2 real rotation engine.
//!
//! Per-session state machine + sticky-session support + auto-rotation
//! on provider errors. Builds on the W-2 v2 stub (PR #57, the
//! `residential_proxy` module that ships the wire-format URL builder).
//! The stub is the *string*: this module is the *session*.
//!
//! The buyer-side integration is unchanged: `Provider` + `GeoTarget` +
//! `resolve()` produce the URL; the transport sees a single URL per
//! request. The *rotation* — when the buyer uses the same session for
//! a sequence of related requests, when the session rotates, when a
//! provider error triggers an auto-rotation — is the new surface.
//!
//! Why a session manager: the Steel customer story (Dedicated IPs,
//! `steel.dev/blog/dedicated-ips`) is the production case. The
//! "impossible travel" problem — a logged-in workflow that hits
//! `acme.com/login` from a US IP, then `acme.com/checkout` from a DE
//! IP — gets the buyer flagged. The fix is *sticky session*: same
//! IP for the duration of one logical task. The buyer defines what
//! "one logical task" is (a request flow, a workflow run, a TTL),
//! gets a session, and uses the same egress IP until the task ends
//! or the session expires.
//!
//! State machine per session:
//!   `Fresh`    → `Active` on first acquire (request_count = 0)
//!   `Active`   → `Acquired(session_id, url, expires_at)` on each acquire
//!   `Acquired` → `Active` on release(success=true)  (request_count++)
//!   `Acquired` → `Retired` on release(success=false) (error_count++)
//!                 OR when max_requests is reached
//!   `Retired`  → `Fresh` on rotation (a new session is created)
//!   `Retired`  → removed when the buyer no longer asks for it
//!
//! Auto-rotation: when `acquire()` is called for a `GeoTarget` that
//! has only retired sessions, a new session is created. The
//! `error_threshold` (default 3) controls when a session retires.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::residential_proxy::{resolve, GeoTarget, Provider};

/// Default per-session request count before the session auto-retires.
pub const DEFAULT_MAX_REQUESTS_PER_SESSION: u32 = 100;

/// Default per-session lifetime before the session auto-retires,
/// regardless of request count. The buyer can override per session.
pub const DEFAULT_SESSION_TTL: Duration = Duration::from_secs(30 * 60);

/// Default error count before a session is marked `Retired` and
/// triggers a fresh one. The buyer can override per provider.
pub const DEFAULT_ERROR_THRESHOLD: u32 = 3;

/// State of a single session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// The session exists but has not been acquired yet.
    Fresh,
    /// The session has been acquired at least once; still usable.
    Active,
    /// The session has been retired (errors exceeded threshold or
    /// max requests reached). The manager removes it on the next rotation.
    Retired,
}

/// A single session record. The buyer doesn't construct these
/// directly; the `SessionManager` produces them on `acquire()`.
#[derive(Debug, Clone)]
pub struct Session {
    /// Stable session id (a hash of provider + target + creation time).
    pub id: String,
    /// The provider this session is bound to.
    pub provider: Provider,
    /// The geographic target this session is bound to.
    pub target: GeoTarget,
    /// The URL the transport should use (a static proxy URL with
    /// the country/zip baked in).
    pub url: String,
    /// The current state.
    pub state: SessionState,
    /// Number of successful requests served by this session so far.
    pub request_count: u32,
    /// Number of errors observed on this session so far.
    pub error_count: u32,
    /// When the session was created.
    pub created_at: Instant,
    /// Last time the session was acquired (used for the TTL check).
    pub last_used_at: Instant,
}

impl Session {
    /// True iff this session is fresh or active (not retired).
    pub fn is_usable(&self) -> bool {
        matches!(self.state, SessionState::Fresh | SessionState::Active)
    }

    /// The `expires_at` time for this session, given the TTL.
    pub fn expires_at(&self, ttl: Duration) -> Instant {
        self.created_at + ttl
    }
}

/// A `SessionManager` holds the active session pool. The buyer
/// configures it once at startup (with the providers they have
/// accounts on, the TTL, the max-request count, the error threshold)
/// and calls `acquire(provider, target)` on each outbound request.
#[derive(Debug)]
pub struct SessionManager {
    sessions: HashMap<String, Session>,
    default_ttl: Duration,
    default_max_requests: u32,
    default_error_threshold: u32,
}

impl SessionManager {
    /// Create a new SessionManager with default TTL / max-requests /
    /// error-threshold.
    pub fn new() -> Self {
        Self {
            sessions: HashMap::new(),
            default_ttl: DEFAULT_SESSION_TTL,
            default_max_requests: DEFAULT_MAX_REQUESTS_PER_SESSION,
            default_error_threshold: DEFAULT_ERROR_THRESHOLD,
        }
    }

    /// Builder method to override the default TTL.
    pub fn with_ttl(mut self, ttl: Duration) -> Self {
        self.default_ttl = ttl;
        self
    }

    /// Builder method to override the default per-session request
    /// count before auto-retire.
    pub fn with_max_requests(mut self, n: u32) -> Self {
        self.default_max_requests = n;
        self
    }

    /// Builder method to override the default error count before
    /// auto-retire.
    pub fn with_error_threshold(mut self, n: u32) -> Self {
        self.default_error_threshold = n;
        self
    }

    /// Acquire a session for the given (provider, target). If an
    /// existing usable session is in the pool, it's returned. If all
    /// matching sessions are retired, a new one is created (the
    /// retired ones are dropped from the pool). Returns `None` only
    /// if the provider is `Provider::None` or the target is
    /// `GeoTarget::Static` (which is the "use this exact URL" case
    /// that doesn't go through the session manager).
    pub fn acquire(&mut self, provider: &Provider, target: &GeoTarget) -> Option<AcquireResult> {
        // The "use this exact URL" case: not a session, just a
        // pass-through. The transport sees the same URL; the manager
        // doesn't track it.
        if matches!(target, GeoTarget::Static(_)) {
            return resolve(target, provider).map(|url| AcquireResult::Passthrough { url });
        }
        // Provider::None has no URL to route through.
        if matches!(provider, Provider::None) {
            return None;
        }

        let now = Instant::now();
        let key = session_key(provider, target);

        // Drop expired sessions while we walk the pool.
        self.sessions.retain(|_, s| {
            s.expires_at(self.default_ttl) > now || matches!(s.state, SessionState::Retired)
        });

        // Look for a usable session for this (provider, target).
        if let Some(s) = self.sessions.get_mut(&key) {
            if s.is_usable() {
                s.last_used_at = now;
                return Some(AcquireResult::Acquired {
                    session_id: s.id.clone(),
                    url: s.url.clone(),
                });
            }
        }

        // Drop the retired session (if any) and create a new one.
        self.sessions.remove(&key);
        let url = match resolve(target, provider) {
            Some(u) => u,
            None => return None,
        };
        let id = new_session_id(provider, target, now);
        let session = Session {
            id,
            provider: provider.clone(),
            target: target.clone(),
            url,
            state: SessionState::Fresh,
            request_count: 0,
            error_count: 0,
            created_at: now,
            last_used_at: now,
        };
        self.sessions.insert(key, session.clone());
        Some(AcquireResult::Acquired {
            session_id: session.id,
            url: session.url,
        })
    }

    /// Release a session after a request. `success=true` increments
    /// `request_count`; `success=false` increments `error_count`.
    /// When either count crosses the threshold, the session is
    /// marked `Retired` and will be rotated on the next acquire.
    pub fn release(&mut self, session_id: &str, success: bool) {
        let status = if success { 200 } else { 599 };
        self.release_with_status(session_id, status);
    }

    /// Release a session with an explicit HTTP status code from the
    /// upstream. The session is retired on 4xx/5xx (proxy IP is
    /// blocked, captcha wall, or target challenge); 2xx and 3xx are
    /// success. This is the W-2 v2 v3 IP-pool health-check hook:
    /// the transport calls `release_with_status(id, status)` after
    /// every request, and the SessionManager retires any session that
    /// accumulates too many 4xx/5xx responses, so the next acquire
    /// for the same (provider, target) gets a fresh session.
    ///
    /// Note: this is the cheap end. The *real* IP-pool health check
    /// (which IP the provider assigned, whether the IP is in the
    /// buyer's blocklist, whether the IP is in the right geo) is a
    /// provider-specific call to the provider's API; this hook is
    /// the generic layer that drives the SessionManager state. The
    /// provider-specific check is the next wire (a `Provider::health_check`
    /// method on the residential_proxy module).
    pub fn release_with_status(&mut self, session_id: &str, status: u16) {
        let success = (200..400).contains(&status);
        for s in self.sessions.values_mut() {
            if s.id == session_id {
                s.last_used_at = Instant::now();
                // Promote Fresh -> Active on first use. The state
                // machine's intent is "Fresh = never used, Active =
                // used, Retired = errored out or full"; the
                // transition happens here, on the first release.
                if matches!(s.state, SessionState::Fresh) {
                    s.state = SessionState::Active;
                }
                if success {
                    s.request_count += 1;
                } else {
                    s.error_count += 1;
                }
                if s.request_count >= self.default_max_requests
                    || s.error_count >= self.default_error_threshold
                {
                    s.state = SessionState::Retired;
                }
                return;
            }
        }
    }

    /// Number of active sessions (Fresh + Active, not Retired).
    /// Exposed for the buyer-side dashboard / observability.
    pub fn active_count(&self) -> usize {
        self.sessions.values().filter(|s| s.is_usable()).count()
    }

    /// Number of retired sessions pending rotation.
    pub fn retired_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|s| s.state == SessionState::Retired)
            .count()
    }
}

impl Default for SessionManager {
    fn default() -> Self {
        Self::new()
    }
}

/// The result of an `acquire()` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcquireResult {
    /// A session was created (or reused). The transport should
    /// use the URL; the buyer records the `session_id` for the
    /// later `release()` call.
    Acquired { session_id: String, url: String },
    /// The target is a static URL (no session). The transport
    /// uses the URL directly; no release() call needed.
    Passthrough { url: String },
}

fn session_key(provider: &Provider, target: &GeoTarget) -> String {
    // GeoTarget is Hash-able via the Debug representation, but for
    // stability we use a manual concat (the Display impls above
    // produce the canonical form).
    format!("{}|{}", provider, target_display(target))
}

fn target_display(target: &GeoTarget) -> String {
    match target {
        GeoTarget::Static(url) => format!("static:{}", url),
        GeoTarget::Country(c) => format!("country:{}", c),
        GeoTarget::Zip { country, zip } => format!("zip:{}:{}", country, zip),
    }
}

fn new_session_id(provider: &Provider, target: &GeoTarget, now: Instant) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    provider.hash(&mut h);
    target_display(target).hash(&mut h);
    now.hash(&mut h);
    format!("sess-{:016x}", h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brd() -> Provider {
        Provider::BrightData {
            user: "u".to_string(),
            password: "p".to_string(),
        }
    }

    fn zip_target() -> GeoTarget {
        GeoTarget::Zip {
            country: "US".to_string(),
            zip: "10001".to_string(),
        }
    }

    fn country_target() -> GeoTarget {
        GeoTarget::Country("US".to_string())
    }

    #[test]
    fn acquire_returns_session_for_zip() {
        let mut mgr = SessionManager::new();
        let res = mgr.acquire(&brd(), &zip_target()).expect("acquire");
        match res {
            AcquireResult::Acquired { session_id, url } => {
                assert!(session_id.starts_with("sess-"));
                assert!(url.contains("zproxy.lum-superproxy.io"));
            }
            _ => panic!("expected Acquired, got Passthrough"),
        }
    }

    #[test]
    fn acquire_returns_passthrough_for_static() {
        let mut mgr = SessionManager::new();
        let target = GeoTarget::Static("http://existing:8080".into());
        let res = mgr.acquire(&brd(), &target).expect("acquire");
        match res {
            AcquireResult::Passthrough { url } => {
                assert_eq!(url, "http://existing:8080");
            }
            _ => panic!("expected Passthrough, got Acquired"),
        }
    }

    #[test]
    fn acquire_returns_none_for_provider_none() {
        let mut mgr = SessionManager::new();
        let res = mgr.acquire(&Provider::None, &country_target());
        assert!(res.is_none());
    }

    #[test]
    fn sticky_session_reuses_same_session() {
        let mut mgr = SessionManager::new();
        let r1 = mgr.acquire(&brd(), &zip_target()).expect("acquire 1");
        let r2 = mgr.acquire(&brd(), &zip_target()).expect("acquire 2");
        match (r1, r2) {
            (
                AcquireResult::Acquired {
                    session_id: id1, ..
                },
                AcquireResult::Acquired {
                    session_id: id2, ..
                },
            ) => {
                assert_eq!(id1, id2, "sticky session should reuse the same id");
            }
            _ => panic!("expected Acquired on both calls"),
        }
        assert_eq!(mgr.active_count(), 1);
    }

    #[test]
    fn release_with_errors_retires_session() {
        let mut mgr = SessionManager::new().with_error_threshold(2);
        let r = mgr.acquire(&brd(), &country_target()).expect("acquire");
        let id = match r {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        mgr.release(&id, false);
        assert_eq!(mgr.active_count(), 1, "one error should not retire yet");
        mgr.release(&id, false);
        assert_eq!(mgr.active_count(), 0, "two errors should retire");
        assert_eq!(mgr.retired_count(), 1);
    }

    #[test]
    fn release_with_success_increments_request_count() {
        let mut mgr = SessionManager::new();
        let r = mgr.acquire(&brd(), &country_target()).expect("acquire");
        let id = match r {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        for _ in 0..5 {
            mgr.release(&id, true);
        }
        let session = mgr
            .sessions
            .values()
            .find(|s| s.id == id)
            .expect("session still in pool");
        assert_eq!(session.request_count, 5);
        assert_eq!(session.error_count, 0);
        assert!(session.is_usable());
    }

    #[test]
    fn max_requests_retires_session() {
        let mut mgr = SessionManager::new().with_max_requests(3);
        let r = mgr.acquire(&brd(), &country_target()).expect("acquire");
        let id = match r {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        for _ in 0..3 {
            mgr.release(&id, true);
        }
        let session = mgr
            .sessions
            .values()
            .find(|s| s.id == id)
            .expect("session still in pool");
        assert_eq!(session.request_count, 3);
        assert_eq!(session.state, SessionState::Retired);
    }

    #[test]
    fn auto_rotate_on_retired_session() {
        // Three errors on the same (provider, target) pair → first
        // session retires. The next acquire creates a fresh session
        // (with a new id); the old one is dropped from the pool.
        let mut mgr = SessionManager::new().with_error_threshold(2);
        let r1 = mgr.acquire(&brd(), &country_target()).expect("acquire 1");
        let id1 = match r1 {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        mgr.release(&id1, false);
        mgr.release(&id1, false);
        // Now retired; next acquire rotates to a fresh session.
        let r2 = mgr.acquire(&brd(), &country_target()).expect("acquire 2");
        let id2 = match r2 {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        assert_ne!(id1, id2, "rotation should produce a new session id");
    }

    #[test]
    fn different_providers_dont_share_sessions() {
        let mut mgr = SessionManager::new();
        let oxylabs = Provider::Oxylabs {
            user: "u".to_string(),
            password: "p".to_string(),
        };
        let r1 = mgr.acquire(&brd(), &country_target()).expect("brd");
        let r2 = mgr.acquire(&oxylabs, &country_target()).expect("oxylabs");
        let id1 = match r1 {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        let id2 = match r2 {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        assert_ne!(id1, id2);
        assert_eq!(mgr.active_count(), 2);
    }

    #[test]
    fn different_targets_dont_share_sessions() {
        let mut mgr = SessionManager::new();
        let r1 = mgr.acquire(&brd(), &country_target()).expect("country");
        let r2 = mgr.acquire(&brd(), &zip_target()).expect("zip");
        let id1 = match r1 {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        let id2 = match r2 {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        assert_ne!(id1, id2);
        assert_eq!(mgr.active_count(), 2);
    }
}

#[cfg(test)]
mod health_check_tests {
    use super::*;
    use std::thread::sleep;
    use std::time::Duration;

    fn brd() -> Provider {
        Provider::BrightData {
            user: "u".into(),
            password: "p".into(),
        }
    }

    fn zip_target() -> GeoTarget {
        GeoTarget::Zip {
            country: "US".into(),
            zip: "10001".into(),
        }
    }

    #[test]
    fn release_with_2xx_is_success() {
        let mut mgr = SessionManager::new().with_error_threshold(2);
        let r = mgr.acquire(&brd(), &zip_target()).expect("acquire");
        let id = match r {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        mgr.release_with_status(&id, 200);
        mgr.release_with_status(&id, 304);
        let session = mgr
            .sessions
            .values()
            .find(|s| s.id == id)
            .expect("session in pool");
        assert_eq!(session.request_count, 2);
        assert_eq!(session.error_count, 0);
        assert_eq!(session.state, SessionState::Active);
    }

    #[test]
    fn release_with_4xx_retires_session() {
        // The IP-pool health check hook: a single 403 from the upstream
        // means the IP is blocked. The SessionManager retires the
        // session so the next acquire rotates to a fresh one. (A
        // real production deployment would also need the provider's
        // /health endpoint to confirm the IP is in the right geo;
        // that's the next wire, this hook is the generic layer.)
        let mut mgr = SessionManager::new().with_error_threshold(2);
        let r = mgr.acquire(&brd(), &zip_target()).expect("acquire");
        let id = match r {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        mgr.release_with_status(&id, 403);
        // 1 error, threshold 2 — still active.
        let session = mgr
            .sessions
            .values()
            .find(|s| s.id == id)
            .expect("session in pool");
        assert_eq!(session.error_count, 1);
        assert_eq!(session.state, SessionState::Active);
        mgr.release_with_status(&id, 429);
        // 2 errors, threshold 2 — retired.
        let session = mgr
            .sessions
            .values()
            .find(|s| s.id == id)
            .expect("session in pool");
        assert_eq!(session.error_count, 2);
        assert_eq!(session.state, SessionState::Retired);
    }

    #[test]
    fn release_with_5xx_retires_session() {
        let mut mgr = SessionManager::new().with_error_threshold(1);
        let r = mgr.acquire(&brd(), &zip_target()).expect("acquire");
        let id = match r {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        mgr.release_with_status(&id, 503);
        let session = mgr
            .sessions
            .values()
            .find(|s| s.id == id)
            .expect("session in pool");
        assert_eq!(session.error_count, 1);
        assert_eq!(session.state, SessionState::Retired);
    }

    #[test]
    fn session_expires_after_ttl() {
        // The TTL check on acquire: an Acquired session that's past
        // its expires_at is dropped from the pool on the next acquire,
        // and a fresh one is created. We use a very short TTL (1ms)
        // and a sleep to trigger the path without making the test slow.
        let mut mgr = SessionManager::new().with_ttl(Duration::from_millis(1));
        let r1 = mgr.acquire(&brd(), &zip_target()).expect("acquire 1");
        let id1 = match r1 {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        sleep(Duration::from_millis(10));
        let r2 = mgr.acquire(&brd(), &zip_target()).expect("acquire 2");
        let id2 = match r2 {
            AcquireResult::Acquired { session_id, .. } => session_id,
            _ => panic!("expected Acquired"),
        };
        assert_ne!(id1, id2, "expired session should be replaced");
    }
}
