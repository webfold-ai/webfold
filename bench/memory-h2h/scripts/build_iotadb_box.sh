#!/usr/bin/env bash
# Build the pinned iotaDB server ON THE BOX and write the pin beside it, so the harness can refuse a binary that is
# not the one the run claims.
#
#   IOTADB_SHA=<40-hex commit> bash bench/scripts/build_iotadb_box.sh
#
# The source is a FRESH worktree of the box's iotadb checkout at the pinned commit (the checkout itself is another
# worker's and is never touched). The pin file is "<source sha> <binary sha256>"; the harness compares both.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
want=${IOTADB_SHA:?pinned iotadb commit}
repo=${IOTADB_REPO:-/home/ctown-admin/factory/.src/iotadb-main}
src=${IOTADB_WORKTREE:-/home/ctown-admin/factory/.src/iotadb-pin}
tgt=${IOTADB_TARGET:-/home/ctown-admin/factory/.target/iotadb-pin}

mkdir -p "$src" "$tgt"
cd "$repo"
git fetch --quiet origin || true
if [ ! -d "$src/.git" ] && [ ! -f "$src/.git" ]; then
  git worktree add --detach "$src" "$want"
fi
cd "$src"
[ "$(git rev-parse HEAD)" = "$want" ] || { echo "the pinned worktree is at $(git rev-parse HEAD), want $want" >&2; exit 1; }
git checkout --quiet -- . || true
CARGO_TARGET_DIR="$tgt" cargo build --release -p iotadb-server
mkdir -p "$here/bin"
cp "$tgt/release/iotadb-server" "$here/bin/iotadb-server"
echo "$want $(sha256sum "$here/bin/iotadb-server" | cut -d' ' -f1)" > "$here/bin/iotadb-server.pin"
cat "$here/bin/iotadb-server.pin"
