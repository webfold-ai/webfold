#!/usr/bin/env bash
# Measure parser latency on the same fixtures the field-parity oracle replays.
# Per-fixture: time `webfold serp <engine> <fixture> <base>` three times, write
# JSONL. Per-engine: also run `go test -bench` against the openserp parser units
# so the comparison is between webfold (Rust) and openserp (Go) on the same
# fixture bytes.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../../" && pwd)
bench="$root/bench/competitive/openserp"
# The pinned openserp checkout is an external input; this bench repo does not carry it.
scratch=${OPENSERP_SCRATCH:-}
upstream="$scratch/upstream"
# The webfold release binary is built in the parent webfold product repo, which this
# bench repo does not carry. WEBFOLD_BIN must name it; no path is assumed here.
binary=${WEBFOLD_BIN:-}

if [ -z "$binary" ] || [ ! -x "$binary" ]; then
  echo "missing binary: ${binary:-<unset>}" >&2
  echo "run: WEBFOLD_BIN=<path to a release webfold binary> (cargo build --release --bin webfold --features native, in the webfold repo)" >&2
  exit 2
fi
if [[ -z "$scratch" || ! -d "$upstream" ]]; then
  printf 'BLOCKED: OPENSERP_SCRATCH must name a directory holding the pinned openserp checkout (upstream/).\n' >&2
  exit 78
fi
# Every engine loop below skips a missing testdata dir, so an upstream checkout carrying
# none would yield an empty perf summary that reads as a measurement. Refuse instead.
fixture_engines=0
for e in baidu bing duckduckgo ecosia google yandex; do [[ -d "$upstream/$e/testdata" ]] && fixture_engines=$((fixture_engines+1)); done
if (( fixture_engines == 0 )); then
  printf 'BLOCKED: %s carries no openserp engine testdata (baidu/ bing/ duckduckgo/ ecosia/ google/ yandex/); refusing to write an empty perf summary.\n' "$upstream" >&2
  exit 78
fi
mkdir -p "$scratch/go-build" "$scratch/go-modcache" "$bench/raw/perf"

export GOCACHE="$scratch/go-build"
export GOMODCACHE="$scratch/go-modcache"
export GOTOOLCHAIN=local

perf_jsonl="$bench/raw/perf/webfold-serp-perf.jsonl"
> "$perf_jsonl"

engines=(baidu bing duckduckgo ecosia google yandex)
for engine in "${engines[@]}"; do
  case "$engine" in
    baidu) base="https://www.baidu.com/" ;;
    bing) base="https://www.bing.com/" ;;
    duckduckgo) base="https://duckduckgo.com/" ;;
    ecosia) base="https://www.ecosia.org/" ;;
    google) base="https://www.google.com/" ;;
    yandex) base="https://yandex.com/" ;;
  esac
  testdir="$upstream/$engine/testdata"
  [ -d "$testdir" ] || continue
  for f in "$testdir"/search_*.html; do
    [ -f "$f" ] || continue
    name=$(basename "$f")
    bytes=$(stat -c%s "$f")
    times_ms=""
    for rep in 1 2 3; do
      start_ns=$(date +%s%N)
      "$binary" serp "$engine" "$f" "$base" >/dev/null 2>&1 || true
      end_ns=$(date +%s%N)
      ms=$(awk -v s="$start_ns" -v e="$end_ns" 'BEGIN { printf "%.6f", (e-s)/1e9 }')
      times_ms="$times_ms,$ms"
    done
    times_ms="${times_ms#,}"
    min_ms=$(echo "$times_ms" | tr ',' '\n' | sort -g | head -1)
    bytes_per_sec=$(awk -v b="$bytes" -v t="$min_ms" 'BEGIN { if (t>0) printf "%d", b/(t/1000); else print 0 }')
    python3 -c "
import json, sys
row = {
    'engine': '$engine',
    'fixture': '$name',
    'bytes': $bytes,
    'wall_secs': [$times_ms],
    'min_secs': $min_ms,
    'bytes_per_sec_min': $bytes_per_sec,
}
sys.stdout.write(json.dumps(row) + '\n')
" >> "$perf_jsonl"
  done
done

# 2. Run go test -bench on each engine's parser unit. -benchtime=3x runs each
#    benchmark 3 times so we get a median. The openserp parser units are
#    `func BenchmarkParse<Baidu|Bing|DDG|Ecosia|Google|Yandex>HTML(b
#    *testing.B)`-shaped; we look at them all.
bench_log="$bench/raw/perf/upstream-parser-bench.txt"
(
  cd "$upstream"
  go test -bench='BenchmarkParse.*HTML' -benchtime=3x -run=NONE \
    ./baidu ./bing ./duckduckgo ./ecosia ./google ./yandex
) > "$bench_log" 2>&1 || true

# 3. Aggregate webfold timings per engine.
WEBFOLD_PERF_JSONL="$perf_jsonl" WEBFOLD_BIN="$binary" python3 - <<'PY' > "$bench/raw/perf/summary.json"
import json, os, statistics, pathlib
perf_lines = []
with open(os.environ['WEBFOLD_PERF_JSONL']) as f:
    for line in f:
        perf_lines.append(json.loads(line))

by_engine = {}
for r in perf_lines:
    by_engine.setdefault(r['engine'], []).append(r)

per_engine = []
for engine, items in sorted(by_engine.items()):
    mins = [r['min_secs'] for r in items]
    medians = [statistics.median(r['wall_secs']) for r in items]
    bytes_total = sum(r['bytes'] for r in items)
    time_total_min = sum(mins)
    per_engine.append({
        'engine': engine,
        'fixtures': len(items),
        'wall_secs_per_fixture': {
            'min_of_mins': round(min(mins), 6),
            'max_of_mins': round(max(mins), 6),
            'mean_of_min': round(statistics.mean(mins), 6),
            'mean_median': round(statistics.mean(medians), 6),
        },
        'total_bytes': bytes_total,
        'total_wall_secs_if_sequential': round(time_total_min, 6),
        'aggregate_kib_per_sec': round(bytes_total / 1024.0 / max(time_total_min, 1e-9), 1),
    })

print(json.dumps({
    'webfold_release_binary': os.environ['WEBFOLD_BIN'],
    'openserp_revision': '29c7b0fbe09640160efcfc1f1e04e60e0fbe60e9',
    'openserp_bench_log': 'raw/perf/upstream-parser-bench.txt',
    'engines': [r['engine'] for r in per_engine],
    'engines_count': len(per_engine),
    'per_engine': per_engine,
    'fixtures_count': len(perf_lines),
}, indent=2))
PY

cat "$bench/raw/perf/summary.json"
