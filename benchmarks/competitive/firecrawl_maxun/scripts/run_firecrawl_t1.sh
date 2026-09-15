#!/usr/bin/env bash
set -euo pipefail

root=/home/ctown/projects/webfold
bench=$root/benchmarks/competitive/firecrawl_maxun
binary=${WEBFOLD_CONTENT_BINARY:-/home/ctown/projects/.agent-work/cargo-target/release/examples/content_demo_bench}
firecrawl_bin=$bench/scripts/firecrawl-current/firecrawl-current-adapter

(cd $bench/scripts/firecrawl-current && GOTOOLCHAIN=local go build -o $firecrawl_bin .)
printf '{"id":"t1_article","path":"%s/fixtures/t1_article.html","repeats":25}\n' "$bench" |
  "$firecrawl_bin" > "$bench/raw/firecrawl-t1-component.json"
python3 "$root/benchmarks/competitive/crawl4ai/scripts/run_content_adapter.py" \
  --fixture-dir "$bench/fixtures" --binary "$binary" --repeats 25 \
  --out "$bench/raw/webfold-t1-component.json"
