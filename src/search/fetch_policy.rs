//! Policy-driven fetching: what happened, how to try next, and how fast a host may be asked.
//!
//! A fetch is described by three separate things that must not be fused into one "fallback chain":
//! the [`Resolver`] that turns an identifier into candidate URLs (see `resolve.rs`), the
//! [`Execution`] that retrieves one (plain HTTP, a browser, FlareSolverr) and the [`Egress`] the
//! request leaves from (direct, datacentre proxy, residential proxy, Tor). A [`PolicyTable`] says,
//! per host, which executions and egresses are even allowed (browser, residential and Tor are off
//! unless a host opts in), and [`next_route`] picks the next attempt from the *classified outcome*,
//! never from "it failed". A 403 alone, a 404 or a paywall never buys a proxy; only a detected
//! challenge does, and only when the host's policy lists a stronger route.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What a fetch attempt turned out to be. A 200 is not success until extraction verifies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Full text retrieved and extraction validated.
    ResolvedFulltext,
    /// Only bibliographic metadata (title/abstract/DOI) is available.
    ResolvedMetadata,
    /// The publisher shows an abstract or a paywall instead of the text.
    Paywalled,
    /// A login wall.
    LoginRequired,
    /// An anti-bot interstitial (Cloudflare, Vercel, DataDome, a captcha).
    Challenge,
    /// 429 or an equivalent "slow down"; carries a pause, see [`Observation::retry_after`].
    RateLimited,
    /// 401/403 with no challenge signature: the server refuses and a different route will not change it.
    Forbidden,
    NotFound,
    /// 5xx, connection reset, DNS failure: worth another try on the same route.
    Transient,
    Timeout,
    /// The response was 200 but extraction produced too little or the wrong thing (JS shell, error page in a 200).
    ExtractionInvalid,
    /// A content type or scheme we do not handle.
    Unsupported,
}

