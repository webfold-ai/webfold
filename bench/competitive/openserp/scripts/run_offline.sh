#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../../" && pwd)
bench="$root/bench/competitive/openserp"
# The pinned openserp checkout and the webfold release binary are external inputs, built in
# the parent webfold product repo; this bench repo carries neither, so both must be named.
scratch=${OPENSERP_SCRATCH:-}
binary=${WEBFOLD_BIN:-}
if [[ -z "$scratch" || ! -d "$scratch/upstream" ]]; then
  printf 'BLOCKED: OPENSERP_SCRATCH must name a directory holding the pinned openserp checkout (upstream/).\n' >&2
  exit 78
fi
if [[ -z "$binary" || ! -x "$binary" ]]; then
  printf 'BLOCKED: WEBFOLD_BIN must name an executable webfold release binary.\n' >&2
  exit 78
fi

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
