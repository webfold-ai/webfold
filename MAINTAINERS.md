# Maintainers

## Current Ownership

`webfold` is maintained by the twn/RnD fold-family maintainers.

## Responsibilities

- Keep the CLI and README examples aligned with the implemented commands.
- Preserve the zero-dependency core unless a dependency is forced by a measured boundary.
- Keep `chunk(i)` as an O(1) table read.
- Keep URL, WARC, and PDF helper process boundaries explicit.
- Update `SECURITY.md` and `THREATMODEL.md` when inputs, helpers, or trust boundaries change.
- Record benchmark changes in the README only when the command and corpus are reproducible.

## Review Checklist

Before merging a non-trivial change:

```bash
cargo fmt --check
cargo test
cargo clippy -- -D warnings
git diff --check
```

For extraction or performance changes, also run at least one smoke command:

```bash
webfold md <sample.html>
webfold chunk <sample.html> --size 4096 --jsonl
```

For benchmark claims, run the benchmark command from a release build:

```bash
cargo build --release
target/release/webfold warc <corpus.warc> --threads 16
```

## Release Checklist

1. Confirm `Cargo.toml` version and changelog/release notes are ready.
2. Run the review checklist.
3. Run the relevant smoke commands for changed surfaces.
4. Re-run benchmark commands if README numbers changed.
5. Confirm `ARCHITECTURE.md`, `THREATMODEL.md`, and `SECURITY.md` still match the code.
6. Tag and publish.

## Maintainer Handoff

A handoff should include:

- Current commit.
- Commands run.
- Open correctness or security risks.
- Any benchmark corpus path and command used for published numbers.
