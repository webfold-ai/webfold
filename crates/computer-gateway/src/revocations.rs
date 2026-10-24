//! Push notification for revocations.
//!
//! Streams re-check their token on a timer, which bounds how long a revoked token keeps a viewer
//! connected to `reauth_interval_ms`. That is the backstop. This is the fast path: every Computer
//! has a counter that the revoke handlers bump after the revocation is in effect, and every open
//! stream of that Computer waits on it, so a revoked stream is closed in the time it takes to wake a
//! task, not at the next tick.
//!
//! The notification carries no information (no token id, no reason): a woken stream simply
//! re-validates its own token against the Computer, which is the only authority. A missed or
//! spurious wake-up therefore cannot close a stream that should stay open or keep one that should
//! close.

use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::watch;

/// Per-Computer revocation counters.
#[derive(Debug, Default)]
pub struct Revocations {
    map: Mutex<HashMap<String, watch::Sender<u64>>>,
}

impl Revocations {
    /// A receiver for a Computer's counter. It is marked as changed, so the first wait returns at
    /// once: the stream re-validates right after subscribing and a revocation that landed between
    /// authentication and subscription cannot be missed.
    pub fn subscribe(&self, computer: &str) -> watch::Receiver<u64> {
        let mut m = self.map.lock().unwrap_or_else(|p| p.into_inner());
        // Counters nobody listens to are dropped, so the table is bounded by the open streams.
        m.retain(|_, tx| tx.receiver_count() > 0);
        let tx = m
            .entry(computer.to_string())
            .or_insert_with(|| watch::channel(0).0);
        let mut rx = tx.subscribe();
        rx.mark_changed();
        rx
    }

    /// Wakes every stream of `computer` so it re-validates now. Returns how many were listening.
    pub fn notify(&self, computer: &str) -> usize {
        let m = self.map.lock().unwrap_or_else(|p| p.into_inner());
        m.get(computer).map_or(0, |tx| {
            tx.send_modify(|n| *n = n.wrapping_add(1));
            tx.receiver_count()
        })
    }

    /// Computers with at least one listener.
    pub fn watched(&self) -> usize {
        let m = self.map.lock().unwrap_or_else(|p| p.into_inner());
        m.values().filter(|tx| tx.receiver_count() > 0).count()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_notification_wakes_only_that_computers_listeners() {
        let r = Revocations::default();
        let (mut a, mut b) = (r.subscribe("a"), r.subscribe("b"));
        a.changed().await.unwrap(); // the initial mark
        b.changed().await.unwrap();
        assert_eq!(r.notify("a"), 1);
        a.changed().await.unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(50), b.changed())
                .await
                .is_err()
        );
        assert_eq!(r.notify("nobody"), 0);
    }

    #[tokio::test]
    async fn the_table_forgets_computers_nobody_watches() {
        let r = Revocations::default();
        drop(r.subscribe("a"));
        let _keep = r.subscribe("b");
        assert_eq!(r.watched(), 1);
        assert_eq!(
            r.map.lock().unwrap().len(),
            1,
            "a was pruned by the next subscribe"
        );
        assert_eq!(r.notify("a"), 0);
    }
}
