//! Where the time of a create goes: named phases in the order they ran.
//!
//! Every backend that can say where its create time went fills one of these while it creates, at
//! the cost of one clock read per phase, and hands it out through [`Instance::create_timings`]
//! (crate::Instance::create_timings). The create benchmark prints them; an operator chasing a
//! slow start can read them from a live instance.

use std::time::{Duration, Instant};

/// Phases of one create, each with the time it took (not the time since the start).
#[derive(Clone, Debug, Default)]
pub struct CreateTimings {
    /// `(phase, duration)` in execution order.
    pub phases: Vec<(&'static str, Duration)>,
}

impl CreateTimings {
    /// The duration of the named phase, zero if it did not run.
    pub fn get(&self, name: &str) -> Duration {
        self.phases
            .iter()
            .filter(|(n, _)| *n == name)
            .map(|(_, d)| *d)
            .sum()
    }

    /// Sum of every phase.
    pub fn total(&self) -> Duration {
        self.phases.iter().map(|(_, d)| *d).sum()
    }
}

/// Attributes the time since its last mark to a phase.
#[derive(Debug)]
pub struct Stopwatch {
    last: Instant,
    out: CreateTimings,
}

impl Default for Stopwatch {
    fn default() -> Self {
        Self::new()
    }
}

impl Stopwatch {
    /// Starts now.
    pub fn new() -> Self {
        Self {
            last: Instant::now(),
            out: CreateTimings::default(),
        }
    }

    /// Ends the current phase under `name` and starts the next.
    pub fn mark(&mut self, name: &'static str) {
        let now = Instant::now();
        self.out.phases.push((name, now - self.last));
        self.last = now;
    }

    /// The phases so far.
    pub fn finish(self) -> CreateTimings {
        self.out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn phases_add_up_and_repeat_names_sum() {
        let mut w = Stopwatch::new();
        std::thread::sleep(Duration::from_millis(5));
        w.mark("a");
        std::thread::sleep(Duration::from_millis(5));
        w.mark("b");
        w.mark("a");
        let t = w.finish();
        assert_eq!(t.phases.len(), 3);
        assert!(t.get("a") >= Duration::from_millis(5));
        assert!(t.get("b") >= Duration::from_millis(5));
        assert_eq!(t.get("zzz"), Duration::ZERO);
        assert_eq!(t.total(), t.get("a") + t.get("b"));
    }
}
