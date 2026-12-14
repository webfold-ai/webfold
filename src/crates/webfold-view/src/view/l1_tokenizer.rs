//! L1 tokenizer: bounded open-tag stack (`SPEC.md` §3.2, §6.2; PLAN.md
//! M2.2, Charon+Aeneas-verified).
//!
//! `push_allowed`/`depth_after_push`/`depth_after_pop` below are
//! byte-identical to `proof/extract_tokenizer.rs`, Charon+Aeneas-extracted
//! into `proof/WebfoldViewTokenizerMath.lean` and proved bounded by
//! `MAX_DEPTH` in `proof/WebfoldViewTokenizerProofs.lean`
//! (`depth_after_push_bounded`). Keep the two files in sync: a change to
//! this arithmetic without a matching change to `proof/extract_tokenizer.rs`
//! invalidates the proof's coverage of the real Rust path (TRACEABILITY.md).
//!
//! Scope: the open-tag stack push/pop core `SPEC.md` §6.2 bounds at D <= 64
//! — the same scope `proof/WebfoldViewArena.lean` (M1) models. Byte-stream
//! markup scanning into tag events is a separate, later concern; this is
//! the stack the tokenizer scans through, not the scanner itself.

/// Maximum bounded open-tag stack depth (`SPEC.md` §6.2: D <= 64).
pub const MAX_DEPTH: u32 = 64;

/// Whether a push is admitted at the current `depth`.
#[inline]
fn push_allowed(depth: u32) -> bool {
    depth < MAX_DEPTH
}

/// The stack depth after a guarded push: grows by one strictly under the
/// bound; refused (unchanged) once at the bound.
#[inline]
fn depth_after_push(depth: u32) -> u32 {
    if depth < MAX_DEPTH {
        depth + 1
    } else {
        depth
    }
}

/// The stack depth after a pop: shrinks by one, floored at zero.
#[inline]
fn depth_after_pop(depth: u32) -> u32 {
    if depth == 0 {
        0
    } else {
        depth - 1
    }
}

/// An open tag identifier on the stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tag(pub u32);

/// Errors from [`Tokenizer::push`].
#[derive(Debug, PartialEq, Eq)]
pub enum TokenizerError {
    /// The stack is already at [`MAX_DEPTH`]; the push is refused, not
    /// truncated or silently dropped.
    StackDepthExceeded,
}

impl std::fmt::Display for TokenizerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StackDepthExceeded => write!(f, "tokenizer stack depth exceeds {MAX_DEPTH}"),
        }
    }
}

impl std::error::Error for TokenizerError {}

/// The L1 tokenizer's open-tag stack: bounded at [`MAX_DEPTH`] by
/// construction (`SPEC.md` §6.2).
pub struct Tokenizer {
    stack: Vec<Tag>,
}

impl Default for Tokenizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Tokenizer {
    /// An empty stack.
    pub fn new() -> Self {
        Self { stack: Vec::new() }
    }

    /// Push an open tag. Refuses once the stack is at [`MAX_DEPTH`] — never
    /// truncates or silently drops the oldest frame.
    pub fn push(&mut self, tag: Tag) -> Result<(), TokenizerError> {
        let depth = self.stack.len() as u32;
        if !push_allowed(depth) {
            return Err(TokenizerError::StackDepthExceeded);
        }
        self.stack.push(tag);
        debug_assert_eq!(self.stack.len() as u32, depth_after_push(depth));
        Ok(())
    }

    /// Pop the innermost open tag. A no-op on an empty stack.
    pub fn pop(&mut self) -> Option<Tag> {
        let depth = self.stack.len() as u32;
        let popped = self.stack.pop();
        debug_assert_eq!(self.stack.len() as u32, depth_after_pop(depth));
        popped
    }

    /// Current open-tag stack depth.
    pub fn depth(&self) -> u32 {
        self.stack.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_succeeds_up_to_max_depth() {
        let mut t = Tokenizer::new();
        for i in 0..MAX_DEPTH {
            t.push(Tag(i)).expect("push under MAX_DEPTH must succeed");
        }
        assert_eq!(t.depth(), MAX_DEPTH);
    }

    #[test]
    fn push_refuses_past_max_depth() {
        let mut t = Tokenizer::new();
        for i in 0..MAX_DEPTH {
            t.push(Tag(i)).unwrap();
        }
        let err = t
            .push(Tag(MAX_DEPTH))
            .expect_err("the 65th push at MAX_DEPTH=64 must be refused");
        assert_eq!(err, TokenizerError::StackDepthExceeded);
        assert_eq!(
            t.depth(),
            MAX_DEPTH,
            "a refused push must not grow the stack"
        );
    }

    #[test]
    fn pop_on_empty_stack_is_a_no_op() {
        let mut t = Tokenizer::new();
        assert_eq!(t.pop(), None);
        assert_eq!(t.depth(), 0);
    }

    #[test]
    fn push_then_pop_round_trips() {
        let mut t = Tokenizer::new();
        t.push(Tag(1)).unwrap();
        t.push(Tag(2)).unwrap();
        assert_eq!(t.pop(), Some(Tag(2)));
        assert_eq!(t.pop(), Some(Tag(1)));
        assert_eq!(t.pop(), None);
    }

    #[test]
    fn stack_depth_arithmetic_matches_the_proved_functions() {
        // Property check bridging `Tokenizer`'s real `Vec`-backed stack to
        // the extracted, proved arithmetic (proof/WebfoldViewTokenizerProofs.lean):
        // for every depth admitted by `push_allowed`, a guarded push moves
        // the stack by exactly `depth_after_push`, and every pop moves it by
        // exactly `depth_after_pop`.
        let mut t = Tokenizer::new();
        for i in 0..MAX_DEPTH {
            let before = t.depth();
            t.push(Tag(i)).unwrap();
            assert_eq!(t.depth(), depth_after_push(before));
        }
        assert!(!push_allowed(t.depth()));
        while t.depth() > 0 {
            let before = t.depth();
            t.pop();
            assert_eq!(t.depth(), depth_after_pop(before));
        }
    }
}
