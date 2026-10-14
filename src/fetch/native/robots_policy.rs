//! The robots.txt policy every consumer applies (RFC 9309).
//!
//! One place decides what a robots.txt outcome means and how long it is remembered:
//!
//! - 2xx: the body is parsed and its rules apply (RFC 9309 section 2.3.1.1).
//! - 4xx, including 401 and 403: no restriction (section 2.3.1.3).
//! - 5xx, or no definitive answer (DNS, connect, TLS or timeout failure, a refused
//!   destination, a redirect chain longer than five hops, a final 1xx or 3xx): every
//!   URL on the host is disallowed (section 2.3.1.4).
//!
//! Redirects are followed for at most [`ROBOTS_MAX_REDIRECTS`] hops (section 2.3.1.2).
//! Every outcome is kept per origin for at most [`ROBOTS_TTL`] (section 2.4).

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::{parse_robots_txt, RobotsRules};
use crate::fetch::{FetchOptions, FetchResponse};
use crate::html_extract::algebra::{robots_entry_reusable, robots_verdict};

/// How long one robots.txt outcome is reused for an origin (RFC 9309 section 2.4).
pub const ROBOTS_TTL: Duration = Duration::from_secs(24 * 60 * 60);

/// Redirect hops a robots.txt fetch may follow (RFC 9309 section 2.3.1.2).
pub const ROBOTS_MAX_REDIRECTS: u32 = 5;

/// The User-Agent webfold sends by default and matches robots groups against.
pub const ROBOTS_USER_AGENT: &str = concat!("webfold/", env!("CARGO_PKG_VERSION"));

/// The options of every robots.txt fetch: redirects followed, no politeness delay of
/// its own, the default User-Agent.
pub fn robots_fetch_options() -> FetchOptions {
    FetchOptions {
        follow_redirects: true,
        max_redirects: ROBOTS_MAX_REDIRECTS,
        timeout_ms: 20_000,
        rate_limit_ms: 0,
        ..Default::default()
    }
}

/// What one robots.txt outcome permits on its origin.
#[derive(Debug)]
pub enum RobotsPolicy {
    /// A 2xx answer: the parsed rules apply.
    Rules(RobotsRules),
    /// A 4xx answer: nothing is restricted.
    AllowAll,
    /// A 5xx answer, or no definitive answer: nothing on the origin may be fetched.
    DisallowAll,
}

impl RobotsPolicy {
    /// Maps one robots.txt fetch result to its policy. `Err` is a transport failure.
    /// Complexity: O(B) time and O(R) space for a B-byte body with R parsed rules.
    /// The verdict is [`robots_verdict`], the extracted kernel proved against
    /// `MoliSpec.robotsVerdict` in `proof/MoliProofs.lean`.
    pub fn from_fetch(result: Result<FetchResponse, String>) -> Self {
        let (outcome, status) = match &result {
            Ok(response) => (0, u32::from(response.status)),
            Err(_) => (1, 0),
        };
        match (robots_verdict(outcome, status), result) {
            (0, Ok(response)) => {
                Self::Rules(parse_robots_txt(&String::from_utf8_lossy(&response.body)))
            }
            (1, _) => Self::AllowAll,
            _ => Self::DisallowAll,
        }
    }

    /// Whether `user_agent` may fetch `url` under this policy. A URL that does not
    /// parse has no robots path to check and is allowed under [`Self::Rules`].
    pub fn allows_url(&self, user_agent: &str, url: &str) -> bool {
        match self {
            Self::Rules(rules) => super::robots_request_target(url)
                .is_none_or(|target| rules.allows(user_agent, &target)),
            Self::AllowAll => true,
            Self::DisallowAll => false,
        }
    }
}

/// The clock a [`RobotsCache`] reads. Production uses [`SystemClock`]; tests inject one
/// they can advance.
pub trait RobotsClock: Send + Sync {
    fn now(&self) -> Instant;
}

/// The monotonic system clock.
#[derive(Debug, Default)]
pub struct SystemClock;

impl RobotsClock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

struct CachedPolicy {
    stored_at: Instant,
    policy: Arc<RobotsPolicy>,
}

/// Robots.txt outcomes per origin, each reused for at most [`ROBOTS_TTL`].
pub struct RobotsCache<C: RobotsClock = SystemClock> {
    clock: C,
    entries: Mutex<HashMap<String, CachedPolicy>>,
}

impl RobotsCache<SystemClock> {
    pub fn new() -> Self {
        Self::with_clock(SystemClock)
    }
}

impl Default for RobotsCache<SystemClock> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C: RobotsClock> RobotsCache<C> {
    pub fn with_clock(clock: C) -> Self {
        Self {
            clock,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// The stored outcome for `origin`, if it was stored less than [`ROBOTS_TTL`] ago.
    /// Complexity: O(1) expected time.
    pub fn fresh(&self, origin: &str) -> Option<Arc<RobotsPolicy>> {
        let now = self.clock.now();
        let entries = self.entries.lock().unwrap();
        let entry = entries.get(origin)?;
        // Reuse is decided by `robots_entry_reusable`, proved against `MoliSpec.robotsReusable`.
        // `Instant` has no absolute value, so both instants are measured from `stored_at`.
        let elapsed_ms = u64::try_from(now.saturating_duration_since(entry.stored_at).as_millis())
            .unwrap_or(u64::MAX);
        let backwards = now < entry.stored_at;
        let reusable =
            !backwards && robots_entry_reusable(0, elapsed_ms, ROBOTS_TTL.as_millis() as u64);
        reusable.then(|| entry.policy.clone())
    }

    /// The policy for `origin`. A fresh stored outcome is returned without calling
    /// `fetch`. Otherwise `fetch` receives `<origin>/robots.txt`, its result is mapped
    /// by [`RobotsPolicy::from_fetch`] and stored. The flag is true when `fetch` ran.
    /// The lock is never held across the await.
    pub async fn policy_for<F, Fut>(&self, origin: &str, fetch: F) -> (Arc<RobotsPolicy>, bool)
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<FetchResponse, String>> + Send,
    {
        if let Some(policy) = self.fresh(origin) {
            return (policy, false);
        }
        let result = fetch(format!("{origin}/robots.txt")).await;
        let policy = Arc::new(RobotsPolicy::from_fetch(result));
        self.entries.lock().unwrap().insert(
            origin.to_string(),
            CachedPolicy {
                stored_at: self.clock.now(),
                policy: policy.clone(),
            },
        );
        (policy, true)
    }
}

/// The process-wide cache, for callers that hold no fetcher of their own.
pub fn shared_cache() -> &'static RobotsCache<SystemClock> {
    static CACHE: OnceLock<RobotsCache<SystemClock>> = OnceLock::new();
    CACHE.get_or_init(RobotsCache::new)
}

#[cfg(test)]
mod robots_policy_tests;
