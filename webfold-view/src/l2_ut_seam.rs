//! L2 UT-seam client (`SPEC.md` §5, PLAN.md M2.5).
//!
//! Contract-only: this module defines the seam's interface and a fallible
//! client that calls through it. It MUST NOT depend on Lucas's incoming
//! universal-translation layer's internals (`SPEC.md` §5.3) — only the
//! documented seam contract (§5.5): given a script and a DOM snapshot,
//! return a mutation list or an error. `SPEC.md` §3.3: "L2 MUST treat every
//! UT-seam call as fallible; a UT-seam error MUST NOT crash L1 or L0." This
//! client never converts an error into a synthetic success.

/// A DOM mutation the UT-seam reports after executing a script. Opaque at
/// this layer — L2 dispatches it, it does not interpret the payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mutation {
    /// The DOM node this mutation targets.
    pub node_id: u64,
    /// The mutation operation, as reported by the seam.
    pub op: String,
}

/// A snapshot of DOM state passed to the UT-seam alongside a script
/// (`SPEC.md` §5.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomSnapshot {
    /// Node identities visible to the script at call time.
    pub nodes: Vec<u64>,
}

/// Errors the UT-seam contract may report (`SPEC.md` §5.5). `webfold-view`
/// MUST surface these to its caller, never absorb them into a synthetic
/// success (PLAN.md M2.5's negative mutation control).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UtSeamError {
    /// The seam implementation reported a script execution failure.
    ScriptError(String),
    /// The seam call did not complete within its timeout.
    Timeout,
    /// The seam is not connected or available (`SPEC.md` §5.4: L2 work MAY
    /// proceed against the documented contract before UT itself lands).
    Unavailable,
}

impl std::fmt::Display for UtSeamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ScriptError(msg) => write!(f, "UT-seam script error: {msg}"),
            Self::Timeout => write!(f, "UT-seam call timed out"),
            Self::Unavailable => write!(f, "UT-seam is not available"),
        }
    }
}

impl std::error::Error for UtSeamError {}

/// The UT-seam contract (`SPEC.md` §5.5): given a script and a DOM snapshot,
/// return a mutation list or an error. Implemented by whatever transport
/// reaches Lucas's universal-translation layer once it is pushed;
/// `webfold-view` depends only on this trait, never on UT internals
/// (`SPEC.md` §5.3).
pub trait UtSeam {
    /// Execute `script` against `snapshot`, returning the resulting
    /// mutation list or the seam's error.
    fn execute(&self, script: &str, snapshot: &DomSnapshot) -> Result<Vec<Mutation>, UtSeamError>;
}

/// L2's UT-seam client: a thin, fallible wrapper over any [`UtSeam`]
/// implementation. No retry, no fallback, no error suppression — every call
/// through it returns the seam's own `Result` unchanged.
pub struct UtSeamClient<S: UtSeam> {
    seam: S,
}

impl<S: UtSeam> UtSeamClient<S> {
    /// Build a client over a concrete seam implementation.
    pub fn new(seam: S) -> Self {
        Self { seam }
    }

    /// Dispatch `script` against `snapshot` through the seam. The seam's
    /// error is surfaced verbatim on failure — never converted to `Ok(())`
    /// or any other synthetic success (PLAN.md M2.5, `SPEC.md` §3.3).
    pub fn dispatch(
        &self,
        script: &str,
        snapshot: &DomSnapshot,
    ) -> Result<Vec<Mutation>, UtSeamError> {
        self.seam.execute(script, snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A UT-seam test double (`TEST-PLAN.md` §E2E: "a mock UT-seam
    /// implementation in the test harness returns a known mutation list for
    /// a known script") — not production code; UT itself is not pushed yet
    /// (`SPEC.md` §5.1), so this is the only way to exercise the documented
    /// contract today.
    struct FakeSeam {
        result: Result<Vec<Mutation>, UtSeamError>,
    }

    impl UtSeam for FakeSeam {
        fn execute(
            &self,
            _script: &str,
            _snapshot: &DomSnapshot,
        ) -> Result<Vec<Mutation>, UtSeamError> {
            self.result.clone()
        }
    }

    fn snapshot() -> DomSnapshot {
        DomSnapshot {
            nodes: vec![1, 2, 3],
        }
    }

    #[test]
    fn dispatch_returns_the_seams_mutation_list_on_success() {
        let mutations = vec![Mutation {
            node_id: 1,
            op: "set-text".into(),
        }];
        let client = UtSeamClient::new(FakeSeam {
            result: Ok(mutations.clone()),
        });
        assert_eq!(client.dispatch("script", &snapshot()), Ok(mutations));
    }

    #[test]
    fn dispatch_surfaces_a_script_error_not_a_silent_success() {
        let client = UtSeamClient::new(FakeSeam {
            result: Err(UtSeamError::ScriptError("ReferenceError: x".into())),
        });
        let result = client.dispatch("script", &snapshot());
        assert_eq!(
            result,
            Err(UtSeamError::ScriptError("ReferenceError: x".into())),
            "a UT-seam script error must propagate, not be swallowed into Ok"
        );
    }

    #[test]
    fn dispatch_surfaces_a_timeout() {
        let client = UtSeamClient::new(FakeSeam {
            result: Err(UtSeamError::Timeout),
        });
        assert_eq!(
            client.dispatch("script", &snapshot()),
            Err(UtSeamError::Timeout)
        );
    }

    #[test]
    fn dispatch_surfaces_unavailable_before_ut_is_pushed() {
        let client = UtSeamClient::new(FakeSeam {
            result: Err(UtSeamError::Unavailable),
        });
        assert_eq!(
            client.dispatch("script", &snapshot()),
            Err(UtSeamError::Unavailable)
        );
    }
}
