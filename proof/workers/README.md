# Workers lifecycle proof package

Extraction: Charon (`--preset aeneas`) on `proof/extract_workers.rs`, which includes the executing
`src/acquisition/session.rs` by `#[path]` — not a restated model. Aeneas emits Lean bodies
byte-for-byte; `check.py --write`/`--check` preserves every body and substitutes only the reviewed
support import/open surface (`Constructive`, `Result`, `Error`) plus linter-option removal. No body
text is adapted. Tool hashes are printed at extraction time.

Roots: `timer_eligible`, `record_eligible`, `next_counter`, `pending_after`, `session_alive`.
Carrier: scalar only (`Bool`, `U32`, `U64`); no strings, collections, references, loops or effects in
the admitted bodies. The check script asserts the root inventory, source-span count, and rejects
`core.` external primitives, `sorry`/`axiom`/`extern` and unknown-definition warnings.

Contracts (`WorkersProofs.lean`, 18 required): closed sessions refuse timers and recording; stale
epochs and early clocks refuse timers; due/scope admittance; cancellation/consumption clear pending;
counter saturation is identity, never wrap; session lifetime/idle expiry; and non-vacuous witnesses.

`WorkersAudit.lean` selects declarations with source ranges across `Constructive`, `WorkersMath`,
`WorkersProofs`, `WorkersAudit` and checks transitive axiom cones with `Lean.collectAxioms` — no
allowlist: `propext`, `Quot.sound`, `Classical.choice`, custom axioms and `sorryAx` all fail.
Current: 66 source declarations, empty transitive axiom sets.

Negative control (`--control`): inverting the production closed-session guard produces an extraction
whose Lean contract fails to compile; exact source restoration is asserted.

## Boundary

The proofs cover only these scalar admission decisions over the constructive carrier. They do not
cover: the DOM builder, the Workers runtime/clock, WebSocket transport, SDK queueing, isolate CPU/RSS,
network effects, page-script interpretation, timer scheduling placement (checked by runtime tests and
call-site mutation controls), or machine-code execution. The trust boundary includes Rust/Charon/Aeneas
translation, the small support adapter, and Lean's kernel. Browser/DOM effects and I/O remain runtime
obligations under test evidence, matching the repository's existing model/runtime separation.
