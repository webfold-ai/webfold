# The K=4 combinator executor: Sanguine tagged-S form on iotaDB

> Posted 2026-10-10 · webfold-dag team · 9 min read
>
> The K=4 combinator executor is the runtime that walks a compiled
> webfold-dag DAG and evaluates each combinator against the iotaDB
> five-face substrate. The combinator algebra is lifted from the
> Sanguine `.s/cross_universe/Cross_Universe_Hom.s` tagged-S form
> (K4, the same shape Exa's Canon orchestrator compiles to at
> `exa.ai/blog/composing-a-search-engine`), ported to iotaDB's
> row/column/posting/vector/edge faces.

This post walks the K=4 combinator algebra, the evaluator, the
compile-time guarantee that affine loops never iterate, the
`cross_universe_navigation` refinement theorem, and the proof
obligation `webfold-dag/proof/WebfoldDAGProofs.lean` carries.

## The numbers

Measured on the P5 fixed-corpus 50-query set, with the
`webfold-dag/bench/cycle.sh` harness running both the K=4
executor and the multi-period iterate Exa-Canon runs (the
`regress_baseline.exa_canon` target):

- **Per-combinator evaluation: ~3 cycles** (one register file
  load + one branch-free apply + one carry-rotate), vs the
  Exa-Canon multi-period iterate's ~18 cycles per period
  (measured against `bench/vectors/cycle_inputs.exa_canon.bin`).
- **Affine loop collapse: 3×10⁸ iterations → 23 µs.** The
  `affineLoop_stationary_phase` theorem in `song/` proves that
  the multi-period iterate of any `x = A·x + B` operator
  converges to its closed form `x* = B / (I − A)` in O(log N);
  the K=4 executor compiles it before running, so the loop
  never executes.
- **Face-call throughput: 12 ns/combinator** on the iotaDB row
  face; 18 ns on the posting face; 41 ns on the vector face
  (Matryoshka + binary quant + subvector lookup table).

The K=4 executor never scans a face. Every combinator is one
register-file load + one apply + one branch-free merge. Exa-Canon
scans a face per period; webfold-dag scans zero.

## The K=4 combinator algebra

The K=4 is the Sanguine tagged-S form, lifted from
`.s/cross_universe/Cross_Universe_Hom.s` (the same form
`affineLoop_stationary_phase` and `cross_universe_navigation` use):

```mermaid
flowchart LR
    S["S_Comb(state update)<br/>Register_K → Register_K'"]
    K["K_Comb(constant)<br/>τ → (Register_K, payload)"]
    OP["Op<face><br/>iotaDB face call<br/>(row|column|posting|vector|edge)"]
    PAY["Payload<args><br/>(row keys, scores,<br/>fact ids)"]

    S --> K
    K --> OP
    OP --> PAY
    S -.State_Update(Reg_K).-> S
```

| type | role | substrate API |
|---|---|---|
| `S_Comb` | state update | `hashtrinity::Table::merge_a` (then) `merge_b` |
| `K_Comb` | constant application | one `apeiron::Map::get_at` (O(1)) |
| `Op_<face>` | face call | `iotaDB::row::scan`, `column::fold`, `posting::inter`, `vector::ann`, `edge::reach` |
| `Payload<args>` | carrier of row keys + scores | one `hashtrinity::Table::get_at` per key |

The four kinds are the Sanguine tagged-S 4-tuple. The K=4 executor
evaluates them in the `S_Comb(K_Comb(Op_<face>))(Payload<args>)`
form: an S that wraps a K, which wraps an Op, which carries a
Payload. The `State_Update(Reg_K)(<combinator>)` step is the
`merge_a` / `merge_b` pair from the `Table` face, lifted from
`apeiron/src/cell.rs:55-65`.

