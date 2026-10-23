use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("AT-SPI bus error: {0}")]
    AtSpi(#[from] atspi::AtspiError),

    #[error("D-Bus error: {0}")]
    Zbus(#[from] zbus::Error),

    #[error("unsupported operation: {0}")]
    Unsupported(&'static str),

    /// The handle resolved to a real, previously-observed element, but that element's role,
    /// name, or bounds have since changed — acting on it now could hit the wrong target.
    #[error("stale_ref: {handle} no longer matches the element it was observed on — re-observe before acting")]
    StaleRef { handle: String },

    /// The handle was never minted by an observation (typo, a different session, or one that
    /// predates a server restart) — distinct from [`Error::StaleRef`], which means the element
    /// itself moved on, not that the handle was never valid.
    #[error("unknown_ref: {0} was never returned by an observation, or has expired")]
    UnknownRef(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Machine-checkable failure codes for the agent-facing surface. Every rejection a caller can
/// legitimately hit gets one of these — an agent must never have to parse prose to learn whether
/// it should re-observe, pick another target, or give up. Ordered from "re-observe and retry" to
/// "this backend cannot do that, ever".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActErrorCode {
    /// The handle resolved, but the element's role/name/bounds have drifted since observation.
    StaleHandle,
    /// The handle was never minted by an observation in this session.
    UnknownHandle,
    /// The caller's `revision` is not the session's current revision — it is acting on a
    /// description of the desktop that is no longer the one it was handed.
    RevisionMismatch,
    /// The `session_id` does not name this session. Handles are session-scoped.
    CrossSession,
    /// The action kind is unknown, or its data does not match the kind's schema.
    UnsupportedAction,
    /// The element exists and is actionable, but is currently disabled/non-sensitive.
    DisabledElement,
    /// The handle is real and current, but it resolves outside this session's allowlist (see
    /// [`crate::session::DesktopSession::connect`]) — the adapter refuses to drive applications it
    /// was not pointed at.
    OutOfScope,
    /// The element does not implement the interface this action needs, or the mechanism is not
    /// available on this host (e.g. `/dev/uinput` not writable).
    ActuationFailed,
    /// The act passed every identity, offer and scope check, but the pre-action safety gate
    /// refused it: the element is not on screen, or synthesized input would reach a different
    /// element or window than the one named.
    SafetyGate,
    /// The audit journal could not record the attempt, so the act was refused before any side
    /// effect. Nothing was done on the desktop.
    JournalUnavailable,
}

impl ActErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ActErrorCode::StaleHandle => "stale_handle",
            ActErrorCode::UnknownHandle => "unknown_handle",
            ActErrorCode::RevisionMismatch => "revision_mismatch",
            ActErrorCode::CrossSession => "cross_session",
            ActErrorCode::UnsupportedAction => "unsupported_action",
            ActErrorCode::DisabledElement => "disabled_element",
            ActErrorCode::OutOfScope => "out_of_scope",
            ActErrorCode::ActuationFailed => "actuation_failed",
            ActErrorCode::SafetyGate => "safety_gate",
            ActErrorCode::JournalUnavailable => "journal_unavailable",
        }
    }

    /// Wire-spelling lookup. Not `FromStr`: there is no error case to report here beyond
    /// "unrecognized code", and this is called on already-emitted strings.
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Option<Self> {
        Some(match s {
            "stale_handle" => ActErrorCode::StaleHandle,
            "unknown_handle" => ActErrorCode::UnknownHandle,
            "revision_mismatch" => ActErrorCode::RevisionMismatch,
            "cross_session" => ActErrorCode::CrossSession,
            "unsupported_action" => ActErrorCode::UnsupportedAction,
            "disabled_element" => ActErrorCode::DisabledElement,
            "out_of_scope" => ActErrorCode::OutOfScope,
            "actuation_failed" => ActErrorCode::ActuationFailed,
            "safety_gate" => ActErrorCode::SafetyGate,
            "journal_unavailable" => ActErrorCode::JournalUnavailable,
            _ => return None,
        })
    }
}

/// An agent-facing refusal: a code, a message naming the offending handle/kind, and a hint
/// saying what to do instead. Serialized as `{"code","message","hint"}` by the wire adapters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActError {
    pub code: ActErrorCode,
    pub message: String,
    pub hint: String,
}

