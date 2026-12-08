# tas-media-proxy vs upstream imgproxy — cache-state-matched cold/hot benchmark

Date: 2026-09-20
Author: automated benchmark run (Claude agent), on request from Clay Townsend

## Why this file exists

`webfold-ai/tas-media-proxy`'s `BENCHMARK_RESULTS.md` (repo root, not touched by this
file) reports **308.08 req/s** for tas-media-proxy (explicitly labelled "Lorelake
warm" / cache-hit) against **79.62 req/s** for upstream imgproxy, a 3.87x claim.
The imgproxy figure is lifted from `image-servers-benchmark/results/x86_64.md`
("### imgproxy" / JPEG section), which is imgproxy.net's own steady-state,
5-minute, 2-VU benchmark cycling through the whole 300-file DIV2K dataset. That
number is **not labelled cold or hot**, and imgproxy has **no server-side
response cache** at all (confirmed below), so it isn't obviously comparable to a
number that tas-media-proxy explicitly generated from a warm Lorelake cache hit.

This file replaces that comparison with a benchmark that explicitly matches
cache state on both sides: cold (first-touch, guaranteed cache miss on both
systems) vs cold, and hot (repeated identical request, cache-hit-eligible on
both systems) vs hot.

**This file does not modify, delete, or supersede
`webfold-ai/tas-media-proxy/BENCHMARK_RESULTS.md`.** It is new, independent, local
documentation only, per instructions.

## Setup

- **Host**: Linux x86_64, 16 vCPU, 15 GiB RAM (dev workstation, not the
  original benchmark's hardware — numbers below are internally comparable to
  each other on this run, not to the numbers in the repo's
  `BENCHMARK_RESULTS.md` or `results/x86_64.md`, which were measured on
  different hardware at a different time).
- **Harness**: `/home/user/projects/image-servers-benchmark/` (imgproxy.net's
  own multi-competitor Docker Compose + k6 harness). `tas-media-proxy/` was
  already scaffolded in `docker-compose.yml` with a working `Dockerfile` and a
  prebuilt `tas-media-proxy` binary (x86_64 ELF, matches host arch) — **no
  Makefile/compose wiring changes were needed**, it just wasn't ever invoked.
- **Services run**: `nginx` (origin, serves `dataset/` — the real DIV2K
  validation set, 100 images x {jpg,png,webp} = 300 files, already prepared by
  the repo's `prepare_dataset.py`/Makefile), `imgproxy` (`darthsim/imgproxy:latest`,
  official image, no `IMGPROXY_CACHE*` env set — i.e. run with its default,
  cacheless configuration, same as the repo's existing `docker-compose.yml`),
  and `tas-media-proxy` (built from `image-servers-benchmark/tas-media-proxy/Dockerfile`,
  which wraps the prebuilt binary from `webfold-ai/tas-media-proxy`, `BIND=0.0.0.0:80
  ALLOW_UNSIGNED=1 ALLOW_PRIVATE_NETWORKS=1`, Lorelake cache is in-process —
  confirmed by reading `webfold-ai/tas-media-proxy/src/cache.rs`: `LorelakeMediaCache`
  wraps `bedrock::iotadb::Lorelake` directly in the process, no external cache
  service required).
- Neither container has a CPU/memory limit set (`docker inspect ... NanoCpus /
  Memory` both `0` for both containers) — resources are matched/unconstrained
  for both.
- **Load generator**: `k6` v0.54.0 — no `k6` was on `$PATH` and there is no
  passwordless way to install a system package, so I downloaded the official
  static release tarball (`k6-v0.54.0-linux-amd64.tar.gz` from
  `github.com/grafana/k6/releases`, no sudo required, extracted locally to a
  binary in the working directory) and ran it as a **host binary** against the
  containers' published ports (`nginx:9001`, `imgproxy:9002`,
  `tas-media-proxy:9005` — all mapped in the existing `docker-compose.yml`),
  rather than the repo's default of running k6 inside its own container. This
  is behaviourally equivalent (same HTTP requests, same containers under
  test) and was necessary because no k6 Docker image pull / k6 binary was
  pre-provisioned.
- **Dataset**: the real DIV2K validation set already present in
  `image-servers-benchmark/dataset/` (100 source images, `.jpg`/`.png`/`.webp`
  variants, `list.txt` has 300 entries — no substitute dataset was needed).
- **Transform under test**: `rs:fit:512:512/f:jpg/q:80` (imgproxy/tas-media-proxy
  share the same URL DSL), matching the repo's own `Makefile` defaults
  (`WIDTH=512 HEIGHT=512`) and the JPEG scenario in `results/x86_64.md`.
- Two new k6 scripts were added to `image-servers-benchmark/` (not committed,
  not requested to be committed): `coldrun.js` (shared-iterations executor,
  `iterations = urls.length`, 2 VUs, each URL in the list requested **exactly
  once** across the whole run — guarantees first-touch/cache-miss for every
  request) and `hotrun.js` (fixed small URL set, 2 VUs, cycled repeatedly for
  a fixed duration — every URL after its first hit is cache-hit-eligible).

## Exact commands run

```bash
# bring up the three services (matched, unconstrained resources)
cd /home/user/projects/image-servers-benchmark
docker compose up -d --wait nginx imgproxy tas-media-proxy

# k6 binary (no sudo, static release tarball)
curl -sL https://github.com/grafana/k6/releases/download/v0.54.0/k6-v0.54.0-linux-amd64.tar.gz -o k6.tar.gz
tar xzf k6.tar.gz
cp k6-v0.54.0-linux-amd64/k6 ./k6 && chmod +x ./k6

# COLD: 100 distinct jpg sources (0801.jpg .. 0900.jpg), each requested exactly once
TOOL=imgproxy       PORT=9002 EXT=jpg WIDTH=512 HEIGHT=512 ./k6 run coldrun.js
TOOL=tas-media-proxy PORT=9005 EXT=jpg WIDTH=512 HEIGHT=512 ./k6 run coldrun.js

# HOT: warm 5 jpg sources once each, then hammer the same 5 URLs for 20s @ 2 VUs
for f in 0801.jpg 0802.jpg 0803.jpg 0804.jpg 0805.jpg; do
  curl -s -o /dev/null -w "%{http_code} %{time_total}\n" \
    "http://localhost:9002/unsafe/rs:fit:512:512/f:jpg/q:80/plain/http://nginx/$f"
done
for f in 0801.jpg 0802.jpg 0803.jpg 0804.jpg 0805.jpg; do
  curl -s -o /dev/null -w "%{http_code} %{time_total}\n" \
    "http://localhost:9005/unsafe/rs:fit:512:512/f:jpg/q:80/plain/http://nginx/$f"
done
TOOL=imgproxy       PORT=9002 EXT=jpg WIDTH=512 HEIGHT=512 DURATION=20s ./k6 run hotrun.js
TOOL=tas-media-proxy PORT=9005 EXT=jpg WIDTH=512 HEIGHT=512 DURATION=20s ./k6 run hotrun.js
```

Note on methodology correction made mid-run: the first hot-run attempt used a
disjoint set of `.png` source files (to guarantee they hadn't been touched by
the cold run) while the cold run used `.jpg` sources. That confounds cache
state with source-format decode cost (PNG decode is more expensive than JPEG
decode) and would have made the hot/cold comparison invalid. It was
discarded and redone using the **same `.jpg` file pool** for both cold and
hot (the hot set is 5 of the 100 files already touched by the cold run), so
the only variable between cold and hot is cache state, not source format.

## Results

### Cold vs cold (first-touch, guaranteed cache miss on both systems)

100 unique jpg sources, each requested exactly once, 2 VUs, 512x512 fit, jpg q80 output.

| System | req/s | median | p90 | p95 | min | max |
|---|---|---|---|---|---|---|
| imgproxy (upstream, no server cache) | **48.98** | 41.17 ms | 49.81 ms | 53.74 ms | 24.14 ms | 64.91 ms |
| tas-media-proxy (cold, no cache entry yet) | **18.70** | 101.17 ms | 160.27 ms | 173.21 ms | 4.1 ms | 194.32 ms |

**Cold-cold verdict: tas-media-proxy is ~2.6x slower than upstream imgproxy** on
first-touch requests (18.70 req/s vs 48.98 req/s; 101.17 ms vs 41.17 ms
median). This is the opposite of the headline 3.87x claim, and is the honest
answer to "was the imgproxy comparison number cold or hot" — under matched
cold conditions, tas-media-proxy's own from-scratch transform path is
currently the slower one.

### Hot vs hot (same 5 URLs, warmed once, then hit repeatedly for 20s @ 2 VUs)

| System | req/s | median | p90 | p95 | min | max |
|---|---|---|---|---|---|---|
| imgproxy (upstream, no server cache — every hit reprocesses) | **52.99** | 36.70 ms | 46.79 ms | 51.00 ms | 22.33 ms | 70.86 ms |
| tas-media-proxy (Lorelake cache hit on every request after warm-up) | **695.34** | 1.96 ms | 3.83 ms | 4.36 ms | 0.75 ms | 10.95 ms |

**Hot-hot verdict: tas-media-proxy is ~13.1x faster than upstream imgproxy**
(695.34 req/s vs 52.99 req/s; 1.96 ms vs 36.70 ms median) once its
content-addressed cache is warm. imgproxy's hot number (52.99 req/s) is
statistically indistinguishable from its own cold number (48.98 req/s) —
confirmed empirically (source: `darthsim/imgproxy:latest`, no
`IMGPROXY_CACHE*` env configured), imgproxy has **no server-side result
cache**; repeating the same URL against it does not speed it up, it
reprocesses the source image every time. This was also directly verified with
single `curl` requests before the k6 runs (imgproxy: 57.6 ms first hit → 31.6 ms
second hit, a small OS/TCP-warmth effect, not a cache hit; tas-media-proxy:
100.1 ms first hit → 3.3 ms second hit, a real cache hit).

### Combined table

| Comparison | imgproxy | tas-media-proxy | Ratio |
|---|---|---|---|
| Cold req/s | 48.98 | 18.70 | tas-media-proxy is **0.38x** (2.6x slower) |
| Hot req/s | 52.99 | 695.34 | tas-media-proxy is **13.1x** faster |
| Cold median latency | 41.17 ms | 101.17 ms | tas-media-proxy is **2.5x slower** |
| Hot median latency | 36.70 ms | 1.96 ms | tas-media-proxy is **18.7x faster** |

## Interpretation

The original 3.87x claim compared tas-media-proxy's best case (warm Lorelake
cache hit) against imgproxy's only case (imgproxy has no server-side cache, so
its number is always effectively "cold" — confirmed empirically above, not
assumed). That comparison wasn't wrong about imgproxy's number being
representative of imgproxy (imgproxy genuinely has no faster mode to fall
back on), but it was an apples-to-oranges comparison of tas-media-proxy's
best case to imgproxy's only case, and it obscured that **tas-media-proxy's
own cold/uncached path is currently slower than imgproxy**, not faster. The
real, honest story has two halves:

