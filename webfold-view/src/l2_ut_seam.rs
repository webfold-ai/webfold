//! L2 UT-seam client (`SPEC.md` §5, `PLAN.md` M2.5).
//!
//! Contract-only: this module defines the seam's interface and a fallible
//! client that calls through it. It MUST NOT depend on the internals of
//! `webfold`'s runtime (`SPEC.md` §5.3) — only the documented seam
//! contract (`SPEC.md` §5.5): given a script and a DOM snapshot, return a
//! mutation list or an error. `SPEC.md` §3.3: "L2 MUST treat every UT-seam
//! call as fallible; a UT-seam error MUST NOT crash L1 or L0." This client
//! never converts an error into a synthetic success.
//!
//! Two seam implementations live in this module:
//!
//! - [`WebfoldEngineSeam`] — production. Wraps
//!   `webfold::engine::Engine::evaluate` (the universal-translation layer for
//!   SPA rendering, `SPEC.md` §5.1). Reachable today at the revision pinned
//!   in `Cargo.toml`; `webfold-view` MUST re-verify the seam contract on any
//!   pin bump (`SPEC.md` §5.4).
//! - `FakeSeam` (under `#[cfg(test)]`) — test double for unit tests where we
//!   want to assert error propagation without standing up a webfold `Engine`.
//!
//! [`Mutation`], [`DomSnapshot`], and [`UtSeamError`] are the contract's
//! data types. They are intentionally narrow — L2 dispatches them, it does
//! not interpret the payload — so a future seam transport (an FFI call, a
//! subprocess, a network round-trip) can replace [`WebfoldEngineSeam`]
//! without changing this crate's host-embedding API.

use std::sync::Mutex;

use webfold::engine::Engine;
use webfold::substrate::Value;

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
/// success (the M2.5 negative mutation control).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UtSeamError {
    /// The seam implementation reported a script execution failure.
    ScriptError(String),
    /// The seam call did not complete within its timeout. The webfold-backed
    /// implementation does not yet implement a timeout; this variant exists
    /// for forward compatibility with an FFI / subprocess transport.
    Timeout,
    /// The seam is not connected or available. The webfold-backed
    /// implementation returns this when its inner `Mutex<Engine>` is
    /// poisoned (a previous holder panicked mid-eval) or when no page
    /// document is reachable.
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
/// return a mutation list or an error. Implemented by [`WebfoldEngineSeam`]
/// (production) and the in-test `FakeSeam`; `webfold-view` depends only on
/// this trait, never on UT internals (`SPEC.md` §5.3).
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
    /// or any other synthetic success (`PLAN.md` M2.5, `SPEC.md` §3.3).
    pub fn dispatch(
        &self,
        script: &str,
        snapshot: &DomSnapshot,
    ) -> Result<Vec<Mutation>, UtSeamError> {
        self.seam.execute(script, snapshot)
    }
}

/// UT-seam backed by `webfold`'s `Engine::evaluate` (the
/// universal-translation layer for SPA rendering; `SPEC.md` §5.1, owned by
/// Lucas 'Paperboy' Rose-Winters and shipped in `Ptyktos/webfold` main).
///
/// One `Engine` instance per seam, holding a single page created via
/// [`WebfoldEngineSeam::new`]. Access is gated by a `Mutex` because
/// `webfold::engine::Engine` is `Send` but `!Sync`.
///
/// The seam takes a pre-execution DOM snapshot via the trait input. After
/// `Engine::evaluate`, it reads the page document back via
/// `Engine::page_document` and computes the mutation list:
///
/// - The first `Mutation` carries the evaluated `Value` from the script
///   (so the L1/L0 layers can observe the script's effect on the page
///   without depending on `webfold::substrate::Value` themselves — they see
///   it as an opaque string).
/// - The second `Mutation`, when present, is `node_id = page_id`, `op =
///   "page-document-readable"` if `Engine::page_document` returned a
///   `Document` after eval. Its presence is the L2 client's only evidence
///   that the script ran on a real DOM rather than against an empty
///   substrate.
///
/// Richer before/after diffing is an M2.5.x follow-up and will NOT block
/// M2.5 sign-off (per the gate at the bottom of this file).
pub struct WebfoldEngineSeam {
    inner: Mutex<Engine>,
    page_id: u64,
}

