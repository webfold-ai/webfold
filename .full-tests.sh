#!/bin/sh
# Full webfold lib + mcp-bin test and clippy counts for one tree (baseline or branch). Same commands both sides.
set -u
export RUSTUP_TOOLCHAIN=stable
OUT=.box/full; mkdir -p "$OUT"
run() { n=$1; shift; timeout 1800 "$@" > "$OUT/$n.log" 2>&1; rc=$?; echo "== $n rc=$rc $(grep -aE '^test result' $OUT/$n.log | tr '\n' ' ' | cut -c1-220)"; }
run lib_tests cargo test -p webfold --lib
run mcp_bin_tests cargo test --bin webfold-mcp
run clippy_lib cargo clippy -p webfold --lib -- -D warnings
run clippy_mcp cargo clippy --bin webfold-mcp -- -D warnings
