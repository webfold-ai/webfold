//! `webfold-exad` — scaffold for the exa-d-class derived-state engine.
//!
//! This crate is empty of engine logic by owner decision. It exists so that:
//!
//! * the webfold workspace has a named home for the engine, with a Cargo.toml
//!   that any future adapter (CocoIndex integration, S3 walker, manifest
//!   bridge, fragment-completeness gate) can extend without a fresh crate
//!   layout, and
//! * the standing-rule policy from Part 3b §10.2 of the WEBFOLD-SEARCH
//!   architecture doc is recorded in `AGENTS.md` and mechanically enforced
//!   inside the crate's own test suite.
//!
//! See [`webfold-exad::AGENTS_POLICY`] for the policy text this crate ships
//! with, and `tests/guard_no_banned_deps.rs` for the mechanical enforcement.

#![doc(html_root_url = "https://docs.rs/webfold-exad/0.0.0")]

/// The standing-rule policy this crate enforces.
///
/// The body is a plain string, not a typed document, because this scaffold
/// has no dependencies of its own (see `AGENTS.md`); keeping the policy as a
/// string constant lets the mechanical-guard test assert that the text is
/// present without pulling in a parser.
///
/// The same policy lives in human-readable form in `webfold-exad/AGENTS.md`.
pub const AGENTS_POLICY: &str =
    "no serde_json in our adapter code; no reqwest (use Ptyktos/transport); Rust only; no new repos";

/// Trivial public item.
///
/// Empty-of-engine-logic scaffold: there is one and only one public item in
/// the crate today, so that `cargo check -p webfold-exad` and the
/// mechanical-guard test have something real to type-check, and so a future
/// commit that adds the first adapter can extend the surface in a single
/// reviewable diff.
pub fn scaffold_marker() -> &'static str {
    "webfold-exad scaffold (no engine logic; see AGENTS.md)"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaffold_marker_is_non_empty_and_names_the_crate() {
        let s = scaffold_marker();
        assert!(!s.is_empty(), "scaffold marker must be non-empty");
        assert!(
            s.contains("webfold-exad"),
            "scaffold marker must name the crate, got: {s}"
        );
    }

    #[test]
    fn policy_constant_mentions_both_bans() {
        // Smoke test for the policy text: if this test goes red after a
        // rewrite of AGENTS_POLICY, the human-readable AGENTS.md almost
        // certainly needs the same edit (the two are the same policy in two
        // forms).
        assert!(
            AGENTS_POLICY.contains("serde_json"),
            "policy must mention the serde_json ban, got: {AGENTS_POLICY}"
        );
        assert!(
            AGENTS_POLICY.contains("reqwest"),
            "policy must mention the reqwest ban, got: {AGENTS_POLICY}"
        );
    }
}
