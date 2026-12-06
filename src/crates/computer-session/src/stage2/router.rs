//! The pool router: send a session request to the pool that owns it.
//!
//! Shape adapted from `drums-pool` (Drums Labs, Apache-2.0; see `NOTICE`): one front door over
//! several named pools, a request placed on exactly one of them, and an explicit refusal when none
//! can take it. drums-pool routes over HTTP to remote drumsd hosts and places by headroom; here a
//! pool is an in-process [`ComputerBackend`] and ownership is a rule over (segment, image class).
//! Nothing of drums-pool's code is used; the HTTP front, health polling, queueing and failover are
//! **not** part of this module.
//!
//! * A pool owns a request when its segment set contains the request's segment and its image-class
//!   set contains the request's image class. An empty set owns everything on that axis, so a pool
//!   with two empty sets is the catch-all.
//! * Pools are tried in the order given; the first owner wins. That order is the tie-break and is
//!   part of the configuration.
//! * A request nobody owns is refused with [`RefusedReason::NoPoolOwns`](crate::RefusedReason).
//! * Once a session exists it belongs to the pool that created it (the journal record names it);
//!   it is never moved to another pool.

use crate::backend::ComputerBackend;
use crate::placement::Placement;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Which requests a pool owns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PoolRule {
    /// The pool's name (recorded on every session it creates).
    pub name: String,
    /// Segments owned; empty: any.
    pub segments: BTreeSet<String>,
    /// Image classes owned; empty: any.
    pub image_classes: BTreeSet<String>,
}

impl PoolRule {
    /// A rule for `name` over the given segments and image classes (empty slice: any).
    pub fn new(name: &str, segments: &[&str], image_classes: &[&str]) -> Self {
        Self {
            name: name.to_string(),
            segments: segments.iter().map(|s| (*s).to_string()).collect(),
            image_classes: image_classes.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    /// Does this pool own `p`?
    pub fn owns(&self, p: &Placement) -> bool {
        let on = |set: &BTreeSet<String>, v: &Option<String>| {
            set.is_empty() || v.as_ref().is_some_and(|v| set.contains(v))
        };
        on(&self.segments, &p.segment) && on(&self.image_classes, &p.image_class)
    }
}

/// Why a router could not be built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouterError(pub String);

impl std::fmt::Display for RouterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "pool router: {}", self.0)
    }
}

impl std::error::Error for RouterError {}

/// The named pools, in routing order.
#[derive(Clone)]
pub struct PoolRouter {
    pools: Vec<(PoolRule, Arc<dyn ComputerBackend>)>,
}

impl PoolRouter {
    /// A router over `pools`. Names must be non-empty, `[A-Za-z0-9_-]`, and unique: the name is
    /// persisted on session records and must identify one pool.
    pub fn new(pools: Vec<(PoolRule, Arc<dyn ComputerBackend>)>) -> Result<Self, RouterError> {
        let mut seen = BTreeSet::new();
        for (r, _) in &pools {
            let ok = !r.name.is_empty()
                && r.name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !ok {
                return Err(RouterError(format!("bad pool name {:?}", r.name)));
            }
            if !seen.insert(r.name.clone()) {
                return Err(RouterError(format!("duplicate pool name {:?}", r.name)));
            }
        }
        if pools.is_empty() {
            return Err(RouterError("no pools".into()));
        }
        Ok(Self { pools })
    }

    /// The first pool that owns `p`: its name and backend. `None`: nobody owns it.
    pub fn route(&self, p: &Placement) -> Option<(&str, Arc<dyn ComputerBackend>)> {
        self.pools
            .iter()
            .find(|(r, _)| r.owns(p))
            .map(|(r, b)| (r.name.as_str(), b.clone()))
    }

    /// The backend of the pool called `name` (a session's owning pool, from its record).
    pub fn backend(&self, name: &str) -> Option<Arc<dyn ComputerBackend>> {
        self.pools
            .iter()
            .find(|(r, _)| r.name == name)
            .map(|(_, b)| b.clone())
    }

    /// The pool names, in routing order.
    pub fn names(&self) -> Vec<&str> {
        self.pools.iter().map(|(r, _)| r.name.as_str()).collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn ownership_is_a_conjunction_and_empty_means_any() {
        let r = PoolRule::new("eu-desk", &["eu"], &["desktop"]);
        assert!(r.owns(&Placement::new("eu", "desktop")));
        assert!(!r.owns(&Placement::new("us", "desktop")));
        assert!(!r.owns(&Placement::new("eu", "browser")));
        assert!(
            !r.owns(&Placement::default()),
            "absent is not owned by a restricted rule"
        );
        assert!(PoolRule::new("any", &[], &[]).owns(&Placement::default()));
        assert!(PoolRule::new("eu", &["eu"], &[]).owns(&Placement::new("eu", "x")));
    }
}
