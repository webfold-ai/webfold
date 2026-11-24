#!/usr/bin/env bash
# maw 1.0.5 over a localhost-served copy of exactly the corpus pages (root-served; maw resolves relative links against
# the origin root). 3 fresh crawl attempts per site (attempt count + success count are in the result); queries run
# against the last successful archive. maw has no source URL on a hit, so hits are mapped back to pages by 6-word
# shingles; the unmapped share is reported. Every `maw find` is a Node process: query timing uses a 40-query sample.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=${OUT:-results}; mkdir -p "$OUT"
export MH2H_UPSTREAM_PINS="maw=1.0.5"
port=18400
for site in rbe blog rfcs; do
  split=heldout; [ "$site" = rbe ] && split=dev
  rm -rf work/maw-$site work/maw-$site.best.mv2
  MH2H_TIMING_SAMPLE=40 ./bin/memory-h2h run --system maw --site-root work/site-$site --port $port \
    --docs corpus/$site.jsonl --queries queries/$split-$site.jsonl,queries/hand-$site.jsonl \
    --work work/maw-$site --build-runs 3 --out "$OUT/maw.$site.json" > /dev/null
  port=$((port+1)); echo "done maw $site"
done
