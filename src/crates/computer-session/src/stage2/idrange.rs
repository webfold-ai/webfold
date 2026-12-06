//! Per-session subuid/subgid ranges: allocated at admission, recorded on the session's journal
//! record, reclaimed when the session is reaped.
//!
//! Adapted from `drumsd-linux/src/idrange.rs` (Drums Labs, Apache-2.0; see `NOTICE`): the parse of
//! `/etc/subuid` + `/etc/subgid` delegations (`delegations`), the rule that a range is usable only if
//! it is delegated as a uid range AND a gid range (`pool`), and the lowest-free-base pick
//! (`pick`). The allocator around them (owner-keyed, idempotent, adopt-on-restart, a typed
//! exhaustion) is this crate's own; drumsd derives "held" from a scan of slot directories, here the
//! journal records are the source of truth.
//!
//! A range is held from `alloc` until `release`. A Quarantined or Down session keeps holding its
//! range until its leftovers are reaped, so a range is never handed to a new session while files
//! owned by its ids may still exist.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::sync::{Mutex, MutexGuard};

/// First base of the pool (the conventional first delegation in `/etc/subuid`).
pub const SUBID_BASE: u32 = 100_000;
/// Width of one session's range.
pub const SUBID_COUNT: u32 = 65_536;

/// A session's host uid/gid range: ids `base..base+count`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdRange {
    /// First host id.
    pub base: u32,
    /// Width.
    pub count: u32,
}

/// No free range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exhausted {
    /// Ranges the host delegates.
    pub capacity: usize,
    /// Ranges held right now.
    pub held: usize,
}

impl fmt::Display for Exhausted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "no free subuid/subgid range: {} of {} held",
            self.held, self.capacity
        )
    }
}

/// `(start, count)` of every `user:start:count` line of an `/etc/subuid` or `/etc/subgid` text.
pub fn delegations(text: &str, user: &str) -> Vec<(u64, u64)> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.trim().split(':').collect();
            if f.len() == 3 && f[0] == user {
                Some((f[1].parse().ok()?, f[2].parse().ok()?))
            } else {
                None
            }
        })
        .collect()
}

fn covered(d: &[(u64, u64)], base: u64, count: u64) -> bool {
    d.iter().any(|&(s, c)| s <= base && base + count <= s + c)
}

/// The range bases `SUBID_BASE + i*SUBID_COUNT` that `user` may map as uids AND as gids, in order.
pub fn pool(subuid: &str, subgid: &str, user: &str) -> Vec<u32> {
    let (u, g) = (delegations(subuid, user), delegations(subgid, user));
    let mut v = vec![];
    let mut b = u64::from(SUBID_BASE);
    let w = u64::from(SUBID_COUNT);
    while b + w <= u64::from(u32::MAX) {
        if !covered(&u, b, w) || !covered(&g, b, w) {
            break;
        }
        match u32::try_from(b) {
            Ok(x) => v.push(x),
            Err(_) => break,
        }
        b += w;
    }
    v
}

/// The lowest base of `pool` that is not in `held`.
pub fn pick(pool: &[u32], held: &BTreeSet<u32>) -> Option<u32> {
    pool.iter().copied().find(|b| !held.contains(b))
}

