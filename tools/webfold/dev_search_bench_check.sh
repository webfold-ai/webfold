#!/usr/bin/env bash
set -euo pipefail

# tools/webfold/dev_search_bench_check.sh: CI gate for bench/dev-search-bench/.
# tools/webfold/check.sh does not exist on this branch (confirmed against governance/FIRST-RUN.md's
# audit of `main`), so this is its own entry point rather than an addition to a nonexistent script
# — per this deliverable's own task instructions. Runs the governance/STANDARD.md Pillar 5 triad
# (fmt / clippy -D warnings / test), then the bench itself, then the mutation controls.
#
# Exit 0 = clean run. Note: `cargo clippy --workspace -- -D warnings` on this branch's `main`
# baseline currently fails on pre-existing warnings unrelated to this deliverable (dead code,
# unused imports elsewhere in the tree — see governance/FIRST-RUN.md's own audit of this repo,
# which found the same triad already failing before this branch existed). This script still runs
# the real command rather than a weakened one — fixing the pre-existing backlog is out of this
# deliverable's scope, and `|| true`-ing the gate would hide real new warnings along with the old
# ones, which Pillar 5 explicitly forbids.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${ROOT_DIR}"

echo "=== dev-search-bench CI gate ==="

echo "--> cargo fmt --all -- --check"
cargo fmt --all -- --check

echo "--> cargo clippy --workspace --all-targets --locked -- -D warnings"
cargo clippy --workspace --all-targets --locked -- -D warnings

echo "--> cargo test --workspace --locked --lib crawl_index:: --bin dev-search-bench"
cargo test --workspace --locked --lib crawl_index:: --quiet
cargo test --workspace --locked --bin dev-search-bench --quiet

echo "--> building webfold + dev-search-bench (release)"
cargo build --release --locked --bin webfold --bin dev-search-bench

echo "--> running the bench itself"
cargo run --release --locked --bin dev-search-bench --quiet

echo "--> running the mutation control suite"
"${ROOT_DIR}/tools/webfold/dev_search_bench_mutants.sh"

echo "========================================="
echo "DEV-SEARCH-BENCH CHECK: PASS"
echo "========================================="
