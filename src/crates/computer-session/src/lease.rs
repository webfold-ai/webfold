//! Leases: a Computer nobody uses is reaped, so a client that crashed cannot hold the host's
//! memory forever.
//!
//! Adapted from `drumsd-core/src/lease.rs` (Drums Labs, Apache-2.0; see `NOTICE`).
//!
//! * `idle_timeout_s`: reaped when nothing used it for this long.
//! * `ttl_s`: reaped this long after it was created, used or not.
//!
//! `None` (or 0 in a request) means no limit of that kind. Times are epoch seconds so that a
//! lease persisted in the journal still means the same thing after a restart:
//! [`evaluate_record`] decides, from the persisted record alone, whether it ran out.

use crate::journal::{ComputerRecord, RecordState};
use serde::{Deserialize, Serialize};

/// An idle timeout and a TTL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lease {
    /// Seconds without use before it runs out.
    pub idle_timeout_s: Option<f64>,
    /// Seconds after creation before it runs out.
    pub ttl_s: Option<f64>,
}

/// Why a lease ran out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expiry {
    /// `ttl_s` elapsed since creation.
    Ttl,
    /// `idle_timeout_s` elapsed since last use.
    Idle,
}

impl Expiry {
    /// Stable string for logs and metrics.
    pub fn as_str(self) -> &'static str {
        match self {
            Expiry::Ttl => "ttl",
            Expiry::Idle => "idle",
        }
    }
}

/// A request's override: absent -> the default; 0 or less -> no limit; otherwise the value.
/// A default of 0 or less (or a non-finite value) is no limit.
pub fn pick(req: Option<f64>, default: Option<f64>) -> Option<f64> {
    let ok = |x: &f64| x.is_finite() && *x > 0.0;
    match req {
        None => default.filter(ok),
        Some(x) if !ok(&x) => None,
        Some(x) => Some(x),
    }
}

impl Lease {
    /// Applies a request's overrides to the daemon's defaults.
    pub fn resolve(idle: Option<f64>, ttl: Option<f64>, default: Lease) -> Lease {
        Lease {
            idle_timeout_s: pick(idle, default.idle_timeout_s),
            ttl_s: pick(ttl, default.ttl_s),
        }
    }

    /// Why the lease ran out at `now`, given when the object was created and last used. A
    /// last-used time before creation counts from creation.
    pub fn expired(&self, created: f64, last_used: f64, now: f64) -> Option<Expiry> {
        if self.ttl_s.is_some_and(|t| now - created >= t) {
            return Some(Expiry::Ttl);
        }
        if self
            .idle_timeout_s
            .is_some_and(|i| now - last_used.max(created) >= i)
        {
            return Some(Expiry::Idle);
        }
        None
    }

    /// When it runs out if it is not used again (epoch seconds), or `None`.
    pub fn expires_at(&self, created: f64, last_used: f64) -> Option<f64> {
        let a = self.ttl_s.map(|t| created + t);
        let b = self.idle_timeout_s.map(|i| last_used.max(created) + i);
        match (a, b) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        }
    }
}

/// Which persisted records' leases ran out at `now` (epoch seconds), and why. Only records that
/// can still be reaped are considered: `Running`, and `Down`/`Quarantined` ones whose leftovers
/// are still around; `Closed` and the transient states are left to the owner of the operation.
pub fn evaluate_record(rec: &ComputerRecord, now: f64) -> Option<Expiry> {
    match rec.state {
        RecordState::Running
        | RecordState::Down
        | RecordState::Unverified
        | RecordState::Quarantined => rec.lease.expired(rec.created, rec.last_used, now),
        RecordState::Starting | RecordState::Closing | RecordState::Closed => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::journal::Journal;

    #[test]
    fn overrides_defaults_and_off() {
        let d = Lease {
            idle_timeout_s: Some(1800.0),
            ttl_s: None,
        };
        assert_eq!(Lease::resolve(None, None, d), d);
        assert_eq!(
            Lease::resolve(Some(60.0), Some(600.0), d),
            Lease {
                idle_timeout_s: Some(60.0),
                ttl_s: Some(600.0)
            }
        );
        assert_eq!(
            Lease::resolve(Some(0.0), None, d),
            Lease::default(),
            "0 turns the default off"
        );
        assert_eq!(
            Lease::resolve(
                None,
                None,
                Lease {
                    idle_timeout_s: Some(0.0),
                    ttl_s: None
                }
            )
            .idle_timeout_s,
            None
        );
        assert_eq!(pick(Some(f64::NAN), Some(5.0)), None);
        assert_eq!(pick(None, Some(f64::INFINITY)), None);
    }

    #[test]
    fn idle_counts_from_the_last_use_and_ttl_from_creation() {
        let l = Lease {
            idle_timeout_s: Some(60.0),
            ttl_s: Some(3600.0),
        };
        assert_eq!(l.expired(1000.0, 1000.0, 1059.0), None);
        assert_eq!(l.expired(1000.0, 1000.0, 1060.0), Some(Expiry::Idle));
        assert_eq!(
            l.expired(1000.0, 1050.0, 1100.0),
            None,
            "used at 1050: idle until 1110"
        );
        assert_eq!(
            l.expired(1000.0, 4590.0, 4600.0),
            Some(Expiry::Ttl),
            "busy, but its time is up"
        );
        assert_eq!(l.expires_at(1000.0, 1050.0), Some(1110.0));
        assert_eq!(Lease::default().expired(0.0, 0.0, 1e12), None);
        assert_eq!(Lease::default().expires_at(0.0, 0.0), None);
        assert_eq!(l.expired(1000.0, 0.0, 1059.0), None);
    }

    #[test]
    fn a_persisted_lease_still_expires_after_a_restart() {
        let d = tempfile::tempdir().unwrap();
        let lease = Lease {
            idle_timeout_s: Some(60.0),
            ttl_s: Some(600.0),
        };
        {
            let j = Journal::open(d.path()).unwrap();
            let mut r = ComputerRecord::starting("c1", 1000.0, lease);
            r.state = RecordState::Running;
            r.last_used = 1030.0;
            j.put_computer(&r).unwrap();
            let mut s = ComputerRecord::starting("c2", 1000.0, lease);
            s.state = RecordState::Starting;
            j.put_computer(&s).unwrap();
        }
        // a new process, a later wall clock: the lease comes from disk, not from memory
        let j = Journal::open(d.path()).unwrap();
        let c1 = j.get_computer("c1").unwrap().unwrap();
        assert_eq!(c1.lease, lease);
        assert_eq!(evaluate_record(&c1, 1089.0), None);
        assert_eq!(evaluate_record(&c1, 1090.0), Some(Expiry::Idle));
        assert_eq!(evaluate_record(&c1, 1600.0), Some(Expiry::Ttl));
        // an operation in the middle of something is not reaped from under it
        let c2 = j.get_computer("c2").unwrap().unwrap();
        assert_eq!(evaluate_record(&c2, 1e9), None);
    }
}
