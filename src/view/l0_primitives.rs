//! L0 core primitives (`SPEC.md` §3.1, PLAN.md M2.1): raw-byte folding on
//! `apeiron`, content-addressed storage on `apeiron::map::hashtrinity::Table`. No parsing,
//! no layout, no script execution — see `AGENTS.md` §1.2's downward-only
//! layer rule.
//!
//! `apeiron::map::hashtrinity::Table::get` trusts its 64-bit fold as identity (a 2⁻⁶⁴
//! chance of a wrong hit on a genuine coordinate collision between two
//! distinct keys); `Table::get_exact` additionally compares the stored key,
//! so a collision returns `None` instead of someone else's value. L0's own
//! `get` MUST use `get_exact`, never the bare `get` — that is the
//! collision-detection invariant this module exists to hold (PLAN.md M2.1's
//! negative mutation control: "ignore key collisions on insert").

use apeiron::map::hashtrinity::{Coord, Table};

/// A content-addressed key: the original bytes plus their `apeiron`-folded
/// coordinate. Two distinct byte strings MAY fold to the same coordinate; an
/// `L0Store` keeps the original bytes so that collision is still detectable,
/// not silently aliased.
#[derive(Clone, Eq, PartialEq)]
pub struct ContentKey(Vec<u8>);

impl ContentKey {
    /// Address `bytes` via hashtrinity's `Coord` for `[u8]` (the apeiron raw-byte fold; SPEC.md §3.1's
    /// raw-byte/hash operation).
    pub fn new(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }
}

impl Coord for ContentKey {
    fn coord(&self) -> u64 {
        <[u8] as Coord>::coord(self.0.as_slice())
    }
}

/// L0's content-addressed store: a `apeiron::map::hashtrinity::Table` keyed by `K`, with a
/// collision-safe read path. `K` is generic (rather than hardcoded to
/// `ContentKey`) so the collision invariant below can be exercised directly
/// against a key type built to collide on demand, without waiting on a real
/// 64-bit fold collision.
pub struct L0Store<K, V>
where
    K: Coord + Eq,
{
    table: Table<K, V>,
}

impl<K, V> Default for L0Store<K, V>
where
    K: Coord + Eq,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> L0Store<K, V>
where
    K: Coord + Eq,
{
    /// An empty store.
    pub fn new() -> Self {
        Self {
            table: Table::new(),
        }
    }

    /// Insert `value` under `key`, replacing whatever was previously there.
    pub fn insert(&mut self, key: K, value: V) {
        self.table.insert_with(key, value, |new, _old| new);
    }

    /// Collision-safe lookup. Uses `Table::get_exact`, which compares the
    /// stored key rather than trusting the folded coordinate alone — the
    /// invariant this module holds (see module doc).
    pub fn get(&self, key: &K) -> Option<&V> {
        self.table.get_exact(key)
    }

    /// The number of live entries.
    pub fn len(&self) -> usize {
        self.table.len()
    }

    /// Whether the store holds no entries.
    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_then_get_round_trips() {
        let mut store = L0Store::new();
        let key = ContentKey::new(b"hello world");
        store.insert(key.clone(), 42u32);
        assert_eq!(store.get(&key), Some(&42));
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn absent_key_reads_as_none() {
        let store: L0Store<ContentKey, u32> = L0Store::new();
        assert_eq!(store.get(&ContentKey::new(b"absent")), None);
        assert!(store.is_empty());
    }

    #[test]
    fn distinct_content_updates_the_same_key_by_content_not_identity() {
        let mut store = L0Store::new();
        let a = ContentKey::new(b"same bytes");
        let b = ContentKey::new(b"same bytes");
        store.insert(a, 1u32);
        store.insert(b, 2u32);
        assert_eq!(store.get(&ContentKey::new(b"same bytes")), Some(&2));
        assert_eq!(store.len(), 1, "equal-content keys are one entry, not two");
    }

    /// A key type engineered to collide: `coord()` ignores `tag` entirely, so
    /// two `CollidingKey`s with different tags always fold to the same
    /// coordinate while remaining unequal under `Eq`. This is the only way to
    /// exercise a genuine coordinate collision deterministically — a real
    /// 64-bit `apeiron::fold::fold_bytes` collision is not something a unit
    /// test can construct by brute force.
    #[derive(Clone, Eq, PartialEq)]
    struct CollidingKey {
        tag: u8,
    }

    impl Coord for CollidingKey {
        fn coord(&self) -> u64 {
            // Every instance folds to the same coordinate, regardless of `tag`.
            0xC011_1DE0_C011_1DE0
        }
    }

    #[test]
    fn collision_detection_invariant_distinguishes_colliding_keys() {
        let mut store = L0Store::new();
        let key_a = CollidingKey { tag: 1 };
        let key_b = CollidingKey { tag: 2 };

        store.insert(key_a.clone(), "value-a");
        // `key_b` was never inserted, but shares `key_a`'s coordinate. A
        // collision-safe lookup MUST distinguish it from `key_a`, not return
        // `key_a`'s value.
        assert_eq!(
            store.get(&key_b),
            None,
            "a coordinate collision must not return a different key's value"
        );
        assert_eq!(
            store.get(&key_a),
            Some(&"value-a"),
            "the originally-inserted colliding key must still read back correctly"
        );
    }
}
