#!/usr/bin/env bash
set -euo pipefail

root=/home/ctown/projects
bench="$root/webfold/benchmarks/competitive/openserp"
scratch="$root/.agent-work/webfold-competitive/openserp"
binary="$root/.agent-work/cargo-target/release/webfold"

"$bench/scripts/run_upstream_units.sh"
"$bench/scripts/run_oracle.sh"
python3 "$bench/scripts/normalize.py" \
  --input "$bench/raw/openserp-oracle.jsonl" \
  --output "$bench/raw/openserp-normalized.jsonl"
python3 "$bench/scripts/run_webfold_probe.py" \
  --oracle "$bench/raw/openserp-oracle.jsonl" \
  --upstream-root "$scratch/upstream" \
  --binary "$binary" \
  --raw-dir "$bench/raw/webfold" \
  --output "$bench/raw/webfold-probe.jsonl"
