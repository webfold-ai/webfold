#!/usr/bin/env bash
set -euo pipefail

root=/home/ctown/projects
scratch="$root/.agent-work/webfold-competitive/openserp"
mkdir -p "$scratch/go-build" "$scratch/go-modcache" "$scratch/bin" "$root/webfold/benchmarks/competitive/openserp/raw"

export GOCACHE="$scratch/go-build"
export GOMODCACHE="$scratch/go-modcache"
export GOTOOLCHAIN=local

(
  cd "$scratch/oracle"
  go build -o "$scratch/bin/openserp-fixture-oracle" .
)
"$scratch/bin/openserp-fixture-oracle" --upstream-root "$scratch/upstream" \
  > "$root/webfold/benchmarks/competitive/openserp/raw/openserp-oracle.jsonl"
