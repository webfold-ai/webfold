//! Post-action verification: what an act's own check concluded, at the level the caller asked for.
//!
//! Pure and bus-free on purpose. The session takes the snapshots from the live tree; this module
//! only decides what they prove, so every verdict is unit-testable with no desktop at all.

use crate::agent::{ActionKind, Verification, Verify};

/// The text window [`crate::actuate::probe`] reads back. A longer text cannot be compared in
/// full, so a readback of it is reported as unverifiable rather than as a mismatch.
pub const READBACK_CHAR_LIMIT: usize = 200;

/// What one element looked like at one moment, as far as the accessibility bus exposes it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub states: Vec<String>,
    pub text: Option<String>,
    pub value: Option<f64>,
    /// Selection children by name, in the object's own index order.
    pub selection: Vec<String>,
}

/// Decides what an act proved.
///
/// - `Verify::None` never checks anything.
/// - `fill` and `setvalue` are checked by reading the text back, at both `Final` and `Strict`.
/// - Every other kind has no readback. `Final` reports the evidence and claims nothing. `Strict`
///   compares the target's before and after snapshots, and reports `passed: false` when they are
///   identical. That is evidence the target did not change, not proof the action failed: a click
///   can open a window somewhere else.
/// - `Strict` with nothing to compare against, or with a readback that cannot be done, is a
///   failed check, never a pass.
pub fn judge(
    level: Verify,
    kind: ActionKind,
    requested_text: Option<&str>,
    before: Option<&Snapshot>,
    after: Option<&Snapshot>,
) -> Verification {
    if level == Verify::None {
        return verification(level, "none", None, "verification disabled by the caller");
    }
    let unverifiable = |method: &str, reason: &str| {
        // Strict treats "could not check" as a failure. Final only reports it.
        let passed = (level == Verify::Strict).then_some(false);
        verification(level, method, passed, reason)
    };

    if let (ActionKind::Fill | ActionKind::SetValue, Some(wanted)) = (kind, requested_text) {
        if wanted.chars().count() > READBACK_CHAR_LIMIT {
            return unverifiable(
                "readback-truncated",
                &format!(
                    "the text is longer than the {READBACK_CHAR_LIMIT}-character readback window"
                ),
            );
        }
        let Some(after) = after else {
            return unverifiable(
                "readback",
                "the element could not be read back after the act",
            );
        };
        let matched = after.text.as_deref() == Some(wanted);
        return verification(
            level,
            "readback",
            Some(matched),
            if matched {
                "the text read back equal to the requested text"
            } else {
                "the text read back differs from the requested text"
            },
        );
    }

    if level == Verify::Strict {
        let (Some(before), Some(after)) = (before, after) else {
            return unverifiable(
                "target-state-change",
                "the target could not be snapshotted on both sides of the act",
            );
        };
        let changed = before != after;
        return verification(
            level,
            "target-state-change",
            Some(changed),
            if changed {
                "the target's states, text, value or selection changed"
            } else {
                "the target looks identical after the act; this is not proof the act failed, since its effect may be elsewhere"
            },
        );
    }

    verification(
        level,
        "evidence-only",
        None,
        "no readback applies to this kind; see the evidence",
    )
}

fn verification(level: Verify, method: &str, passed: Option<bool>, reason: &str) -> Verification {
    Verification {
        level,
        method: method.to_string(),
        passed,
        reason: reason.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(text: Option<&str>, states: &[&str]) -> Snapshot {
        Snapshot {
            states: states.iter().map(|s| s.to_string()).collect(),
            text: text.map(str::to_string),
            value: None,
            selection: vec![],
        }
    }

    #[test]
    fn none_never_checks_and_says_so() {
        let v = judge(
            Verify::None,
            ActionKind::Fill,
            Some("x"),
            None,
            Some(&snap(Some("x"), &[])),
        );
        assert_eq!(v.method, "none");
        assert_eq!(v.passed, None);
    }

    #[test]
    fn fill_is_read_back_and_a_disagreement_is_a_failure_at_final() {
        let before = snap(Some(""), &["sensitive"]);
        let agree = judge(
            Verify::Final,
            ActionKind::Fill,
            Some("hello"),
            Some(&before),
            Some(&snap(Some("hello"), &["sensitive"])),
        );
        assert_eq!(agree.method, "readback");
        assert_eq!(agree.passed, Some(true));

        let disagree = judge(
            Verify::Final,
            ActionKind::Fill,
            Some("hello"),
            Some(&before),
            Some(&snap(Some("helo"), &["sensitive"])),
        );
        assert_eq!(disagree.passed, Some(false));
    }

    #[test]
    fn setvalue_reads_back_the_same_way_as_fill() {
        let v = judge(
            Verify::Final,
            ActionKind::SetValue,
            Some("42"),
            None,
            Some(&snap(Some("42"), &[])),
        );
        assert_eq!(v.method, "readback");
        assert_eq!(v.passed, Some(true));
    }

    #[test]
    fn final_reports_a_kind_with_no_readback_as_unverified_not_as_success() {
        let v = judge(
            Verify::Final,
            ActionKind::Click,
            None,
            Some(&snap(None, &["sensitive"])),
            Some(&snap(None, &["sensitive", "armed"])),
        );
        assert_eq!(v.method, "evidence-only");
        assert_eq!(v.passed, None, "final must not claim a click succeeded");
    }

    #[test]
    fn strict_passes_when_the_target_changed_and_fails_when_it_did_not() {
        let before = snap(None, &["sensitive"]);
        let changed = judge(
            Verify::Strict,
            ActionKind::Click,
            None,
            Some(&before),
            Some(&snap(None, &["sensitive", "checked"])),
        );
        assert_eq!(changed.method, "target-state-change");
        assert_eq!(changed.passed, Some(true));

        let unchanged = judge(
            Verify::Strict,
            ActionKind::Click,
            None,
            Some(&before),
            Some(&before.clone()),
        );
        assert_eq!(unchanged.passed, Some(false));
        assert!(unchanged.reason.contains("not proof"));
    }

    #[test]
    fn strict_without_both_snapshots_fails_closed() {
        let v = judge(
            Verify::Strict,
            ActionKind::Perform,
            None,
            None,
            Some(&snap(None, &[])),
        );
        assert_eq!(v.passed, Some(false));
    }

    #[test]
    fn strict_fill_whose_text_cannot_be_read_back_fails_closed_and_final_only_reports_it() {
        let long = "x".repeat(READBACK_CHAR_LIMIT + 1);
        let strict = judge(
            Verify::Strict,
            ActionKind::Fill,
            Some(&long),
            None,
            Some(&snap(Some("x"), &[])),
        );
        assert_eq!(strict.method, "readback-truncated");
        assert_eq!(strict.passed, Some(false));

        let final_level = judge(
            Verify::Final,
            ActionKind::Fill,
            Some(&long),
            None,
            Some(&snap(Some("x"), &[])),
        );
        assert_eq!(final_level.passed, None);
    }
}
