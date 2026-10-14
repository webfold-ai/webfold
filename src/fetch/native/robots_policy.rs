//! The robots.txt policy every consumer applies (RFC 9309).
//!
//! One place decides what a robots.txt outcome means, how long it is remembered, and which
//! route it describes:
//!
//! - 2xx: the body is parsed and its rules apply (RFC 9309 section 2.3.1.1).
//! - 4xx, including 401 and 403: no restriction (section 2.3.1.3). A proxy's own `407` is
//!   not the origin's answer, so it is no definitive answer at all.
//! - 5xx, or unreachable (DNS, connect, TLS or timeout failure, a refused destination, a
//!   proxied transfer that did not complete, a proxy's own 407): every URL on the host is
//!   disallowed (section 2.3.1.4).
//! - More than five redirects: disallowed. This is the stricter reading of section 2.3.1.2,
//!   which says a crawler MAY treat such a chain as unavailable; section 2.3.1.3 allows that
//!   reading as well.
//! - A final 1xx or 3xx: disallowed, because it is no definitive 2xx or 4xx answer.
//!
//! Redirects are followed for at most [`ROBOTS_MAX_REDIRECTS`] hops (section 2.3.1.2).
//! Every outcome is kept per origin and route for at most [`ROBOTS_TTL`] (section 2.4).
//!
//! The route is the proxy a request is sent through, or direct. Unreachable is a property
//! of the route the crawler used (section 2.3.1.4), so a request sent through a proxy is
//! judged by robots.txt fetched through that same proxy, and an outcome observed on one
//! route never judges a request on another. The cache key is the origin together with the
//! route ([`RobotsCache::policy_for`]).
//!
//! The verdict and the gate are the extracted kernels `robots_verdict`, `robots_entry_reusable`
//! and `robots_permits`, proved against `MoliSpec.robotsVerdict` and `MoliSpec.RobotsGate` in
//! `proof/MoliProofs.lean`.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::{parse_robots_txt, RobotsRules};
use crate::fetch::{FetchOptions, FetchResponse};
use crate::html_extract::algebra::{robots_entry_reusable, robots_permits, robots_verdict};

/// How long one robots.txt outcome is reused for an origin (RFC 9309 section 2.4).
pub const ROBOTS_TTL: Duration = Duration::from_secs(24 * 60 * 60);

/// Redirect hops a robots.txt fetch may follow (RFC 9309 section 2.3.1.2).
pub const ROBOTS_MAX_REDIRECTS: u32 = 5;

/// The User-Agent webfold sends by default and matches robots groups against.
pub const ROBOTS_USER_AGENT: &str = concat!("webfold/", env!("CARGO_PKG_VERSION"));

/// The options of a robots.txt fetch on `proxy` (`None` for a direct fetch): redirects
/// followed, no politeness delay of its own, the default User-Agent. The fetch travels the
/// same route as the request it judges, so a proxied request reads robots.txt through the
/// same proxy.
pub fn robots_fetch_options(proxy: Option<&str>) -> FetchOptions {
    FetchOptions {
        follow_redirects: true,
        max_redirects: ROBOTS_MAX_REDIRECTS,
        timeout_ms: 20_000,
        rate_limit_ms: 0,
        proxy: proxy.map(str::to_string),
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
    /// The gate is [`robots_permits`], proved against `MoliSpec.RobotsGate.robotsPermits`.
    pub fn allows_url(&self, user_agent: &str, url: &str) -> bool {
        let (verdict, rules_allow) = match self {
            Self::Rules(rules) => (
                0,
                super::robots_request_target(url)
                    .is_none_or(|target| rules.allows(user_agent, &target)),
            ),
            Self::AllowAll => (1, false),
            Self::DisallowAll => (2, false),
        };
        robots_permits(verdict, rules_allow)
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

/// The route an outcome was observed on: `None` for a direct fetch, or the proxy the fetch
/// was sent through.
type RouteKey = Option<String>;

struct CachedPolicy {
    stored_at: Instant,
    policy: Arc<RobotsPolicy>,
}

/// Robots.txt outcomes per origin and route, each reused for at most [`ROBOTS_TTL`].
pub struct RobotsCache<C: RobotsClock = SystemClock> {
    clock: C,
    entries: Mutex<HashMap<(String, RouteKey), CachedPolicy>>,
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

    /// The stored outcome for `origin` on `route`, if it was stored less than [`ROBOTS_TTL`]
    /// ago. Complexity: O(1) expected time.
    pub fn fresh(&self, origin: &str, route: Option<&str>) -> Option<Arc<RobotsPolicy>> {
        let now = self.clock.now();
        let entries = self.entries.lock().unwrap();
        let entry = entries.get(&Self::key(origin, route))?;
        // Reuse is decided by `robots_entry_reusable`, proved against `MoliSpec.robotsReusable`.
        // `Instant` has no absolute value, so both instants are measured from `stored_at`.
        let elapsed_ms = u64::try_from(now.saturating_duration_since(entry.stored_at).as_millis())
            .unwrap_or(u64::MAX);
        let backwards = now < entry.stored_at;
        let reusable =
            !backwards && robots_entry_reusable(0, elapsed_ms, ROBOTS_TTL.as_millis() as u64);
        reusable.then(|| entry.policy.clone())
    }

    /// The policy for `origin` on `route` (`None` for a direct request, or the proxy the
    /// request travels through). A fresh stored outcome for that origin and route is returned
    /// without calling `fetch`. Otherwise `fetch` receives `<origin>/robots.txt`, its result
    /// is mapped by [`RobotsPolicy::from_fetch`] and stored under that origin and route. The
    /// flag is true when `fetch` ran. The lock is never held across the await.
    pub async fn policy_for<F, Fut>(
        &self,
        origin: &str,
        route: Option<&str>,
        fetch: F,
    ) -> (Arc<RobotsPolicy>, bool)
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<FetchResponse, String>> + Send,
    {
        if let Some(policy) = self.fresh(origin, route) {
            return (policy, false);
        }
        let result = fetch(format!("{origin}/robots.txt")).await;
        let policy = Arc::new(RobotsPolicy::from_fetch(result));
        self.entries.lock().unwrap().insert(
            Self::key(origin, route),
            CachedPolicy {
                stored_at: self.clock.now(),
                policy: policy.clone(),
            },
        );
        (policy, true)
    }

    fn key(origin: &str, route: Option<&str>) -> (String, RouteKey) {
        (origin.to_string(), route.map(str::to_string))
    }
}

/// The process-wide cache, for callers that hold no fetcher of their own.
pub fn shared_cache() -> &'static RobotsCache<SystemClock> {
    static CACHE: OnceLock<RobotsCache<SystemClock>> = OnceLock::new();
    CACHE.get_or_init(RobotsCache::new)
}

#[cfg(test)]
mod robots_policy_tests;
