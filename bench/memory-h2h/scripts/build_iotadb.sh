#!/usr/bin/env bash
# Build iotadb-server from a pinned webfold-ai/iotadb commit, deleting every old output first so a stale binary cannot be
# picked up, and write bin/iotadb-server.pin = "<source sha> <binary sha256>". run_all.sh refuses to run without a pin
# that matches IOTADB_SHA, and the harness refuses a binary whose sha256 differs from the pin.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
src=${IOTADB_SRC:?path to a webfold-ai/iotadb checkout}; want=${IOTADB_SHA:?pinned commit}
cd "$src"
[ "$(git rev-parse HEAD)" = "$want" ] || { echo "iotadb checkout is at $(git rev-parse HEAD), pin is $want" >&2; exit 1; }
[ -z "$(git status --porcelain --untracked-files=no)" ] || { echo "iotadb checkout has local changes" >&2; exit 1; }
tgt=${CARGO_SLOT2_TARGET_DIR:-$HOME/.cache/cargo-target-lane2}
rm -f "$tgt/release/iotadb-server" "$here/bin/iotadb-server" "$here/bin/iotadb-server.pin"
~/.claude/bin/cargo-slot2 build --release -p iotadb-server
mkdir -p "$here/bin"; cp "$tgt/release/iotadb-server" "$here/bin/iotadb-server"
echo "$want $(sha256sum "$here/bin/iotadb-server" | cut -d' ' -f1)" > "$here/bin/iotadb-server.pin"
cat "$here/bin/iotadb-server.pin"
