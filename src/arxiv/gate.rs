//! Politeness gate arithmetic for the arXiv client.
//!
//! arXiv asks API clients to wait about three seconds between requests. The async side (a
//! `tokio` mutex and sleep) lives in `arxiv::client`. The arithmetic is pure, so it is tested here.

use std::time::{Duration, Instant};

/// How long to wait before the next request, given when the last one started.
///
/// Zero when there was no previous request or the interval has already passed. Overflow in
/// `last + min_interval` is treated as "no wait" rather than a panic.
#[must_use]
pub fn wait_for(last: Option<Instant>, now: Instant, min_interval: Duration) -> Duration {
    match last {
        None => Duration::ZERO,
        Some(t) => t
            .checked_add(min_interval)
            .map_or(Duration::ZERO, |next| next.saturating_duration_since(now)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_request_does_not_wait() {
        assert_eq!(
            wait_for(None, Instant::now(), Duration::from_secs(3)),
            Duration::ZERO
        );
    }

    #[test]
    fn request_inside_the_interval_waits_for_the_rest_of_it() {
        let t0 = Instant::now();
        let now = t0 + Duration::from_millis(1_000);
        assert_eq!(
            wait_for(Some(t0), now, Duration::from_secs(3)),
            Duration::from_millis(2_000)
        );
    }

    #[test]
    fn request_after_the_interval_does_not_wait() {
        let t0 = Instant::now();
        let now = t0 + Duration::from_secs(5);
        assert_eq!(
            wait_for(Some(t0), now, Duration::from_secs(3)),
            Duration::ZERO
        );
    }

    #[test]
    fn zero_interval_never_waits() {
        let t0 = Instant::now();
        assert_eq!(wait_for(Some(t0), t0, Duration::ZERO), Duration::ZERO);
    }
}