impl Outcome {
    #[must_use]
    pub fn is_success(self) -> bool {
        matches!(self, Self::ResolvedFulltext)
    }
    /// Counts as usable for coverage purposes (metadata is useful, not full text).
    #[must_use]
    pub fn is_usable(self) -> bool {
        matches!(self, Self::ResolvedFulltext | Self::ResolvedMetadata)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Execution {
    Http,
    Browser,
    FlareSolverr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Egress {
    Direct,
    Datacentre,
    Residential,
    Tor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Route {
    pub exec: Execution,
    pub egress: Egress,
}

impl Route {
    pub const DIRECT: Route = Route {
        exec: Execution::Http,
        egress: Egress::Direct,
    };
    #[must_use]
    pub fn label(self) -> String {
        format!("{}/{}", serde_label(self.exec), serde_label(self.egress))
    }
    /// Cost of one attempt in arbitrary units; used to report cost per usable document.
    #[must_use]
    pub fn cost(self) -> f64 {
        let e = match self.egress {
            Egress::Direct => 0.0,
            Egress::Datacentre => 0.2,
            Egress::Tor => 0.5,
            Egress::Residential => 5.0,
        };
        let x = match self.exec {
            Execution::Http => 1.0,
            Execution::FlareSolverr => 10.0,
            Execution::Browser => 20.0,
        };
        e + x
    }
}

fn serde_label<T: Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Per-host rules. The default is the cheapest, safest thing: plain HTTP from the direct egress.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HostPolicy {
    pub executions: Vec<Execution>,
    pub egresses: Vec<Egress>,
    /// Minimum gap between requests to the host, milliseconds.
    pub min_interval_ms: u64,
    /// Concurrent requests allowed to the host.
    pub max_concurrency: usize,
    /// Attempts per URL across all routes.
    pub max_attempts: u32,
    /// Retries (beyond the first attempt) allowed to the host for a whole run.
    pub retry_budget: u32,
    /// Longest pause we will honour from `Retry-After`; longer means give up as rate-limited.
    pub max_pause_ms: u64,
}

impl Default for HostPolicy {
    fn default() -> Self {
        Self {
            executions: vec![Execution::Http],
            egresses: vec![Egress::Direct],
            min_interval_ms: 250,
            max_concurrency: 2,
            max_attempts: 3,
            retry_budget: 20,
            max_pause_ms: 60_000,
        }
    }
}

/// Default policy plus overrides keyed by host suffix (`ncbi.nlm.nih.gov` covers `pmc.ncbi.nlm.nih.gov`).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct PolicyTable {
    #[serde(default)]
    pub default: HostPolicy,
    #[serde(default)]
    pub hosts: HashMap<String, HostPolicy>,
}

impl PolicyTable {
    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| format!("policy: {e}"))
    }

    /// The most specific override whose key is the host or a parent domain of it.
    #[must_use]
    pub fn for_host(&self, host: &str) -> &HostPolicy {
        let host = host.to_ascii_lowercase();
        let mut best: Option<(&String, &HostPolicy)> = None;
        for (k, p) in &self.hosts {
            let k_l = k.to_ascii_lowercase();
            if (host == k_l || host.ends_with(&format!(".{k_l}")))
                && best.is_none_or(|(b, _)| k.len() > b.len())
            {
                best = Some((k, p));
            }
        }
        best.map_or(&self.default, |(_, p)| p)
    }
}

/// What the attempt observed. Everything [`classify`] needs, none of it fetch-library specific.
#[derive(Debug, Clone, Default)]
pub struct Observation {
    pub status: Option<u16>,
    pub content_type: Option<String>,
    /// Seconds from a `Retry-After` header, when numeric.
    pub retry_after: Option<u64>,
    /// First part of the body, lossily decoded; enough to recognise interstitials.
    pub body_head: String,
    pub body_len: usize,
    /// A transport error text (`timeout`, `connection reset`, `dns`), when there was no response.
    pub error: Option<String>,
    /// `Some(valid)` once extraction has run on a 2xx body.
    pub extraction_valid: Option<bool>,
    /// Whether the extracted text is the document or only its abstract/metadata.
    pub metadata_only: bool,
}

/// Text that only an interstitial carries; trusted on any status.
const CHALLENGE_STRONG: &[&str] = &[
    "just a moment...",
    "cf-browser-verification",
    "attention required! | cloudflare",
    "checking your browser",
    "vercel security checkpoint",
    "px-captcha",
    "enable javascript and cookies to continue",
    "verify you are human",
];
/// Text that also appears on ordinary pages (Cloudflare's passive `/cdn-cgi/challenge-platform`
/// detection script rides along on every page it fronts, captcha widgets sit in forms), so it only
/// counts on an error status. Measured: www.solidjs.com answered 200 with its page and that script,
/// and the earlier single list called it a challenge.
const CHALLENGE_WEAK: &[&str] = &[
    "cf-chl-",
    "challenge-platform",
    "datadome",
    "g-recaptcha",
    "h-captcha",
];

const PAYWALL_MARKERS: &[&str] = &[
    "subscribe to read",
    "purchase this article",
    "buy this article",
    "access through your institution",
    "get access to the full text",
    "rent or buy",
    "this content is for subscribers",
];
const LOGIN_MARKERS: &[&str] = &[
    "sign in to continue",
    "log in to continue",
    "please log in",
    "login required",
    "you must be logged in",
];

/// Classify one attempt. Total and deterministic; the order below is the precedence.
#[must_use]
pub fn classify(o: &Observation) -> Outcome {
    if let Some(err) = &o.error {
        let e = err.to_ascii_lowercase();
        return if e.contains("timed out") || e.contains("timeout") {
            Outcome::Timeout
        } else {
            Outcome::Transient
        };
    }
    let Some(status) = o.status else {
        return Outcome::Transient;
    };
    let head = o.body_head.to_ascii_lowercase();
    let strong = CHALLENGE_STRONG.iter().any(|m| head.contains(m));
    let challenge = strong
        || (status >= 400 || status == 202) && CHALLENGE_WEAK.iter().any(|m| head.contains(m));
    match status {
        429 => Outcome::RateLimited,
        503 | 403 | 401 | 202 if challenge => Outcome::Challenge,
        404 | 410 => Outcome::NotFound,
        401 => Outcome::LoginRequired,
        402 => Outcome::Paywalled,
        403 => Outcome::Forbidden,
        408 => Outcome::Timeout,
        500..=599 => Outcome::Transient,
        200..=299 => {
            if strong && o.body_len < 60_000 {
                return Outcome::Challenge;
            }
            if let Some(ct) = &o.content_type {
                let ct = ct.to_ascii_lowercase();
                let ok = [
                    "text/html",
                    "application/xhtml",
                    "application/pdf",
                    "text/plain",
                    "application/xml",
                    "text/xml",
                    "application/json",
                    "application/atom",
                    "text/markdown",
                ]
                .iter()
                .any(|t| ct.contains(t));
                if !ok {
                    return Outcome::Unsupported;
                }
            }
            match o.extraction_valid {
                Some(true) if o.metadata_only => {
                    if PAYWALL_MARKERS.iter().any(|m| head.contains(m)) {
                        Outcome::Paywalled
                    } else {
                        Outcome::ResolvedMetadata
                    }
                }
                Some(true) => Outcome::ResolvedFulltext,
                Some(false) => {
                    if LOGIN_MARKERS.iter().any(|m| head.contains(m)) {
                        Outcome::LoginRequired
                    } else if PAYWALL_MARKERS.iter().any(|m| head.contains(m)) {
                        Outcome::Paywalled
                    } else {
                        Outcome::ExtractionInvalid
                    }
                }
                // a 2xx whose extraction has not run is not yet a success
                None => Outcome::ExtractionInvalid,
            }
        }
        300..=399 => Outcome::Transient,
        _ => Outcome::Forbidden,
    }
}

/// What to do after an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Stop; the outcome is final.
    Done,
    /// Try again on `route` after `pause`.
    Retry { route: Route, pause: Duration },
}

