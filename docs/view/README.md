# webfold-view

An in-process, embeddable Rust crate that lets a host application acquire a
document with [`webfold`](https://github.com/Ptyktos/webfold), convert it with
[`superdocuments`](https://github.com/Ptyktos/superdocuments), and read a
structured view of it, without shipping a browser. Built on Ptyktos primitives
(`apeiron`, `hashtrinity`, `superdocuments`, `webfold`). Not a standalone
browser. Not a Chromium embed: no CEF, no Electron.

## What it is, and what it is not

What exists in `src/` today (about 1,700 lines, all linked into one library):

| Layer | Module | What it really does |
|---|---|---|
| L4 | `host_api` | `HostApi::open(bytes) -> AcquiredDocument` / `close(handle)` with a leak counter. A handle is valid only for non-empty bytes. It does not yet hold or expose the converted document. |
| L4 | `structured_surface` | A `Selector` over `DocumentGraph` regions: match by `RegionKind` and/or a text-contains filter. **There are no CSS selectors**, no combinators, no attribute selectors. |
| L3 | `acquire` | `acquire(url)` through `webfold`'s native fetcher, plus a check that the `webfold` revision in `Cargo.lock` equals the pinned one. |
| L3 | `convert` | `convert(ext, bytes)` through `superdocuments` into Markdown plus a `DocumentGraph`, keeping per-region provenance labels. |
| L2 | `l2_ut_seam` | The `UtSeam` trait (script + DOM snapshot in, mutation list or error out) and `WebfoldEngineSeam`, which calls `webfold::engine::Engine::evaluate`. The JavaScript engine is webfold's, not ours. |
| L1 | `l1_tokenizer`, `l1_arena` | Bounded open-tag stack (depth limit 64) and a bounded arena allocator. They are small, tested building blocks; no HTML parser is built on them yet. |
| L1 | `l1_layout` | **A Lean-proved extent fold, not a paint engine.** `combine` takes the wider of two widths and stacks the heights; it is proved commutative and associative, so folding blocks is order-independent. It computes no boxes, positions or pixels. |
| L0 | `l0_primitives` | Content-addressed storage on `hashtrinity::Table` and byte folding on `apeiron`. |

What it is not:

- Not a CDP server. It does not speak the Chrome DevTools Protocol.
  `bench/cdp_compat_matrix.rs` reports, per CDP method, whether the `webfold`
  engine API (reachable through this crate's dependency) can do the job, and can
  place webfold's own wire-protocol conformance results beside that. Those are
  two different questions and are never merged.
- Not a renderer. No pixels, no layout engine, no screenshots.
- Not a WCAG or accessibility engine. WCAG audit computed from render belongs to
  `webfold::a11y` (owned by ptyktos-qa). See `SPEC.md` 2.5 and `CLAIMS.md` 2.6.
- Not a JavaScript engine, and no claim of Chromium compatibility or stealth.

A host application can use `acquire`, `convert`, `structured_surface` and
`host_api` today, but they are separate pieces: there is no single `open(url)`
call that composes them, and no reference host application (`TEST-PLAN.md`
E2E). Treat the crate as a set of tested components, not a finished embedding
product.

## The experience reference: ego-lite

The user-facing experience target is the model proven by
[`citrolabs/ego-lite`](https://github.com/citrolabs/ego-lite) (MIT, 16.6k stars):
one browser surface where the human and their agents work in parallel, agents
in isolated workspaces ("Spaces"), with agents reaching real logins and tabs
through a skill interface. ego-lite ships its own browser and targets macOS
first. `webfold-view` is the same shared human+agent experience, embedded in
the host application's own surface instead of shipping a standalone browser,
built on the Ptyktos stack instead of a bundled Chromium. ego-lite is MIT; its
source and public documentation MAY be studied as a reference specification
under `SPEC.md` 4. This is a design target, not something this crate has
reproduced (`CLAIMS.md` C11).

**Product naming note:** `webfold-view` is the implementation repository name.
Any sold product name is a separate marketing decision and is not chosen here.

## Status (verified 2026-10-09)

Every statement here comes from commands run on one host (4 vCPU Intel Xeon
2.80 GHz, Linux 6.18.44, rustc 1.97.0); `PLAN.md` and `CLAIMS.md` carry the
evidence per task and per claim.

- Rust: `cargo test --locked --workspace`, `cargo clippy ... -D warnings` and
  `cargo fmt --check` pass.
- Bench gates pass: CDP matrix `--check`, fixture registry `--check --strict`,
  `quality_parity --check` (7 of 7 fixtures at 1.0), `dom_parity --check`
  (7 of 7), `provenance_record --verify`.
- Mutation controls: see `PLAN.md` for the per-control result. Controls that need
  `lake` or a Chromium binary could not run on this host.
- Lean: `lake build` has **not** been run. `proof/lakefile.lean` requires Aeneas
  from an absolute local path that does not exist here, and Aeneas pulls Mathlib.
  Three of the seven Lean files (the ones with no Aeneas import) were elaborated
  with plain `lean` 4.31.0. See `PLAN.md` M1.
- Not done: Chromium footprint comparison (M3.3; no Chromium here), an end-to-end
  reference host (`TEST-PLAN.md` E2E), any Chromium parity claim.
- Footprint numbers exist for this crate on its own (`bench/README.md`), with no
  baseline column.

## The cleanroom rule

`webfold-view`'s render/interaction semantics are re-derived, not copied. Lightpanda
(AGPL-3.0) and Obscura are studied at arm's length as reference
specifications only: public documentation and independently measured
behavior (`webfold-bench/stealth/SURFACES.md`, the E2 track proposal in
`web-agents-marketing/.../webfold-vs-crawler-incumbents/GAPS.md`), never
their source code. Phase 1 re-derives the required semantics in Lean 4;
Phase 2 implements Rust on Ptyktos primitives against that model. See
`SPEC.md` 4 for the full normative rule.

## Verify

```bash
export CARGO_NET_GIT_FETCH_WITH_CLI=true   # git deps resolve from GitHub
./tools/webfold-view/check.sh              # fmt, clippy -D warnings, test, Lean (if lake), perimeter
./tools/webfold-view/controls.sh           # BASELINE GREEN -> MUTANT RED -> RESTORE GREEN (clean git tree required)
cargo run --release --bin cdp_compat_matrix -- --check
cargo run --release --bin quality_parity -- --check
cargo run --release --bin dom_parity -- --check
cargo run --release --bin fixture_registry -- --check --strict
cargo run --release --bin provenance_record -- --verify
(cd bench/fixtures && sha256sum -c registry.sha256)
```

The git dependencies (`webfold`, `superdocuments`, `hashtrinity`, `apeiron`,
`transport` and their own dependencies) resolve from `github.com/Ptyktos/*`, so a build needs
read access to those repositories. CI reads a token from the job environment through a git
credential helper (`.github/workflows/ci.yml`); no token is written to a URL or a file.

## Documents

| Document | What it defines |
|---|---|
| [`AGENTS.md`](./AGENTS.md) | Working agreement: architecture layers, engineering lifecycle, Definition of Done, evidence grades, governance gate. |
| [`SPEC.md`](./SPEC.md) | Normative product definition, architecture layers L0-L4, the cleanroom rule, non-goals, the UT-seam. |
| [`PLAN.md`](./PLAN.md) | Milestones M0-M3, task-level gates, and the per-task status with evidence. |
| [`CLAIMS.md`](./CLAIMS.md) | The claims ledger: what `webfold-view` may and may not say about itself, with the current status of each claim. |
| [`TEST-PLAN.md`](./TEST-PLAN.md) | The four-layer test pyramid (UNIT, INTEGRATION, E2E, PARITY): named oracles, negative controls, and what has run. |
| [`bench/README.md`](./bench/README.md) | The seven bench binaries, their gates and recorded runs. |
| [`proof/TRACEABILITY.md`](./proof/TRACEABILITY.md) | Lean theorem to SPEC section to Rust file map. |

## License

No `LICENSE` file exists and `Cargo.toml` declares no `license`. That is an open
decision for the repository owner (`Cargo.toml` notes it; the fixtures vendored
from `webfold-bench` carry their own FSL-1.1-ALv2 notice). Until it is decided,
nothing here grants anyone a licence.
