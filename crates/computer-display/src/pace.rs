//! The frame-rate cap as a token bucket.
//!
//! `max_fps` is the rate at which the bucket refills and `burst` how many updates may go out
//! back to back after a quiet moment. A cap that allowed exactly one update per `1 / max_fps` made
//! a keystroke wait up to 33 ms (at 30 per second) whenever the previous update was recent, even
//! though the connection had been nearly idle. With a burst, an isolated change is sent at once and
//! the sustained rate is still bounded by `max_fps`.

use std::time::{Duration, Instant};

/// A token bucket measured in updates.
#[derive(Clone, Debug)]
pub(crate) struct Pacer {
    tokens: f64,
    capacity: f64,
    per_second: f64,
    at: Instant,
}

impl Pacer {
    /// A full bucket: `max_fps` refills per second, up to `burst` stored (at least 1).
    pub(crate) fn new(max_fps: u32, burst: u32, now: Instant) -> Self {
        let capacity = f64::from(burst.max(1));
        Self {
            tokens: capacity,
            capacity,
            per_second: f64::from(max_fps.clamp(1, 1000)),
            at: now,
        }
    }

    fn refill(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.at).as_secs_f64();
        self.at = now.max(self.at);
        self.tokens = (self.tokens + dt * self.per_second).min(self.capacity);
    }

    /// How long until an update may be sent (zero when one may go now).
    pub(crate) fn wait(&mut self, now: Instant) -> Duration {
        self.refill(now);
        if self.tokens >= 1.0 {
            Duration::ZERO
        } else {
            // Round up to a whole microsecond so waking at the deadline finds the token there.
            Duration::from_secs_f64((1.0 - self.tokens) / self.per_second)
                + Duration::from_micros(1)
        }
    }

    /// Spends one token for an update that is being sent.
    pub(crate) fn spend(&mut self, now: Instant) {
        self.refill(now);
        self.tokens = (self.tokens - 1.0).max(0.0);
    }

    /// Changes the rate and the burst without forgetting what is stored (capped to the new burst).
    pub(crate) fn reconfigure(&mut self, max_fps: u32, burst: u32) {
        self.capacity = f64::from(burst.max(1));
        self.per_second = f64::from(max_fps.clamp(1, 1000));
        self.tokens = self.tokens.min(self.capacity);
    }

    /// The gap between updates when the bucket is empty.
    pub(crate) fn interval(&self) -> Duration {
        Duration::from_secs_f64(1.0 / self.per_second)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_bucket_sends_at_once_and_bursts_then_paces() {
        let t0 = Instant::now();
        let mut p = Pacer::new(10, 3, t0);
        for _ in 0..3 {
            assert_eq!(p.wait(t0), Duration::ZERO);
            p.spend(t0);
        }
        let w = p.wait(t0);
        assert!(
            w >= Duration::from_millis(100) && w < Duration::from_millis(101),
            "{w:?}"
        );
        // After the wait there is a token again.
        assert_eq!(p.wait(t0 + w), Duration::ZERO);
    }

    #[test]
    fn the_sustained_rate_never_exceeds_max_fps() {
        let t0 = Instant::now();
        let mut p = Pacer::new(30, 3, t0);
        let mut now = t0;
        let mut sent = 0u32;
        // One simulated second of a client that always has something to send.
        while now.duration_since(t0) < Duration::from_secs(1) {
            let w = p.wait(now);
            now += w;
            if now.duration_since(t0) >= Duration::from_secs(1) {
                break;
            }
            p.spend(now);
            sent += 1;
        }
        assert!(
            (30..=33).contains(&sent),
            "{sent} updates in a second at 30/s with burst 3"
        );
    }

    #[test]
    fn the_rate_and_burst_can_change_while_running() {
        let t0 = Instant::now();
        let mut p = Pacer::new(10, 5, t0);
        p.reconfigure(100, 2);
        // The stored tokens were cut to the new burst.
        p.spend(t0);
        p.spend(t0);
        let w = p.wait(t0);
        assert!(
            w >= Duration::from_millis(10) && w < Duration::from_millis(11),
            "{w:?}"
        );
        assert_eq!(p.interval(), Duration::from_millis(10));
        // And a higher burst does not conjure tokens.
        p.reconfigure(100, 50);
        assert!(p.wait(t0) > Duration::ZERO);
    }

    #[test]
    fn the_bucket_refills_only_up_to_the_burst() {
        let t0 = Instant::now();
        let mut p = Pacer::new(30, 2, t0);
        p.spend(t0);
        p.spend(t0);
        let later = t0 + Duration::from_secs(60);
        assert_eq!(p.wait(later), Duration::ZERO);
        p.spend(later);
        p.spend(later);
        assert!(
            p.wait(later) > Duration::ZERO,
            "a long idle must not store more than the burst"
        );
    }
}
