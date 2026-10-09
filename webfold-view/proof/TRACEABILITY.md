# TRACEABILITY.md — M1 Lean theorems -> SPEC.md -> M2 Rust

Each row maps one theorem proved under `proof/*.lean` to the `SPEC.md`
section it formalizes and the `PLAN.md` M2 Rust file that will implement
and re-verify it (via Charon+Aeneas extraction, per `AGENTS.md` Pillar 3).
Per the cross-milestone rule in `PLAN.md`, M2 does not start implementing a
component before its M1 model here has 0 axioms and 0 sorries.

Row count MUST equal the number of `^theorem` declarations across
`proof/*.lean` (the declarations in the Aeneas-dependent `*Proofs.lean` files
included; they were missing from this table until 2026-10-09, when the check
script was first run and reported 16 rows against 26 theorems). `tools/webfold-view/traceability_check.sh` enforces this
mechanically; see that script for the mutation control (M1.5).

Note on the DOM containment rows: `PLAN.md`'s M2 task list has no
dedicated DOM-builder file — `src/l1_tokenizer.rs` (M2.2) is the same
stack-based construction pass that both enforces the M1.2 depth bound and
builds/enforces the M1.4 containment stack in one pass. Both map to
`src/l1_tokenizer.rs`; this is an explicit architectural mapping, not an
invented file path.

| Theorem | Proof File | SPEC.md § | M2 Rust File (PLAN.md task) |
|---|---|---|---|
| `step_bounded` | `proof/WebfoldViewArena.lean` | §6.2 (L1 tokenizer bounded stack depth, D<=64) | `src/l1_tokenizer.rs` (M2.2) |
| `depth_never_exceeds_bound` | `proof/WebfoldViewArena.lean` | §6.2 (L1 tokenizer bounded stack depth, D<=64) | `src/l1_tokenizer.rs` (M2.2) |
| `depth_never_exceeds_bound_from_empty` | `proof/WebfoldViewArena.lean` | §6.2 (L1 tokenizer bounded stack depth, D<=64) | `src/l1_tokenizer.rs` (M2.2) |
| `push_refused_at_bound` | `proof/WebfoldViewArena.lean` | §6.2 (L1 tokenizer bounded stack depth, D<=64) | `src/l1_tokenizer.rs` (M2.2) |
| `combine_comm` | `proof/WebfoldViewLayout.lean` | §3.2 (L1 MUST compute layout from the arena) | `src/l1_layout.rs` (M2.4) |
| `combine_assoc` | `proof/WebfoldViewLayout.lean` | §3.2 (L1 MUST compute layout from the arena) | `src/l1_layout.rs` (M2.4) |
| `combine_zero_left` | `proof/WebfoldViewLayout.lean` | §3.2 (L1 MUST compute layout from the arena) | `src/l1_layout.rs` (M2.4) |
| `combine_zero_right` | `proof/WebfoldViewLayout.lean` | §3.2 (L1 MUST compute layout from the arena) | `src/l1_layout.rs` (M2.4) |
| `foldl_combine_swap` | `proof/WebfoldViewLayout.lean` | §3.2 (L1 MUST compute layout from the arena) | `src/l1_layout.rs` (M2.4) |
| `foldl_combine_perm` | `proof/WebfoldViewLayout.lean` | §3.2 (L1 MUST compute layout from the arena) | `src/l1_layout.rs` (M2.4) |
| `foldBlocks_perm_invariant` | `proof/WebfoldViewLayout.lean` | §3.2 (L1 MUST compute layout from the arena) | `src/l1_layout.rs` (M2.4) |
| `close_on_empty_noop` | `proof/WebfoldViewDom.lean` | §1.2 (structured DOM representation); §3.2 (L1 tokenize into arena) | `src/l1_tokenizer.rs` (M2.2) |
| `close_mismatch_noop` | `proof/WebfoldViewDom.lean` | §1.2 (structured DOM representation); §3.2 (L1 tokenize into arena) | `src/l1_tokenizer.rs` (M2.2) |
| `mismatch_close_then_text` | `proof/WebfoldViewDom.lean` | §1.2 (structured DOM representation); §3.2 (L1 tokenize into arena) | `src/l1_tokenizer.rs` (M2.2) |
| `concrete_no_leak_example` | `proof/WebfoldViewDom.lean` | §1.2 (structured DOM representation); §3.2 (L1 tokenize into arena) | `src/l1_tokenizer.rs` (M2.2) |
| `close_match_pops` | `proof/WebfoldViewDom.lean` | §1.2 (structured DOM representation); §3.2 (L1 tokenize into arena) | `src/l1_tokenizer.rs` (M2.2) |
| `combine_width_comm` | `proof/WebfoldViewLayoutProofs.lean` | §3.2 (L1 MUST compute layout from the arena); re-proved against the Aeneas-extracted `combine_width`/`combine_height` in `proof/extract_layout.rs` | `src/l1_layout.rs` (M2.4) |
| `combine_height_comm` | `proof/WebfoldViewLayoutProofs.lean` | §3.2 (L1 MUST compute layout from the arena); re-proved against the Aeneas-extracted `combine_width`/`combine_height` in `proof/extract_layout.rs` | `src/l1_layout.rs` (M2.4) |
| `combine_width_spec` | `proof/WebfoldViewLayoutProofs.lean` | §3.2 (L1 MUST compute layout from the arena); re-proved against the Aeneas-extracted `combine_width`/`combine_height` in `proof/extract_layout.rs` | `src/l1_layout.rs` (M2.4) |
| `combine_width_assoc` | `proof/WebfoldViewLayoutProofs.lean` | §3.2 (L1 MUST compute layout from the arena); re-proved against the Aeneas-extracted `combine_width`/`combine_height` in `proof/extract_layout.rs` | `src/l1_layout.rs` (M2.4) |
| `combine_height_assoc` | `proof/WebfoldViewLayoutProofs.lean` | §3.2 (L1 MUST compute layout from the arena); re-proved against the Aeneas-extracted `combine_width`/`combine_height` in `proof/extract_layout.rs` | `src/l1_layout.rs` (M2.4) |
| `max_depth_matches_model` | `proof/WebfoldViewTokenizerProofs.lean` | §6.2 (L1 tokenizer bounded stack depth, D<=64); re-proved against the Aeneas-extracted guard in `proof/extract_tokenizer.rs` | `src/l1_tokenizer.rs` (M2.2) |
| `push_allowed_iff` | `proof/WebfoldViewTokenizerProofs.lean` | §6.2 (L1 tokenizer bounded stack depth, D<=64); re-proved against the Aeneas-extracted guard in `proof/extract_tokenizer.rs` | `src/l1_tokenizer.rs` (M2.2) |
| `depth_after_push_bounded` | `proof/WebfoldViewTokenizerProofs.lean` | §6.2 (L1 tokenizer bounded stack depth, D<=64); re-proved against the Aeneas-extracted guard in `proof/extract_tokenizer.rs` | `src/l1_tokenizer.rs` (M2.2) |
| `depth_after_push_refused_at_bound` | `proof/WebfoldViewTokenizerProofs.lean` | §6.2 (L1 tokenizer bounded stack depth, D<=64); re-proved against the Aeneas-extracted guard in `proof/extract_tokenizer.rs` | `src/l1_tokenizer.rs` (M2.2) |
| `depth_after_pop_bounded` | `proof/WebfoldViewTokenizerProofs.lean` | §6.2 (L1 tokenizer bounded stack depth, D<=64); re-proved against the Aeneas-extracted guard in `proof/extract_tokenizer.rs` | `src/l1_tokenizer.rs` (M2.2) |
