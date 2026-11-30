use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use crate::node::{IdentityHash, NodeRef};

/// What a handle resolves back to: the live D-Bus address to re-query, and the fingerprint
/// it must still match for the handle to be considered current.
#[derive(Debug, Clone)]
pub struct RefEntry {
    pub node_ref: NodeRef,
    pub identity: IdentityHash,
}

/// The session-lifetime store behind every handle a [`crate::Perception`] hands out. Handles
/// are minted, never reused or evicted: two observations of the same live element get two
/// distinct handles, each checked independently against the identity captured when *it* was
/// minted. That's a deliberate simplicity trade — an MCP server process lives for one agent
/// session, not indefinitely, so unbounded growth here is a known, accepted limit rather than
/// a reason to add LRU eviction this crate doesn't otherwise need.
#[derive(Debug, Default)]
pub struct RefRegistry {
    next: AtomicU64,
    entries: Mutex<HashMap<String, RefEntry>>,
}

impl RefRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, node_ref: NodeRef, identity: IdentityHash) -> String {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        let handle = format!("e{n}");
        self.entries
            .lock()
            .unwrap()
            .insert(handle.clone(), RefEntry { node_ref, identity });
        handle
    }

    pub fn resolve(&self, handle: &str) -> Option<RefEntry> {
        self.entries.lock().unwrap().get(handle).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::Bounds;

    fn identity() -> IdentityHash {
        let node_ref = NodeRef {
            bus_name: ":1.0".into(),
            object_path: "/x".into(),
        };
        IdentityHash::compute(
            &node_ref,
            "push button",
            "Open",
            Some(&Bounds {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            }),
        )
    }

    #[test]
    fn register_mints_increasing_handles() {
        let registry = RefRegistry::new();
        let node_ref = NodeRef {
            bus_name: ":1.0".into(),
            object_path: "/x".into(),
        };
        let a = registry.register(node_ref.clone(), identity());
        let b = registry.register(node_ref, identity());
        assert_eq!(a, "e0");
        assert_eq!(b, "e1");
    }

    #[test]
    fn resolve_returns_none_for_unknown_handle() {
        let registry = RefRegistry::new();
        assert!(registry.resolve("e999").is_none());
    }

    #[test]
    fn resolve_returns_the_registered_entry() {
        let registry = RefRegistry::new();
        let node_ref = NodeRef {
            bus_name: ":1.0".into(),
            object_path: "/x".into(),
        };
        let handle = registry.register(node_ref.clone(), identity());
        let entry = registry
            .resolve(&handle)
            .expect("registered handle resolves");
        assert_eq!(entry.node_ref.bus_name, node_ref.bus_name);
        assert_eq!(entry.identity, identity());
    }
}
