// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Validation of untrusted on-disk names. Metadata is read back from disk and
//! may have been tampered with, so every filename taken from it is checked
//! before it is joined onto an entry directory.

use std::path::{Component, Path};

/// Accepts exactly one relative filename of the form `body.<...>.bin`.
/// Rejects separators (both `/` and `\`), `..`, roots and prefixes.
pub(crate) fn safe_body_file_name(body_file: &str) -> bool {
    if !body_file.starts_with("body.") || !body_file.ends_with(".bin") || body_file.contains('\\') {
        return false;
    }
    let mut components = Path::new(body_file).components();
    // Reject parent/root/prefix traversal on every OS: exactly one Normal component.
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

/// Accepts a non-empty lowercase hex string. Generated keys are the 16-digit
/// hex form of `stable_cache_hash`, so `..`, `/`, `\` and uppercase are refused
/// and a key can never address a path outside the cache root.
pub(crate) fn safe_entry_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}
