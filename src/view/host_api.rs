//! L4 host-embedding API — open()/close() lifecycle (`SPEC.md` §3.5, PLAN.md M0.1).
//!
//! `HostApi` is the only surface a host application links against to acquire and
//! release a document handle. It does not expose L0-L3 internals (`AcquiredDocument`
//! carries no `webfold`/`superdocuments` types); those land in M0.2-M0.4.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

/// A host-visible document handle. Constructed only by [`HostApi::open`].
///
/// `valid` reflects whether the handle passed [`HostApi::open`]'s acquisition
/// validation (SPEC.md L4 host-embedding: a host application must be able to tell
/// a real, registered document from a rejected one). A handle is never valid before
/// registration and is invalidated by [`HostApi::close`].
#[derive(Debug)]
pub struct AcquiredDocument {
    id: u64,
    valid: bool,
}

impl AcquiredDocument {
    /// Returns true if this handle currently refers to an open, registered document.
    pub fn is_valid(&self) -> bool {
        self.valid
    }

    /// The handle's opaque identity. Stable for the handle's lifetime; not reused
    /// after `close()` (see `next_id`'s monotonic counter in [`HostApi`]).
    pub fn id(&self) -> u64 {
        self.id
    }
}

/// Errors from the L4 host-embedding lifecycle.
#[derive(Debug, PartialEq, Eq)]
pub enum HostApiError {
    /// `open()` was called with zero-byte content — not an openable document.
    EmptyDocument,
    /// `close()` was called with a handle that never validated (see `AcquiredDocument::is_valid`).
    InvalidHandle,
    /// `close()` was called with a handle whose id is not (or no longer) registered.
    AlreadyClosed,
}

impl std::fmt::Display for HostApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyDocument => write!(f, "cannot open a zero-byte document"),
            Self::InvalidHandle => write!(f, "handle failed validation, refusing to close it"),
            Self::AlreadyClosed => write!(f, "handle is not registered (already closed?)"),
        }
    }
}

impl std::error::Error for HostApiError {}

/// The host-embedding entry point. One `HostApi` tracks every currently-open
/// document handle for a host process; `open_count()` is the leak-check counter
/// M0.1's negative control and the E2E leak gate (`TEST-PLAN.md` §E2E) both read.
pub struct HostApi {
    registry: Mutex<HashMap<u64, ()>>,
    next_id: AtomicU64,
    open_count: AtomicUsize,
}

impl Default for HostApi {
    fn default() -> Self {
        Self::new()
    }
}

impl HostApi {
    pub fn new() -> Self {
        Self {
            registry: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(0),
            open_count: AtomicUsize::new(0),
        }
    }

    /// Open a document handle over `bytes`.
    ///
    /// Validates the content before registering the handle: a zero-byte document is
    /// not openable, so `valid` on the returned handle reflects real acquisition
    /// state, never a hardcoded `true`. Only a validated handle is registered and
    /// counted in `open_count()`.
    pub fn open(&self, bytes: &[u8]) -> AcquiredDocument {
        let valid = !bytes.is_empty();
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if valid {
            self.registry
                .lock()
                .expect("registry poisoned")
                .insert(id, ());
            self.open_count.fetch_add(1, Ordering::SeqCst);
        }
        AcquiredDocument { id, valid }
    }

    /// Close a document handle, releasing its registry slot.
    ///
    /// Refuses an invalid handle outright (it was never registered — nothing to
    /// leak). Refuses a handle whose id is not present in the registry (double
    /// close). On success, decrements `open_count()` so a host that opens N
    /// documents and closes all N leaves zero open handles behind — the explicit
    /// counter this task's Drop-or-counter leak-check requirement asks for.
    pub fn close(&self, handle: AcquiredDocument) -> Result<(), HostApiError> {
        if !handle.valid {
            return Err(HostApiError::InvalidHandle);
        }
        let removed = self
            .registry
            .lock()
            .expect("registry poisoned")
            .remove(&handle.id)
            .is_some();
        if !removed {
            return Err(HostApiError::AlreadyClosed);
        }
        self.open_count.fetch_sub(1, Ordering::SeqCst);
        // `handle` is consumed here (by value) — dropping it is what "closed" means;
        // there is no reuse path that would need its `valid` flag flipped in place.
        Ok(())
    }

    /// Number of currently-open, registered document handles.
    pub fn open_count(&self) -> usize {
        self.open_count.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_close_lifecycle_leaves_no_open_handles() {
        let api = HostApi::new();
        let handle = api.open(b"<html><body>hello</body></html>");
        assert!(handle.is_valid());
        assert_eq!(api.open_count(), 1);

        api.close(handle).expect("close a validly-opened handle");
        assert_eq!(api.open_count(), 0, "close() must leave no leaked state");
    }

    #[test]
    fn open_with_empty_bytes_produces_invalid_handle_and_does_not_register() {
        let api = HostApi::new();
        let handle = api.open(&[]);
        assert!(
            !handle.is_valid(),
            "an empty document must not validate as an open handle"
        );
        assert_eq!(
            api.open_count(),
            0,
            "an invalid handle must never be counted as open"
        );
    }

    #[test]
    fn close_rejects_an_invalid_handle() {
        let api = HostApi::new();
        let handle = api.open(&[]);
        let err = api
            .close(handle)
            .expect_err("closing an invalid handle must fail");
        assert_eq!(err, HostApiError::InvalidHandle);
    }

    #[test]
    fn close_rejects_a_double_close() {
        let api = HostApi::new();
        let handle = api.open(b"content");
        let id = handle.id();
        api.close(handle).expect("first close");
        // Rebuild a second handle claiming the same, now-unregistered id to exercise
        // the double-close path without unsafe field access.
        let dangling = AcquiredDocument { id, valid: true };
        let err = api
            .close(dangling)
            .expect_err("closing an already-removed id must fail");
        assert_eq!(err, HostApiError::AlreadyClosed);
    }

    #[test]
    fn many_open_close_cycles_never_leak_a_handle() {
        let api = HostApi::new();
        for _ in 0..50 {
            let handle = api.open(b"cycle content");
            api.close(handle).expect("close");
        }
        assert_eq!(api.open_count(), 0);
    }
}