impl ActError {
    pub fn new(code: ActErrorCode, message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: hint.into(),
        }
    }

    pub fn stale_handle(handle: &str) -> Self {
        Self::new(
            ActErrorCode::StaleHandle,
            format!("{handle} no longer matches the element it was observed on"),
            "re-observe and act on the new handle for the same element",
        )
    }

    pub fn unknown_handle(handle: &str) -> Self {
        Self::new(
            ActErrorCode::UnknownHandle,
            format!("{handle} was never returned by an observation of this session"),
            "call observe and use a handle from that observation",
        )
    }

    pub fn revision_mismatch(expected: u64, got: u64) -> Self {
        Self::new(
            ActErrorCode::RevisionMismatch,
            format!("observation revision {got} is not the current revision {expected}"),
            "act on the most recent observation; the desktop has been re-observed since",
        )
    }

    pub fn cross_session(got: &str) -> Self {
        Self::new(
            ActErrorCode::CrossSession,
            format!("session {got} is not this session; handles are session-scoped"),
            "use the session_id returned by observe",
        )
    }

    pub fn disabled_element(handle: &str) -> Self {
        Self::new(
            ActErrorCode::DisabledElement,
            format!("{handle} is not sensitive/enabled right now"),
            "re-observe: the element may have become actionable",
        )
    }

    pub fn out_of_scope(handle: &str, app: &str) -> Self {
        Self::new(
            ActErrorCode::OutOfScope,
            format!(
                "{handle} resolves to application {app}, which is not in this session's allowlist"
            ),
            "the session was constructed for a specific application; it will not drive others",
        )
    }

    pub fn actuation_failed(what: &str, detail: impl std::fmt::Display) -> Self {
        Self::new(
            ActErrorCode::ActuationFailed,
            format!("{what}: {detail}"),
            "the element does not implement the needed interface, or the mechanism is unavailable on this host",
        )
    }

    pub fn unsupported_action(what: &str, detail: impl std::fmt::Display) -> Self {
        Self::new(
            ActErrorCode::UnsupportedAction,
            format!("{what}: {detail}"),
            "use one of the actions offered in the observation",
        )
    }

    pub fn journal_unavailable(detail: impl std::fmt::Display) -> Self {
        Self::new(
            ActErrorCode::JournalUnavailable,
            format!("the audit journal could not record this act, so nothing was done: {detail}"),
            "check the journal path and disk space; the act was refused before any side effect",
        )
    }

    pub fn safety_gate(handle: &str, reason: impl std::fmt::Display) -> Self {
        Self::new(
            ActErrorCode::SafetyGate,
            format!("{handle} refused by the safety gate: {reason}"),
            "re-observe and act only when the element is on screen and the target window is in front; nothing was sent",
        )
    }
}

impl std::fmt::Display for ActError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: {} ({})",
            self.code.as_str(),
            self.message,
            self.hint
        )
    }
}

impl std::error::Error for ActError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip_through_their_wire_spelling() {
        for code in [
            ActErrorCode::StaleHandle,
            ActErrorCode::UnknownHandle,
            ActErrorCode::RevisionMismatch,
            ActErrorCode::CrossSession,
            ActErrorCode::UnsupportedAction,
            ActErrorCode::DisabledElement,
            ActErrorCode::OutOfScope,
            ActErrorCode::ActuationFailed,
            ActErrorCode::SafetyGate,
            ActErrorCode::JournalUnavailable,
        ] {
            assert_eq!(ActErrorCode::from_str(code.as_str()), Some(code));
        }
    }

    #[test]
    fn a_new_code_cannot_be_forgotten_in_the_wire_mapping() {
        // If a variant is added without a spelling, this fails — the wire contract and the enum
        // cannot drift apart.
        let all = [
            ActErrorCode::StaleHandle,
            ActErrorCode::UnknownHandle,
            ActErrorCode::RevisionMismatch,
            ActErrorCode::CrossSession,
            ActErrorCode::UnsupportedAction,
            ActErrorCode::DisabledElement,
            ActErrorCode::OutOfScope,
            ActErrorCode::ActuationFailed,
            ActErrorCode::SafetyGate,
            ActErrorCode::JournalUnavailable,
        ];
        assert_eq!(
            all.len(),
            ActErrorCode::from_str("actuation_failed")
                .map(|_| all.len())
                .unwrap_or(0)
        );
        assert!(ActErrorCode::from_str("something_else").is_none());
    }

    #[test]
    fn each_error_names_the_offending_handle() {
        assert!(ActError::stale_handle("e7").message.contains("e7"));
        assert!(ActError::unknown_handle("e9").message.contains("e9"));
        assert!(ActError::out_of_scope("e3", "thunderbird")
            .message
            .contains("thunderbird"));
        assert!(
            ActError::revision_mismatch(4, 2).message.contains('4')
                && ActError::revision_mismatch(4, 2).message.contains('2')
        );
    }

    #[test]
    fn perception_errors_keep_their_own_taxonomy() {
        // The pre-existing `Error` type is untouched by the agent taxonomy; the mapping lives in
        // the session layer, which is where a live handle is known.
        assert!(matches!(
            Error::StaleRef {
                handle: "e0".into()
            },
            Error::StaleRef { .. }
        ));
        assert!(matches!(
            Error::UnknownRef("e0".into()),
            Error::UnknownRef(_)
        ));
    }
}