/// The attempt history of one URL.
#[derive(Debug, Clone, Default)]
pub struct History {
    pub tried: Vec<(Route, Outcome)>,
}

fn allowed(policy: &HostPolicy, r: Route) -> bool {
    policy.executions.contains(&r.exec) && policy.egresses.contains(&r.egress)
}

/// The rung above `from` that the policy allows, trying a stronger *execution* on the same egress
/// first (a browser is cheaper than a residential proxy and fixes JS interstitials), then a
/// stronger egress. Never returns a route already tried.
fn escalation(policy: &HostPolicy, from: Route, tried: &[(Route, Outcome)]) -> Option<Route> {
    let execs = [Execution::Http, Execution::FlareSolverr, Execution::Browser];
    let egresses = [
        Egress::Direct,
        Egress::Datacentre,
        Egress::Tor,
        Egress::Residential,
    ];
    let fresh = |r: Route| allowed(policy, r) && !tried.iter().any(|(t, _)| *t == r);
    for e in execs {
        let r = Route {
            exec: e,
            egress: from.egress,
        };
        if e != from.exec && fresh(r) {
            return Some(r);
        }
    }
    for g in egresses {
        for e in execs {
            let r = Route { exec: e, egress: g };
            if g != from.egress && fresh(r) {
                return Some(r);
            }
        }
    }
    None
}

/// Decide the next attempt from the classified `outcome` of an attempt on `route`.
///
/// * Success, not-found, forbidden, paywall, login, unsupported: final. A different route cannot
///   change those, and spending a proxy on them is exactly the waste this policy exists to stop.
/// * Rate limit: same route after the server's pause (bounded by `max_pause_ms`), never a new egress.
/// * Transient and timeout: same route, short back-off.
/// * Challenge and extraction-invalid: escalate to a stronger allowed route.
#[must_use]
pub fn next_route(
    policy: &HostPolicy,
    route: Route,
    outcome: Outcome,
    retry_after: Option<u64>,
    history: &History,
) -> Next {
    if history.tried.len() as u32 >= policy.max_attempts {
        return Next::Done;
    }
    let attempts_here = history.tried.iter().filter(|(r, _)| *r == route).count() as u32;
    match outcome {
        Outcome::ResolvedFulltext
        | Outcome::ResolvedMetadata
        | Outcome::NotFound
        | Outcome::Forbidden
        | Outcome::Paywalled
        | Outcome::LoginRequired
        | Outcome::Unsupported => Next::Done,
        Outcome::RateLimited => {
            let pause = Duration::from_secs(retry_after.unwrap_or(5 * (1 << attempts_here.min(4))));
            if pause > Duration::from_millis(policy.max_pause_ms) {
                Next::Done
            } else {
                Next::Retry { route, pause }
            }
        }
        Outcome::Transient | Outcome::Timeout => {
            if attempts_here >= 2 {
                Next::Done
            } else {
                Next::Retry {
                    route,
                    pause: Duration::from_millis(500 * (1 << attempts_here)),
                }
            }
        }
        Outcome::Challenge | Outcome::ExtractionInvalid => {
            match escalation(policy, route, &history.tried) {
                Some(next) => Next::Retry {
                    route: next,
                    pause: Duration::ZERO,
                },
                None => Next::Done,
            }
        }
    }
}

