#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../../" && pwd)
bench=$root/bench/competitive/firecrawl_maxun
# content_demo_bench is built in the parent webfold product repo, which this bench repo does not carry.
binary=${WEBFOLD_CONTENT_BINARY:-}
firecrawl_bin=$bench/scripts/firecrawl-current/firecrawl-current-adapter

if [[ -z "$binary" || ! -x "$binary" ]]; then printf 'BLOCKED: WEBFOLD_CONTENT_BINARY must name an executable content_demo_bench.\n' >&2; exit 78; fi
(cd "$bench/scripts/firecrawl-current" && GOTOOLCHAIN=local go build -o "$firecrawl_bin" .)
printf '{"id":"t1_article","path":"%s/fixtures/t1_article.html","repeats":25}\n' "$bench" |
  "$firecrawl_bin" > "$bench/raw/firecrawl-t1-component.json"
python3 "$root/bench/competitive/crawl4ai/scripts/run_content_adapter.py" \
  --fixture-dir "$bench/fixtures" --binary "$binary" --repeats 25 \
  --out "$bench/raw/webfold-t1-component.json"