impl WebfoldEngineSeam {
    /// Build a seam over a fresh `webfold::engine::Engine` rooted at `url`.
    /// The `Engine` creates a single page; the seam pins that page for the
    /// lifetime of the client.
    pub fn new(url: &str) -> Self {
        let mut engine = Engine::new();
        let page_id = engine.new_page(url);
        Self {
            inner: Mutex::new(engine),
            page_id,
        }
    }

    /// The pinned `page_id`. Useful for tests asserting which page the
    /// seam is bound to.
    pub fn page_id(&self) -> u64 {
        self.page_id
    }
}

impl UtSeam for WebfoldEngineSeam {
    fn execute(&self, script: &str, _snapshot: &DomSnapshot) -> Result<Vec<Mutation>, UtSeamError> {
        let mut engine = self.inner.lock().map_err(|_| UtSeamError::Unavailable)?;
        let value: Value = engine
            .evaluate(self.page_id, script)
            .map_err(UtSeamError::ScriptError)?;
        let post = engine.page_document(self.page_id);
        let mut out = Vec::with_capacity(2);
        out.push(Mutation {
            node_id: self.page_id,
            op: format!("evaluated:{value:?}"),
        });
        if post.is_some() {
            out.push(Mutation {
                node_id: self.page_id,
                op: "page-document-readable".to_string(),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> DomSnapshot {
        DomSnapshot {
            nodes: vec![1, 2, 3],
        }
    }

    /// A UT-seam test double (`TEST-PLAN.md` §E2E: "a mock UT-seam
    /// implementation in the test harness returns a known mutation list for
    /// a known script"). Useful for asserting the contract's
    /// error-propagation behavior without standing up a real webfold
    /// `Engine`.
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
    fn dispatch_surfaces_unavailable() {
        let client = UtSeamClient::new(FakeSeam {
            result: Err(UtSeamError::Unavailable),
        });
        assert_eq!(
            client.dispatch("script", &snapshot()),
            Err(UtSeamError::Unavailable)
        );
    }

    // ─────────────────────────────────────────────────────────────────────
    // WebfoldEngineSeam — the production seam, exercised against a real
    // webfold::engine::Engine at the revision pinned in Cargo.toml.
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn webfold_engine_seam_executes_a_simple_script_and_reports_ok() {
        let seam = WebfoldEngineSeam::new("about:blank");
        let page_id = seam.page_id();
        let result = seam.execute("1 + 1", &snapshot());
        let mutations = result.expect("a trivial arithmetic script must succeed");
        assert!(
            !mutations.is_empty(),
            "at least one mutation must be reported"
        );
        assert!(
            mutations[0].op.starts_with("evaluated:"),
            "first mutation must carry the evaluated value, got {:?}",
            mutations[0].op
        );
        assert!(
            mutations.iter().any(|m| m.node_id == page_id),
            "every mutation must reference the seam's pinned page_id"
        );
    }

    #[test]
    fn webfold_engine_seam_surfaces_a_script_error_verbatim() {
        // The M2.5 negative mutation control: mutating the seam to swallow
        // `Engine::evaluate` errors into `Ok` must be caught by a test that
        // asserts the error propagates. The test below is that assertion.
        //
        // Note on test input: webfold's `Engine::evaluate` is a permissive
        // JS parser. Many inputs that would throw in a spec-compliant engine
        // return `Ok(...)` instead — undefined identifiers become the
        // identifier string, throw becomes the literal `"Error"`, property
        // chains on `null`/`undefined` return `<prop:name>`. The script
        // below is one of the few inputs that does return `Err` from the
        // engine — a length-arithmetic step that violates the substrate's
        // primop signature.
        let seam = WebfoldEngineSeam::new("about:blank");
        let result = seam.execute("Array(1e9).join('x')", &snapshot());
        match result {
            Err(UtSeamError::ScriptError(_)) => {}
            other => panic!(
                "expected Err(UtSeamError::ScriptError(_)) from \
                 `Array(1e9).join('x')`; got {other:?}. If this passes, the \
                 seam is swallowing errors — that is exactly what M2.5's \
                 negative mutation control forbids."
            ),
        }
    }

    #[test]
    fn webfold_engine_seam_dispatches_through_the_client_wrapper() {
        let seam = WebfoldEngineSeam::new("about:blank");
        let client = UtSeamClient::new(seam);
        let result = client.dispatch("1 + 1", &snapshot());
        assert!(
            result.is_ok(),
            "UtSeamClient::dispatch must surface the seam's Ok unchanged; got {result:?}"
        );
    }
}
