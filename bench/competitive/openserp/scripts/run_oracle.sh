#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../../" && pwd)
bench="$root/bench/competitive/openserp"
# The openserp oracle source and the pinned openserp checkout are external inputs; this
# bench repo carries neither. OPENSERP_SCRATCH must name the directory holding them.
scratch=${OPENSERP_SCRATCH:-}
if [[ -z "$scratch" || ! -d "$scratch/oracle" || ! -d "$scratch/upstream" ]]; then
  printf 'BLOCKED: OPENSERP_SCRATCH must name a directory holding the openserp oracle source (oracle/) and the pinned openserp checkout (upstream/).\n' >&2
  exit 78
fi
mkdir -p "$scratch/go-build" "$scratch/go-modcache" "$scratch/bin" "$bench/raw"

export GOCACHE="$scratch/go-build"
export GOMODCACHE="$scratch/go-modcache"
export GOTOOLCHAIN=local

(
  cd "$scratch/oracle"
  go build -o "$scratch/bin/openserp-fixture-oracle" .
)
"$scratch/bin/openserp-fixture-oracle" --upstream-root "$scratch/upstream" \
  > "$bench/raw/openserp-oracle.jsonl"