1. On first-touch/uncached requests, tas-media-proxy is currently ~2.6x
   slower than upstream imgproxy (this run: 18.70 vs 48.98 req/s).
2. On repeated/cached requests, tas-media-proxy is ~13.1x faster than
   upstream imgproxy, because imgproxy architecturally has no server-side
   cache to benefit from repetition, and tas-media-proxy does (this run:
   695.34 vs 52.99 req/s).

Whether the 13.1x hot number is a fair "headline" comparison depends on
whether tas-media-proxy is meant to be evaluated as a drop-in imgproxy
replacement (where cache hit rate in production would determine the blended
number) or specifically as "how fast is Lorelake once populated" (where
695.34 req/s / 1.96ms median is the real, measured number). Either framing
should disclose the cold-path regression found here.

## Blockers / caveats

- No `k6` docker image was pulled for this run (avoided to save time given a
  working host binary was available); this does not change what was measured,
  only how the load was generated (host binary vs k6-in-container), and both
  hit the same containers over the same published ports.
- `thumbor` and `imagor` services in the harness were not started for this run
  — out of scope (task only asked for tas-media-proxy vs upstream imgproxy).
- This run is on different hardware than both `BENCHMARK_RESULTS.md` and
  `results/x86_64.md`, so none of the absolute req/s numbers across those
  three documents should be compared directly to each other — only the
  cold-vs-cold and hot-vs-hot pairs measured together, on the same host, in
  this run, are directly comparable.
- Single run per condition (no repeated trials / variance bars). Given the
  hot-vs-cold gap for tas-media-proxy is >30x internally consistent
  (101.17 ms → 1.96 ms) and the imgproxy cold/hot numbers already
  cross-validate each other (48.98 vs 52.99 req/s, as expected for a system
  with no cache), the qualitative conclusion (cold regression + hot win) is
  not sensitive to single-run noise at this magnitude, but exact figures
  should not be treated as more precise than a single 20-100 request sample
  warrants.