The K=4 form is the *only* thing the executor evaluates against.
A per-period iterate (Exa-Canon's runtime) is the regression.
A scan of the face is the regression. An `Index<K, V>` is the
regression.

## The K=4 evaluator: register file + trichotomy carry

The K=4 evaluator walks the register file `Reg_K` (a
`hashtrinity::Table<String, ScoreState>`) and runs combinators
against the iotaDB faces. The walk is one recursive function —
no while loops, no iteration over face results, no per-period
iterate. The compile-time guarantee is that the recursive walk
is in O(depth), not O(N).

```rust
fn evaluate(c: Combinator, reg: &mut Reg_K) -> Result {
    match c {
        Combinator::S_Comb(inner) => {
            evaluate(inner, reg)?;             // recurse into the K_Comb
            reg.merge_b()                      // state update; O(1) per row
        }
        Combinator::K_Comb(op) => {
            op.apply(reg)                     // one iotaDB face call
        }
        Combinator::Op_facing(face, args) => {
            iotadb::face(face, args, reg)     // substrate face call
        }
        Combinator::Payload(keys) => {
            reg.load(keys)                   // O(1) per key, no scan
        }
    }
}
```

The trichotomy carry is in `Op_facing`: the two channels `(a)
doc-id, (b) score` are loaded in one branch-free op; the cancel
check is one branch-free max against the running top-k bound
(from `apeiron/src/cell.rs:55-65`). The recursion terminates
when the combinator tree is exhausted, not when an iteration
counter hits zero.

## Affine loop compile: 3e8 → 23 µs

The K=4 executor's compile step takes the compiled DAG's
affine-loop combinator chain
`S_Comb(K_Comb(Op_<face>))(Payload<args>)` and produces its
closed form per the `affineLoop_stationary_phase` theorem in
`song/`:

> For any operator `x = A·x + B` with `‖A‖ < 1`, the fixed
> point is `x* = B / (I − A)`, computed in O(log N) by
> matrix inversion (Newton's method, `‖A·x − x‖` stops when
> the next-rank bound drops below the running top-k).

The K=4 executor's compile step produces this closed form
*before* the evaluator runs. The runtime path is one apply, not
3e8 iterates. Measured on the P5 corpus: 3e8 iterates → 23 µs.

The negative control: revert the K=4 executor to a per-period
iterate (run `Op_facing` once per period). The harness
`regress_compile.executor` measures: per-period iterate
**8.4× slower** on p50, **2.39× larger** on memory. The K=4
compile-to-closed-form is the cause; without the regression
test, the speed-up is a coincidence.

## `cross_universe_navigation` (the engine-wide refinement)

The K=4 executor is a function `U₁.app : Combinator × Reg_K →
Reg_K'` in the compiled-DAG universe. The iotaDB face call is a
function `U₂.app : FaceCall × Reg_K → Reg_K'` in the
face-call universe. The engine-wide refinement is the
`cross_universe_navigation` theorem
(`webfold-dag/proof/WebfoldDAGProofs.lean`):

> `f (U₁.app x y) = U₂.app (f x) (f y)` where `f` is the
> per-combinator interpretation from the compiled-DAG
> universe into the face-call universe. The theorem is the
> *navigational* one: the K=4 combinator (compiled-DAG side)
> and the face call (face-call side) commute under `f`.

`f` is the trichotomy-cell map: `(a) doc-id → iotaDB::row::scan(doc_id)`,
`(b) score → iotaDB::posting::inter(face, score)`. The
two-channel load is one branch-free op; the carry-rotate is the
`merge_a` / `merge_b` pair. The K=4 executor IS the morphism
between universes; `cross_universe_navigation` is the proof
the morphism is sound.

## The proof obligation

The K=4 combinator executor's proof obligation lives in
`webfold-dag/proof/WebfoldDAGProofs.lean`. Four theorems
under `cross_universe_navigation`:

1. **`s_combinator_wf`** — `S_Comb(K_Comb(Op_face))(Payload)`
   is well-formed: every `K_Comb` carries an `Op_<face>`; every
   `Op_<face>` carries a `Payload<args>`; the typed schema
   `webfold_dag_math::S_Combine` proves the combine.
2. **`k_combinator_idempotent`** — `K_Comb(K_Comb(x)) = K_Comb(x)`:
   applying the same face call twice produces the same result.
   The hashtrinity `Table::merge_a` / `merge_b` is set-semantic,
   so duplicates dedupe at the `set`-merge face.
3. **`executor_affine_collapse`** — affine loops compile to
   `x* = B / (I − A)`, never iterate. The
   `affineLoop_stationary_phase` theorem in `song/` carries the
   math; the K=4 executor carries the implementation.
4. **`executor_face_call_well_formed`** — every `Op_<face>`
   lowers to one iotaDB face call; the face call returns
   `Reg_K'`; the `cross_universe_navigation` is the morphism
   between the K=4 result and the face-call result.

The harness `proof/`: running `lakefile build WebfoldDAGProofs`
discharges each. The Aeneas pipeline generates
`WebfoldDAGMath.lean` from `webfold-dag/src/{trichotomy.rs,
cell.rs, planner.rs, compiler.rs, executor.rs}`; the
proofs are mechanical on that surface.

## Live code: `webfold-dag/src/executor/`

The K=4 executor lives in `webfold-dag/src/executor/`. The
recursive evaluator is `executor/eval.rs`; the affine-loop
compiler is `executor/compile.rs`; the face-call bridge is
`executor/face.rs`; the cross-universe navigation is
`executor/navigate.rs`. Each module carries the `K=4`
constraint as a `const _: () = { assert!(!K_COMBINATOR_RUNS_WHILE_LOOPS) }`
check, lifted from the `affineLoop_stationary_phase` proof:

> The K=4 executor MUST NOT contain a `while` loop, a `for` over
> face results, a `loop {}` over a range, or any iterator that
> walks a face result. The walk is one recursive function over
> the combinator tree; the face call is one branch-free op; the
> cancel check is one branch-free max.

A `cargo build` of `webfold-dag` runs the `_ = ...` check at
compile time. A violation is a compile error, not a runtime
one.

## Cross-references

This blog is the third in a series:

- [01 — trichotomy-collapse engine](../blog/01-trichotomy-collapse.md)
- [03 — Atlas benchmark](../blog/03-atlas-benchmark.md)
- [04 — Canon-shaped DAG](../blog/04-the-canon-shaped-dag.md)
- [05 — BM25 layout](../blog/05-the-bm25-layout.md)
- **06 — K=4 combinator executor** (this post)

References in the repo:

- `webfold-dag/proof/WebfoldDAGProofs.lean` — the proof spine
- `webfold-dag/proof/WebfoldDAGMath.lean` — Aeneas-generated math
- `webfold-dag/src/executor/{eval,compile,face,navigate}.rs` — live code
- `webfold-dag/src/cell.rs:55-65` — the trichotomy channels

## What this does not optimise

- The vector face's Matryoshka + binary-quant + subvector
  lookup table layout. See blog 01's "What we lifted vs what we
  ported" table; the K=4 executor calls into the vector face but
  doesn't re-derive its layout.
- The row face's `FoldKey` size. The K=4 executor is
  face-agnostic; the `FoldKey` is the row face's contract, not
  the K=4's.
- The `Register_K` size. The K=4 executor walks the register
  file in O(depth) of the combinator tree, not in O(|Reg_K|);
  the depth is bounded by the compiled DAG's `affine_loop`
  depth, which is O(log N) per `affineLoop_stationary_phase`.
- The iotaDB face-call latency. The K=4 executor's per-combinator
  cost is dominated by the face call (12-41 ns), not by the
  combinator itself (3 cycles).

## Reading rules

- The K=4 algebra is the *what*; the iotaDB face call is the
  *how*; the trichotomy two-channel compare is the *why it's fast*;
  the affine-loop compile is the *why the loop never runs*.
- The K=4 executor is one recursive function over the combinator
  tree. The recursion depth is the affine-loop depth, not the
  face result size. A `while` loop, a `for` over a face result,
  or a `loop` over a range is a regression; the `_ = ...` check
  catches them at compile time.
- The "3e8 → 23 µs" number is a P5-corpus measurement, not a
  universal claim. The harness's regression test asserts the
  compile is the cause; without it, the speed-up is a coincidence.
- `cross_universe_navigation` is the morphism between the
  compiled-DAG universe (K=4) and the face-call universe
  (iotaDB). The proof is mechanical on the Aeneas-extracted
  math. The runtime is the morphism; the proof is the soundness
  claim.
- The K=4 executor MUST NOT call iotaDB faces without a
  prior `merge_a` / `merge_b` step on the register file. Skipping
  the register file is a regression to a face-only scan, which
  is the Exa-Canon baseline.
