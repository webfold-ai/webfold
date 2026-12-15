# ADR 0001: js-coroutines on for the CLI binaries, optional for the library

Status: accepted (Orca item 544, owner answer e14283)

## Context

The engine split moved `corosensei` out of `native` behind `js-coroutines`. The round-4
Lexbench pass then measured the cost of that: 1,681 of 1,928 tasks with the default build,
1,925 with `--features js-coroutines`, Chrome for Testing at 1,928. The 244-task gap is the
feature - the failing drivers' transcripts carry the engine's own refusal on the `click`,
`fill` and `Runtime.callFunctionOn` steps.

The owner's answer: the library must not require js-coroutines, but the binary should have it
on by default. The owner also floated three separate binaries (SEO/audit, engine, crawler).

## Decision

Add `js-coroutines` to the package's `default` feature list:

```toml
default = ["native", "bundled-fonts", "osint", "view", "secrets", "js-coroutines"]
```

The four CLI binaries (`webfold`, `webfold-mcp`, `webfold-api`, `flaresolverr`) therefore build
with it. The library never requires it: `--no-default-features` leaves it out, and
`cargo tree -p webfold --no-default-features -e normal` contains zero `corosensei`.
`webfold-view` keeps its own `js-coroutines` non-default; the root package is what turns it on.

## Alternatives

- **Binaries-only ON through a thin bin package.** Keeps the library default lean, but moves the
  binaries out of the `webfold` package: `cargo install webfold` would install no binaries, and
  `cargo build --release --bin webfold` would move to another package. Rejected for that cost.
- **Library ON with no opt-out.** Would make the feature mandatory and contradict the owner's
  "the library must not require it". Rejected.
- **Per-binary opt-in (`required-features` on each `[[bin]]`).** Cargo cannot enable a feature for
  one binary: a binary whose required feature is off is skipped, not enabled, so this does not
  produce ON-by-default. Rejected as a mechanism.
- **Three binaries (SEO/audit, engine, crawler).** The owner's other suggestion. It is a product
  split, not a feature-default mechanism: it changes packaging, and only the engine binary would
  need js-coroutines, so the Lexbench count would be read from that binary. Not implemented
  unless the owner orders it.

## Consequences

- `cargo install webfold` now installs binaries that pass 1,925 of 1,928 Lexbench tasks.
- The library's default build is heavier by `corosensei`; `default-features = false` remains the
  documented lean build and still carries zero `corosensei`.
- The no-default proof stays a gate (`cargo check -p webfold --no-default-features`), with the
  receipt under `benchmarks/rerun/2026-12-15/`.
