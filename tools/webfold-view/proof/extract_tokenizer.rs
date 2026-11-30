//! L1 tokenizer stack-depth guard, extracted for Charon+Aeneas (PLAN.md M2.2).
//!
//! Mirrors `proof/WebfoldViewArena.lean`'s `step`/`maxDepth`: the arithmetic
//! core of the guarded push/pop the tokenizer performs on its open-tag
//! stack, abstracted to the stack's length (the theorems in
//! `WebfoldViewArena.lean` depend only on `stack.length`, never on frame
//! content). `src/l1_tokenizer.rs` (M2.2) implements the real stack using
//! these exact functions, so this file is not a re-derivation of the bound
//! but the one place it is defined.

#![no_std]

/// Maximum bounded stack depth for the L1 tokenizer arena (`SPEC.md` §6.2,
/// matching `WebfoldViewArena.lean`'s `maxDepth`).
pub const MAX_DEPTH: u32 = 64;

/// Whether a push is admitted at the current `depth`.
#[inline]
pub fn push_allowed(depth: u32) -> bool {
    depth < MAX_DEPTH
}

/// The stack depth after a guarded push: grows by one strictly under the
/// bound; refused (left unchanged) once at the bound. Never grows past
/// `MAX_DEPTH`.
#[inline]
pub fn depth_after_push(depth: u32) -> u32 {
    if depth < MAX_DEPTH {
        depth + 1
    } else {
        depth
    }
}

/// The stack depth after a pop: shrinks by one, floored at zero — a pop on
/// an empty stack is a no-op, matching `WebfoldViewArena.lean`'s `step`'s
/// `.tail` on `[]`.
#[inline]
pub fn depth_after_pop(depth: u32) -> u32 {
    if depth == 0 {
        0
    } else {
        depth - 1
    }
}
