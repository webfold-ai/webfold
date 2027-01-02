#!/usr/bin/env bash
# Compile with the selected Telos checkout and its actual lockfile. No job submission.
set -euo pipefail
source_dir=$(cd "$(dirname "$0")" && pwd)
telos=$(cd "${1:?provide Telos checkout}" && pwd)
dir=$(mktemp -d)
trap 'rm -rf -- "$dir"' EXIT
git -C "$telos" archive HEAD | tar -x -C "$dir"
mkdir -p "$dir/telos-runtime/examples"
cp "$source_dir/submit.rs" "$dir/telos-runtime/examples/webfold_audit.rs"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$dir/target}"
cd "$dir"
cargo check --locked --offline -j1 -p telos-runtime --example webfold_audit
