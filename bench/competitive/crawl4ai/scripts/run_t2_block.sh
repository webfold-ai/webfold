#!/usr/bin/env bash
# One serialized T2 arm. The local fixture server starts before the timer and
# stops after the arm; the selected runner owns its recorded timing boundary.
set -euo pipefail

arm=${1:?usage: run_t2_block.sh crawl4ai|webfold block-NN port output-json}
block=${2:?}
port=${3:?}
out=${4:?}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../../" && pwd)
bench="$root/bench/competitive/crawl4ai"
fixture="$bench/fixtures/hermetic-v1/$block"
out="$(cd "$(dirname "$out")" && pwd)/$(basename "$out")"
resource="${out%.json}.resource.txt"
urls="$bench/raw/$block-urls.json"
# External inputs. This bench repo carries neither the pinned upstream checkout nor the
# release binary; both are built or cloned outside it, so both are named here rather
# than assumed to live under some root.
crawl4ai_scratch=${CRAWL4AI_SCRATCH:-}
binary=${WEBFOLD_BIN:-}
# Every guard below precedes the first write, so a refusal leaves no directory, no URL
# list and no result file. make_urls.py globs page_*.html and writes [] for an absent
# block, which would time zero documents and record that as a measurement.
if [ "$arm" != crawl4ai ] && [ "$arm" != webfold ]; then
  echo "unknown arm: $arm" >&2
  exit 2
fi
if [ ! -d "$fixture" ]; then
  printf 'BLOCKED: %s is not a fixture block directory; run-order.json names block-00 through block-05 under %s.\n' "$fixture" "$bench/fixtures/hermetic-v1" >&2
  exit 78
fi
if [ "$arm" = crawl4ai ]; then
  if [[ -z "$crawl4ai_scratch" || ! -d "$crawl4ai_scratch/upstream/crawl4ai" ]]; then
    printf 'BLOCKED: CRAWL4AI_SCRATCH must name a directory holding the pinned crawl4ai checkout at upstream/crawl4ai (unclecode/crawl4ai@862f6bccb9c063f49b9d42701baa0eea17a4993f, pinned in bench/competitive/upstreams.json); this bench repo does not carry it.\n' >&2
    exit 78
  fi
else
  if [[ -z "$binary" || ! -x "$binary" ]]; then
    printf 'BLOCKED: WEBFOLD_BIN must name an executable webfold release binary; this bench repo does not carry it.\n' >&2
    exit 78
  fi
fi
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
  cd "$crawl4ai_scratch/upstream/crawl4ai"
  /usr/bin/time -f '%e %U %S %M' -o "$resource" uv run --frozen python "$bench/scripts/run_crawl4ai_job.py" --urls-json "$urls" --concurrency 4 --out "$out"
else
  # The fixture server is loopback, so this arm runs webfold with its documented loopback
  # allowance for this process only. It belongs to the bench, not to the transport adapter:
  # the adapter keeps behaving like production.
  WEBFOLD_ALLOW_LOOPBACK=1 /usr/bin/time -f '%e %U %S %M' -o "$resource" python3 "$bench/scripts/run_webfold_job.py" --urls-json "$urls" --concurrency 4 --binary "$binary" --out "$out"
fi
