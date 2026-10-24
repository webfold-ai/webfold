//! L1 bounded arena allocator (`SPEC.md` §3.2, PLAN.md M2.3).
//!
//! `SPEC.md` §3.2: "L1 MUST tokenize acquired markup into a bounded-memory
//! arena." This module is that bound, independent of the tokenizer's own
//! stack-depth bound (`proof/WebfoldViewArena.lean`, M2.2): a fixed
//! `capacity` set at construction, refused once reached, and refused again
//! once the arena is explicitly `close`d — no allocation after free.

/// Errors from [`Arena::alloc`].
#[derive(Debug, PartialEq, Eq)]
pub enum ArenaError {
    /// The arena already holds `capacity` entries; refused, not truncated
    /// or overwritten.
    CapacityExceeded,
    /// The arena was closed; no further allocation is permitted.
    Closed,
}

impl std::fmt::Display for ArenaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CapacityExceeded => write!(f, "arena capacity exceeded"),
            Self::Closed => write!(f, "arena is closed; no allocation after free"),
        }
    }
}

impl std::error::Error for ArenaError {}

/// A bounded-memory arena: hands out slots up to a fixed `capacity`, indexed
/// by allocation order, and refuses every allocation once `close`d.
pub struct Arena<T> {
    slots: Vec<T>,
    capacity: usize,
    closed: bool,
}

impl<T> Arena<T> {
    /// An empty arena that will refuse its `(capacity + 1)`-th allocation.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            slots: Vec::with_capacity(capacity),
            capacity,
            closed: false,
        }
    }

    /// Allocate `value`, returning its index. Refuses once `len() ==
    /// capacity()` (bounded) or once the arena is closed (no-alloc-after-free)
    /// — never truncates, overwrites, or grows past the declared bound.
    pub fn alloc(&mut self, value: T) -> Result<usize, ArenaError> {
        if self.closed {
            return Err(ArenaError::Closed);
        }
        if self.slots.len() >= self.capacity {
            return Err(ArenaError::CapacityExceeded);
        }
        let index = self.slots.len();
        self.slots.push(value);
        Ok(index)
    }

    /// Read back a previously allocated value. `None` for an out-of-range
    /// index — never a panic, never a wrapped/aliased read.
    pub fn get(&self, index: usize) -> Option<&T> {
        self.slots.get(index)
    }

    /// Close the arena: every subsequent [`Arena::alloc`] call fails with
    /// [`ArenaError::Closed`]. Irreversible — there is no `reopen`.
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// Whether the arena is closed.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Live entry count.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether the arena holds no entries.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The declared bound, fixed at construction.
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alloc_succeeds_up_to_declared_capacity() {
        let mut arena = Arena::with_capacity(3);
        assert_eq!(arena.alloc("a").unwrap(), 0);
        assert_eq!(arena.alloc("b").unwrap(), 1);
        assert_eq!(arena.alloc("c").unwrap(), 2);
        assert_eq!(arena.len(), 3);
    }

    #[test]
    fn alloc_refuses_past_declared_bound() {
        let mut arena = Arena::with_capacity(2);
        arena.alloc(1).unwrap();
        arena.alloc(2).unwrap();
        let err = arena
            .alloc(3)
            .expect_err("a third alloc must be refused at capacity 2");
        assert_eq!(err, ArenaError::CapacityExceeded);
        assert_eq!(arena.len(), 2, "a refused alloc must not grow the arena");
    }

    #[test]
    fn alloc_refuses_after_close_even_under_capacity() {
        let mut arena: Arena<u32> = Arena::with_capacity(10);
        arena.alloc(1).unwrap();
        arena.close();
        let err = arena
            .alloc(2)
            .expect_err("no allocation after close, regardless of remaining capacity");
        assert_eq!(err, ArenaError::Closed);
        assert_eq!(arena.len(), 1);
    }

    #[test]
    fn get_reads_back_allocated_values_and_none_out_of_range() {
        let mut arena = Arena::with_capacity(2);
        let i = arena.alloc(99).unwrap();
        assert_eq!(arena.get(i), Some(&99));
        assert_eq!(arena.get(5), None);
    }

    #[test]
    fn zero_capacity_arena_refuses_its_first_alloc() {
        let mut arena: Arena<u8> = Arena::with_capacity(0);
        let err = arena
            .alloc(1)
            .expect_err("capacity 0 must refuse immediately");
        assert_eq!(err, ArenaError::CapacityExceeded);
        assert!(arena.is_empty());
    }
}
