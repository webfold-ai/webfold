#!/usr/bin/env bash
set -euo pipefail

root=/home/ctown/projects
scratch="$root/.agent-work/webfold-competitive/openserp"
upstream="$scratch/upstream"
mkdir -p "$scratch/go-build" "$scratch/go-modcache" "$root/webfold/benchmarks/competitive/openserp/raw"

export GOCACHE="$scratch/go-build"
export GOMODCACHE="$scratch/go-modcache"
export GOTOOLCHAIN=local

# Explicitly parser-unit only: the six listed packages and parse_html tests.
# This excludes integration/browser/search tests and makes no network request.
regex='^TestParse(Baidu|Bing|DDG|Ecosia|Yandex)?HTML'
(
  cd "$upstream"
  go test ./baidu ./bing ./duckduckgo ./ecosia ./google ./yandex -count=1 -run "$regex"
) 2>&1 | tee "$root/webfold/benchmarks/competitive/openserp/raw/upstream-parser-units.txt"