/// The allocator.
pub struct IdRanges {
    pool: Vec<u32>,
    held: Mutex<BTreeMap<String, u32>>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl IdRanges {
    /// An allocator over an explicit pool of bases.
    pub fn new(pool: Vec<u32>) -> Self {
        Self {
            pool,
            held: Mutex::new(BTreeMap::new()),
        }
    }

    /// The pool this host delegates to `user` in `/etc/subuid` and `/etc/subgid`. An empty
    /// delegation is an error: a session is never given an id range the host did not delegate.
    pub fn from_host(user: &str) -> io::Result<Self> {
        let sub = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        let pool = pool(&sub("/etc/subuid"), &sub("/etc/subgid"), user);
        if pool.is_empty() {
            return Err(io::Error::other(format!(
                "/etc/subuid and /etc/subgid delegate no {SUBID_COUNT}-wide range at {SUBID_BASE} to {user}"
            )));
        }
        Ok(Self::new(pool))
    }

    /// How many ranges the pool has.
    pub fn capacity(&self) -> usize {
        self.pool.len()
    }

    /// How many are held.
    pub fn held(&self) -> usize {
        locked(&self.held).len()
    }

    /// Allocates a range to `owner`. Idempotent: an owner that already holds one gets it back.
    pub fn alloc(&self, owner: &str) -> Result<IdRange, Exhausted> {
        let mut h = locked(&self.held);
        if let Some(b) = h.get(owner) {
            return Ok(IdRange {
                base: *b,
                count: SUBID_COUNT,
            });
        }
        let taken: BTreeSet<u32> = h.values().copied().collect();
        match pick(&self.pool, &taken) {
            Some(base) => {
                h.insert(owner.to_string(), base);
                Ok(IdRange {
                    base,
                    count: SUBID_COUNT,
                })
            }
            None => Err(Exhausted {
                capacity: self.pool.len(),
                held: h.len(),
            }),
        }
    }

    /// Re-holds the range a journal record names (startup adoption). `false` if the base is not in
    /// this host's pool or another owner holds it: the record's range is then not trusted.
    pub fn adopt(&self, owner: &str, base: u32) -> bool {
        let mut h = locked(&self.held);
        if !self.pool.contains(&base) {
            return false;
        }
        if h.iter().any(|(o, b)| *b == base && o != owner) {
            return false;
        }
        h.insert(owner.to_string(), base);
        true
    }

    /// Gives `owner`'s range back. `false` if it held none (idempotent).
    pub fn release(&self, owner: &str) -> bool {
        locked(&self.held).remove(owner).is_some()
    }

    /// The range `owner` holds.
    pub fn of(&self, owner: &str) -> Option<IdRange> {
        locked(&self.held).get(owner).map(|b| IdRange {
            base: *b,
            count: SUBID_COUNT,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const SUB: &str = "root:100000:196608\nalice:1000:5\n";

    #[test]
    fn pool_needs_both_uid_and_gid_delegation() {
        assert_eq!(pool(SUB, SUB, "root"), vec![100_000, 165_536, 231_072]);
        // gid delegation covers only two ranges: the pool is the intersection.
        let g = "root:100000:131072\n";
        assert_eq!(pool(SUB, g, "root"), vec![100_000, 165_536]);
        assert!(pool(SUB, "", "root").is_empty());
        assert!(pool(SUB, SUB, "bob").is_empty());
    }

    #[test]
    fn allocation_is_distinct_idempotent_and_reclaimed() {
        let r = IdRanges::new(vec![100_000, 165_536]);
        let a = r.alloc("a").unwrap();
        let b = r.alloc("b").unwrap();
        assert_ne!(a.base, b.base);
        assert_eq!(r.alloc("a").unwrap(), a, "same owner, same range");
        assert!(r.release("a"));
        assert!(!r.release("a"), "release is idempotent");
        assert_eq!(r.alloc("c").unwrap(), a, "the reclaimed range is reused");
    }

    #[test]
    fn exhaustion_is_typed() {
        let r = IdRanges::new(vec![100_000]);
        r.alloc("a").unwrap();
        let e = r.alloc("b").unwrap_err();
        assert_eq!(
            e,
            Exhausted {
                capacity: 1,
                held: 1
            }
        );
        assert!(IdRanges::new(vec![]).alloc("a").is_err());
    }

    #[test]
    fn adopt_refuses_foreign_and_contested_bases() {
        let r = IdRanges::new(vec![100_000, 165_536]);
        assert!(!r.adopt("a", 999), "not in the pool");
        assert!(r.adopt("a", 100_000));
        assert!(!r.adopt("b", 100_000), "held by another");
        assert!(r.adopt("a", 100_000), "re-adopting your own is fine");
        assert_eq!(r.alloc("b").unwrap().base, 165_536);
    }
}
