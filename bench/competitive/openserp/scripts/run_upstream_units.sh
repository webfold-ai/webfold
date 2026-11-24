#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../../" && pwd)
bench="$root/bench/competitive/openserp"
# The pinned openserp checkout is an external input; this bench repo does not carry it.
scratch=${OPENSERP_SCRATCH:-}
upstream="$scratch/upstream"
if [[ -z "$scratch" || ! -d "$upstream" ]]; then
  printf 'BLOCKED: OPENSERP_SCRATCH must name a directory holding the pinned openserp checkout (upstream/).\n' >&2
  exit 78
fi
mkdir -p "$scratch/go-build" "$scratch/go-modcache" "$bench/raw"

export GOCACHE="$scratch/go-build"
export GOMODCACHE="$scratch/go-modcache"
export GOTOOLCHAIN=local

# Explicitly parser-unit only: the six listed packages and parse_html tests.
# This excludes integration/browser/search tests and makes no network request.
regex='^TestParse(Baidu|Bing|DDG|Ecosia|Yandex)?HTML'
(
  cd "$upstream"
  go test ./baidu ./bing ./duckduckgo ./ecosia ./google ./yandex -count=1 -run "$regex"
) 2>&1 | tee "$bench/raw/upstream-parser-units.txt"
