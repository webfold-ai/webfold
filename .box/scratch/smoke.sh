#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."  # worktree root
echo "[smoke] pwd=$(pwd)"
echo "[smoke] crate list (cargo metadata):"
cargo metadata --format-version 1 --no-deps 2>/dev/null | head -c 400
echo
echo "[smoke] cargo check -p webfold-exad:"
cargo check -p webfold-exad --offline 2>&1 | tail -40 || true
