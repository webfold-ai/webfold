#!/usr/bin/env bash
# One serialized T2 arm. The local fixture server starts before the timer and
# stops after the arm; the selected runner owns its recorded timing boundary.
set -euo pipefail

arm=${1:?usage: run_t2_block.sh crawl4ai|webfold block-NN port output-json}
block=${2:?}
port=${3:?}
out=${4:?}
root=/home/ctown/projects
bench="$root/webfold/benchmarks/competitive/crawl4ai"
fixture="$bench/fixtures/hermetic-v1/$block"
out="$(cd "$(dirname "$out")" && pwd)/$(basename "$out")"
resource="${out%.json}.resource.txt"
urls="$bench/raw/$block-urls.json"
mkdir -p "$bench/raw"
python3 "$bench/scripts/make_urls.py" --fixture-dir "$fixture" --port "$port" --out "$urls"
python3 -m http.server "$port" --directory "$fixture" >"$bench/raw/$block-server-$arm.log" 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" 2>/dev/null || true; wait "$server_pid" 2>/dev/null || true; }
trap cleanup EXIT
for _ in $(seq 1 30); do
  if curl -fsS "http://127.0.0.1:$port/index.html" >/dev/null; then break; fi
  sleep 0.1
done
curl -fsS "http://127.0.0.1:$port/index.html" >/dev/null
if [ "$arm" = crawl4ai ]; then
  cd "$root/.agent-work/webfold-competitive/crawl4ai/upstream/crawl4ai"
  /usr/bin/time -f '%e %U %S %M' -o "$resource" uv run --frozen python "$bench/scripts/run_crawl4ai_job.py" --urls-json "$urls" --concurrency 4 --out "$out"
elif [ "$arm" = webfold ]; then
  /usr/bin/time -f '%e %U %S %M' -o "$resource" python3 "$bench/scripts/run_webfold_job.py" --urls-json "$urls" --concurrency 4 --binary "$root/.agent-work/cargo-target/release/webfold" --out "$out"
else
  echo "unknown arm: $arm" >&2
  exit 2
fi
