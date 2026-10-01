#!/usr/bin/env bash
# Record CLI latency on the same fixtures the field-parity oracle replays.
# Per-fixture: time `webfold serp <engine> <fixture> <base>` three times, write
# JSONL. Per-engine: also run `go test -bench` against the openserp parser units
# as a separate measurement. CLI timing includes process startup and file I/O;
# Go benchmark timing is in process. These boundaries do not establish a parser
# speed ratio.
set -euo pipefail

root=/home/ctown/projects
bench="$root/webfold/benchmarks/competitive/openserp"
scratch="$root/.agent-work/webfold-competitive/openserp"
upstream="$scratch/upstream"
binary="$HOME/.cache/cargo-target/release/webfold"
mkdir -p "$scratch/go-build" "$scratch/go-modcache" "$bench/raw/perf"

export GOCACHE="$scratch/go-build"
export GOMODCACHE="$scratch/go-modcache"
export GOTOOLCHAIN=local

if [ ! -x "$binary" ]; then
  echo "missing binary: $binary" >&2
  echo "run: cargo build --release --bin webfold --features native" >&2
  exit 2
fi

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
    times_secs=""
    for rep in 1 2 3; do
      start_ns=$(date +%s%N)
      "$binary" serp "$engine" "$f" "$base" >/dev/null
      end_ns=$(date +%s%N)
      secs=$(awk -v s="$start_ns" -v e="$end_ns" 'BEGIN { printf "%.6f", (e-s)/1e9 }')
      times_secs="$times_secs,$secs"
    done
    times_secs="${times_secs#,}"
    min_secs=$(echo "$times_secs" | tr ',' '\n' | sort -g | head -1)
    bytes_per_sec=$(awk -v b="$bytes" -v t="$min_secs" 'BEGIN { if (t>0) printf "%d", b/t; else print 0 }')
    python3 -c "
import json, sys
row = {
    'engine': '$engine',
    'fixture': '$name',
    'bytes': $bytes,
    'wall_secs': [$times_secs],
    'min_secs': $min_secs,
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
) > "$bench_log" 2>&1

# 3. Aggregate webfold timings per engine.
python3 - <<'PY' > "$bench/raw/perf/summary.json"
import json, statistics, pathlib
perf_lines = []
with open('/home/ctown/projects/webfold/benchmarks/competitive/openserp/raw/perf/webfold-serp-perf.jsonl') as f:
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
        'aggregate_kib_per_sec': bytes_total / 1024.0 / max(time_total_min, 1e-9),
    })

print(json.dumps({
    'webfold_release_binary': '/home/ctown/.cache/cargo-target/release/webfold',
    'openserp_revision': '29c7b0fbe09640160efcfc1f1e04e60e0fbe60e9',
    'openserp_bench_log': 'raw/perf/upstream-parser-bench.txt',
    'engines': [r['engine'] for r in per_engine],
    'engines_count': len(per_engine),
    'per_engine': per_engine,
    'fixtures_count': len(perf_lines),
}, indent=2))
PY

cat "$bench/raw/perf/summary.json"