/// Spaces requests per host and pauses a host after a 429. Time is passed in so tests need no sleeping.
#[derive(Debug, Default)]
pub struct HostLimiter {
    state: Mutex<HashMap<String, HostState>>,
}

#[derive(Debug, Default)]
struct HostState {
    next_slot: Option<Instant>,
    paused_until: Option<Instant>,
    in_flight: usize,
    retries_used: u32,
}

impl HostLimiter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reserve a request slot on `host` at or after `now`. Returns how long to wait before sending,
    /// or `None` when the host is at its concurrency limit (the caller should queue it behind the host).
    pub fn reserve(&self, host: &str, policy: &HostPolicy, now: Instant) -> Option<Duration> {
        let mut map = self.state.lock().unwrap();
        let s = map.entry(host.to_string()).or_default();
        if s.in_flight >= policy.max_concurrency.max(1) {
            return None;
        }
        let mut at = now;
        if let Some(t) = s.next_slot {
            at = at.max(t);
        }
        if let Some(t) = s.paused_until {
            at = at.max(t);
        }
        s.next_slot = Some(at + Duration::from_millis(policy.min_interval_ms));
        s.in_flight += 1;
        Some(at.saturating_duration_since(now))
    }

    /// Release a slot taken by [`reserve`]; a 429 pauses the whole host for `pause`.
    pub fn release(&self, host: &str, now: Instant, outcome: Outcome, pause: Option<Duration>) {
        let mut map = self.state.lock().unwrap();
        let s = map.entry(host.to_string()).or_default();
        s.in_flight = s.in_flight.saturating_sub(1);
        if outcome == Outcome::RateLimited {
            let p = pause.unwrap_or(Duration::from_secs(5));
            let until = now + p;
            s.paused_until = Some(s.paused_until.map_or(until, |u| u.max(until)));
        }
    }

    /// Spend one retry from the host's run budget; `false` when it is exhausted.
    pub fn take_retry(&self, host: &str, policy: &HostPolicy) -> bool {
        let mut map = self.state.lock().unwrap();
        let s = map.entry(host.to_string()).or_default();
        if s.retries_used >= policy.retry_budget {
            return false;
        }
        s.retries_used += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obs(status: u16, body: &str) -> Observation {
        Observation {
            status: Some(status),
            content_type: Some("text/html".into()),
            body_head: body.into(),
            body_len: body.len(),
            ..Default::default()
        }
    }

    fn open_policy() -> HostPolicy {
        HostPolicy {
            executions: vec![Execution::Http, Execution::FlareSolverr, Execution::Browser],
            egresses: vec![Egress::Direct, Egress::Residential, Egress::Tor],
            max_attempts: 6,
            ..HostPolicy::default()
        }
    }

    #[test]
    fn a_200_is_not_success_until_extraction_verifies() {
        assert_eq!(
            classify(&obs(200, "<html>hello</html>")),
            Outcome::ExtractionInvalid
        );
        let mut o = obs(200, "<html>hello</html>");
        o.extraction_valid = Some(true);
        assert_eq!(classify(&o), Outcome::ResolvedFulltext);
        o.metadata_only = true;
        assert_eq!(classify(&o), Outcome::ResolvedMetadata);
        o.extraction_valid = Some(false);
        o.metadata_only = false;
        assert_eq!(classify(&o), Outcome::ExtractionInvalid);
    }

    #[test]
    fn statuses_and_bodies_map_to_distinct_outcomes() {
        assert_eq!(classify(&obs(404, "")), Outcome::NotFound);
        assert_eq!(classify(&obs(429, "")), Outcome::RateLimited);
        assert_eq!(classify(&obs(403, "Access denied")), Outcome::Forbidden);
        assert_eq!(
            classify(&obs(403, "<title>Just a moment...</title>")),
            Outcome::Challenge
        );
        assert_eq!(
            classify(&obs(503, "cf-browser-verification")),
            Outcome::Challenge
        );
        assert_eq!(
            classify(&obs(200, "<title>Just a moment...</title>")),
            Outcome::Challenge
        );
        assert_eq!(classify(&obs(500, "")), Outcome::Transient);
        assert_eq!(classify(&obs(401, "")), Outcome::LoginRequired);
        let mut o = obs(200, "Subscribe to read the full article");
        o.extraction_valid = Some(false);
        assert_eq!(classify(&o), Outcome::Paywalled);
        o.body_head = "please log in to see this".into();
        assert_eq!(classify(&o), Outcome::LoginRequired);
        let mut img = obs(200, "");
        img.content_type = Some("image/png".into());
        assert_eq!(classify(&img), Outcome::Unsupported);
        let t = Observation {
            error: Some("operation timed out".into()),
            ..Default::default()
        };
        assert_eq!(classify(&t), Outcome::Timeout);
        let r = Observation {
            error: Some("connection reset".into()),
            ..Default::default()
        };
        assert_eq!(classify(&r), Outcome::Transient);
    }

    #[test]
    fn a_403_alone_never_buys_a_proxy_even_when_the_policy_allows_one() {
        let p = open_policy();
        let h = History {
            tried: vec![(Route::DIRECT, Outcome::Forbidden)],
        };
        assert_eq!(
            next_route(&p, Route::DIRECT, Outcome::Forbidden, None, &h),
            Next::Done
        );
        for done in [
            Outcome::NotFound,
            Outcome::Paywalled,
            Outcome::LoginRequired,
            Outcome::Unsupported,
            Outcome::ResolvedFulltext,
        ] {
            let h = History {
                tried: vec![(Route::DIRECT, done)],
            };
            assert_eq!(
                next_route(&p, Route::DIRECT, done, None, &h),
                Next::Done,
                "{done:?}"
            );
        }
    }

    #[test]
    fn a_challenge_escalates_execution_before_egress_and_only_as_policy_allows() {
        // default policy: nothing stronger is allowed, so a challenge is final
        let d = HostPolicy::default();
        let h = History {
            tried: vec![(Route::DIRECT, Outcome::Challenge)],
        };
        assert_eq!(
            next_route(&d, Route::DIRECT, Outcome::Challenge, None, &h),
            Next::Done
        );

        let p = open_policy();
        let n1 = next_route(&p, Route::DIRECT, Outcome::Challenge, None, &h);
        let Next::Retry { route: r1, .. } = n1 else {
            panic!("{n1:?}")
        };
        assert_eq!(
            r1.egress,
            Egress::Direct,
            "stronger execution on the same egress comes first"
        );
        assert_ne!(r1.exec, Execution::Http);
        let h2 = History {
            tried: vec![
                (Route::DIRECT, Outcome::Challenge),
                (r1, Outcome::Challenge),
            ],
        };
        let Next::Retry { route: r2, .. } = next_route(&p, r1, Outcome::Challenge, None, &h2)
        else {
            panic!()
        };
        assert_eq!(r2.egress, Egress::Direct);
        assert!(r2 != r1 && r2.exec != Execution::Http);
        let h3 = History {
            tried: vec![
                (Route::DIRECT, Outcome::Challenge),
                (r1, Outcome::Challenge),
                (r2, Outcome::Challenge),
            ],
        };
        let Next::Retry { route: r3, .. } = next_route(&p, r2, Outcome::Challenge, None, &h3)
        else {
            panic!()
        };
        assert_ne!(r3.egress, Egress::Direct, "only now does the egress change");
        // a disallowed egress is never chosen
        let mut browser_only = HostPolicy {
            executions: vec![Execution::Http, Execution::Browser],
            egresses: vec![Egress::Direct],
            ..HostPolicy::default()
        };
        browser_only.max_attempts = 6;
        let Next::Retry { route, .. } =
            next_route(&browser_only, Route::DIRECT, Outcome::Challenge, None, &h)
        else {
            panic!()
        };
        assert_eq!(
            route,
            Route {
                exec: Execution::Browser,
                egress: Egress::Direct
            }
        );
        let hb = History {
            tried: vec![
                (Route::DIRECT, Outcome::Challenge),
                (route, Outcome::Challenge),
            ],
        };
        assert_eq!(
            next_route(&browser_only, route, Outcome::Challenge, None, &hb),
            Next::Done
        );
    }

    #[test]
    fn rate_limits_wait_on_the_same_route_and_give_up_past_the_cap() {
        let p = HostPolicy::default();
        let h = History {
            tried: vec![(Route::DIRECT, Outcome::RateLimited)],
        };
        assert_eq!(
            next_route(&p, Route::DIRECT, Outcome::RateLimited, Some(7), &h),
            Next::Retry {
                route: Route::DIRECT,
                pause: Duration::from_secs(7)
            }
        );
        assert_eq!(
            next_route(&p, Route::DIRECT, Outcome::RateLimited, Some(3600), &h),
            Next::Done
        );
        // even with residential allowed, a 429 never changes egress
        let o = open_policy();
        let Next::Retry { route, .. } =
            next_route(&o, Route::DIRECT, Outcome::RateLimited, Some(2), &h)
        else {
            panic!()
        };
        assert_eq!(route, Route::DIRECT);
    }

    #[test]
    fn transient_errors_retry_twice_then_stop_and_attempts_are_capped() {
        let p = HostPolicy::default();
        let mut h = History {
            tried: vec![(Route::DIRECT, Outcome::Transient)],
        };
        assert!(matches!(
            next_route(&p, Route::DIRECT, Outcome::Transient, None, &h),
            Next::Retry { .. }
        ));
        h.tried.push((Route::DIRECT, Outcome::Transient));
        assert_eq!(
            next_route(&p, Route::DIRECT, Outcome::Transient, None, &h),
            Next::Done
        );
        let capped = HostPolicy {
            max_attempts: 1,
            ..HostPolicy::default()
        };
        let h1 = History {
            tried: vec![(Route::DIRECT, Outcome::Transient)],
        };
        assert_eq!(
            next_route(&capped, Route::DIRECT, Outcome::Transient, None, &h1),
            Next::Done
        );
    }

    #[test]
    fn policy_defaults_are_conservative_and_overrides_match_by_domain_suffix() {
        let t = PolicyTable::from_json(r#"{"hosts":{"ncbi.nlm.nih.gov":{"min_interval_ms":340,"max_concurrency":3},"example.com":{"executions":["http","browser"]}}}"#).unwrap();
        assert_eq!(t.default.executions, vec![Execution::Http]);
        assert_eq!(t.default.egresses, vec![Egress::Direct]);
        assert_eq!(t.for_host("pmc.ncbi.nlm.nih.gov").min_interval_ms, 340);
        assert_eq!(t.for_host("PMC.NCBI.NLM.NIH.GOV").max_concurrency, 3);
        assert_eq!(t.for_host("notncbi.nlm.nih.gov.evil.test"), &t.default);
        assert_eq!(
            t.for_host("example.com").executions,
            vec![Execution::Http, Execution::Browser]
        );
        assert_eq!(
            t.for_host("example.com").egresses,
            vec![Egress::Direct],
            "unset fields keep their conservative default"
        );
        assert!(PolicyTable::from_json("{").is_err());
    }

    #[test]
    fn limiter_spaces_requests_pauses_after_429_and_bounds_concurrency() {
        let l = HostLimiter::new();
        let p = HostPolicy {
            min_interval_ms: 100,
            max_concurrency: 2,
            ..HostPolicy::default()
        };
        let t0 = Instant::now();
        assert_eq!(l.reserve("a.test", &p, t0), Some(Duration::ZERO));
        assert_eq!(
            l.reserve("a.test", &p, t0),
            Some(Duration::from_millis(100))
        );
        assert_eq!(
            l.reserve("a.test", &p, t0),
            None,
            "at the concurrency limit"
        );
        assert_eq!(
            l.reserve("b.test", &p, t0),
            Some(Duration::ZERO),
            "other hosts are independent"
        );
        l.release(
            "a.test",
            t0,
            Outcome::RateLimited,
            Some(Duration::from_secs(30)),
        );
        let w = l.reserve("a.test", &p, t0).unwrap();
        assert!(
            w >= Duration::from_secs(30),
            "paused for the Retry-After: {w:?}"
        );
    }

    #[test]
    fn retry_budget_is_per_host() {
        let l = HostLimiter::new();
        let p = HostPolicy {
            retry_budget: 2,
            ..HostPolicy::default()
        };
        assert!(l.take_retry("a.test", &p) && l.take_retry("a.test", &p));
        assert!(!l.take_retry("a.test", &p));
        assert!(l.take_retry("b.test", &p));
    }

    #[test]
    fn route_labels_and_costs_order_the_rungs() {
        assert_eq!(Route::DIRECT.label(), "http/direct");
        assert_eq!(
            Route {
                exec: Execution::Browser,
                egress: Egress::Residential
            }
            .label(),
            "browser/residential"
        );
        assert!(
            Route::DIRECT.cost()
                < Route {
                    exec: Execution::Browser,
                    egress: Egress::Direct
                }
                .cost()
        );
        assert!(
            Route {
                exec: Execution::Http,
                egress: Egress::Residential
            }
            .cost()
                > Route::DIRECT.cost()
        );
    }
}
