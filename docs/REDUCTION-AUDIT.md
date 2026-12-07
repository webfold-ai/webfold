# Reduction audit

Where webfold's size comes from, what was reduced, what was deliberately left, and the evidence for
each remaining candidate. Numbers are Rust lines that are neither blank nor `//` comments, measured
on `main` at `7e207fb` (2026-11-03) by `tools/loc_audit.py` (added in #117).

## Baseline

| | |
|---|---|
| Rust product lines | 242,248 (`src/` 158,509; the desktop lane, 25 crates, about 73,000) |
| Rust test lines | 78,434 |
| Lean lines | 32,266 (`proof/` 31,470) |
| Cargo manifests / workspace members | 31 / 27 |
| Lines inside a repeated 10-line window | 5,546 (2.3%) |

Copy-paste is a small share of the code. The reductions that matter are crate structure, dead code
and parallel implementations of the same idea, which a text scan cannot see.

## What was done

| PR | Change | Effect |
|---|---|---|
| #117 | Removed generated and duplicated files; one copy of the gateway test helpers; the audit script | about 270 Rust lines, about 69,700 lines of generated HTML |
| #118 | Desktop lane folded from 25 crates to 12 (feature-gated modules; no cycles) | manifests 31 → 18, workspace members 27 → 14; lines flat |
| #119 | Compiler-proven dead code removed; one void-element table instead of five; four lints enforced | net −368 lines in `src/` |

## Claim-bearing code (do not change without regenerating the proofs)

- `proof/extract_algebra_parts/*.rs` (included into the `algebra` module by `src/html_extract.rs`);
  Charon extracts the kernels by name (`--start-from crate::…`), so renaming or moving a kernel
  breaks extraction. Callers may change freely.
- `proof/extract_acquisition.rs` and the production files it includes: `src/acquisition/{core,
  coordinator,frames,readiness}.rs`.
- `proof/scan_algebra.rs` (a clean-room model that `src/scan` is tied to by name),
  `tools/webfold-view/proof/extract_*.rs`, and the Lean files (`proof/verification.json` records an axiom audit of
  78 roots with empty axiom sets).
- `tests/apeiron-resonance/`, `CARRYOVER.md` (since removed) and `docs/archive/apeiron-measure.log`: a recorded measurement and
  the decision "prefer apeiron constraints; do not re-litigate".
- `src/lift.rs`: the `UniversalEncoding.lean` ingestion (JS/WASM → Term).

`src/lib.rs` still allows `dead_code` because of the reference kernels above.

## Left alone, with evidence

### Two JavaScript front ends
`src/lift.rs` has its own lexer, parser and `JsExpr` (about 1,009 of its 2,053 code lines).
`src/cdp/pw/{lex,parse}.rs` is a second, full lexer and parser (about 1,500 lines) with its own AST.
`pw` does not use `lift`. `JsExpr` is consumed by `src/engine.rs`.
Collapsing them would save roughly 800 lines, but `lift` is the claim-bearing path, so this needs a
differential harness first: run both on the repository's script corpus and require identical
`Term` output, then re-point `lift` at the shared front end.

### Five HTML entity decoders
`htmlfold/dom.rs`, `html_extract.rs`, `dom.rs`, `dataset/markup.rs` and `osint/username.rs` each
decode entities (51, 58, 52, 42 and 9 lines). Run side by side on 124 inputs they agree on 90.
Where they differ:
- `html_extract` (the extractor) deliberately normalizes: `&nbsp;` and `&#160;` become a plain
  space, `&lsquo;`/`&rsquo;`/`&#8217;` become `'`. The live DOM keeps the characters.
- `htmlfold/dom`, `dataset/markup` and `osint/username` do not decode `&mdash;`, `&ndash;`,
  `&hellip;`, `&ldquo;` or `&rdquo;`; `html_extract` and `dom` do.
- `osint/username` is five chained `replace` calls and turns `&amp;lt;` into `<` (double decoding).
One decoder with a complete table and two modes (extraction-normalizing, faithful) would remove
about 150 lines, but it changes the output of three consumers. That is a behavior decision, not a
refactor.

### The JS interpreter in `src/cdp/pw` (about 24,000 lines)
An in-tree interpreter plus Web APIs (`fetch`, IndexedDB, WebCrypto, regexp, service workers…)
that the CDP server needs so Playwright and Puppeteer can drive pages without V8. It is not
copy-paste (almost none of the repeated windows are in it); it is a feature. The only ways to shrink
it are to replace it with an embedded engine, which contradicts the design, or to put it behind a
Cargo feature so slim builds omit it. Neither is a refactor.

### Smaller items
- `docs/ee/archive/transport_tor.rs` (858 lines) and `integrations/src/fetch_tor.rs` (757) are two
  diverged Tor adapters (about 300 differing lines). Reconciling them needs a Tor network to test.
- `computer-probe` / `guest-probe` (about 130 lines each) have diverged; the guest copy runs only
  in a KVM guest.
- Twenty protocol fields are never read (`dead_code`); removing them means editing their
  constructors.
- `computer-gateway` enables `computer-exec/wasm` unconditionally (both moved to `webfold-saas-api` in item 267). Making wasmtime opt-in would cut
  build time but also drop CI coverage of the WASM tier.
- Two BM25 implementations (`postings` here, `lex_bm25` in iotadb) are noted in
  `docs/ENGINE-RECONCILE.md`; not examined here.

## Unrelated finding

`tests/cdp_lifecycle` fails 9 of 26 on `main` at `7e207fb`
(`bare_names_are_bindings_for_typeof_and_for_calls`, `binding_arguments_*`,
`closing_a_target_destroys_its_execution_contexts`, `locals_send_the_literal_they_were_declared_with`,
`page_globals_keep_the_kind_of_their_value`, `undefined_and_null_arguments_keep_their_kinds`,
`dialogs_open_then_close_when_handled`). They passed on 2026-10-24 at `d965fa9`.

## Reproducing

```sh
python3 tools/loc_audit.py [REF]      # sizes and the repeated-window share
# dead code: temporarily remove the crate-level allow in src/lib.rs, then
cargo check -p webfold --all-targets --all-features
```
