#!/usr/bin/env bash
# Dev-site (rbe) selection of memvid's frame size ONLY; held-out sites are never touched here. Query-side settings are
# fixed to OR terms + sketch pre-filter off (the two failure modes found by probing; see REPORT). Fresh build per size.
# Choose by HAND-labelled nDCG@10 on rbe, ties broken by all-query nDCG@10, then freeze MEMVID_CHUNK for run_all.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=${OUT:-results/dev}; mkdir -p "$OUT"
export MH2H_UPSTREAM_PINS="memvid-core=2.0.140"
for c in 400 800 1200 1600 2400; do
  rm -rf work/dev-memvid-c$c
  ./bin/memory-h2h run --system memvid --chunk $c --or-query --no-sketch --docs corpus/rbe.jsonl \
    --queries queries/dev-rbe.jsonl,queries/hand-rbe.jsonl --work work/dev-memvid-c$c --out "$OUT/memvid-c$c.rbe.json" > /dev/null
  echo "done dev chunk=$c"
done
