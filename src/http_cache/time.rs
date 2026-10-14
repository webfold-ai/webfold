// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Clock, unique-suffix and stable-hash helpers for the on-disk store.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static UNIQUE_SUFFIX_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 64-bit FNV-1a. Moli used `FxHasher`; FNV-1a is std-only and its output is
/// fixed across Rust versions, which matters because the value names files on disk.
pub(crate) fn stable_cache_hash(input: &str) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    input.as_bytes().iter().fold(OFFSET_BASIS, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(PRIME)
    })
}

pub(crate) fn unique_suffix() -> String {
    let now = unix_now_nanos();
    let counter = UNIQUE_SUFFIX_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{now}-{counter}", std::process::id())
}

pub(crate) fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn unix_now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}
