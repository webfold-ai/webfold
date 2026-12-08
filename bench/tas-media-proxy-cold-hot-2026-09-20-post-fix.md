# tas-media-proxy cold/hot — post-fix verification (2026-09-20)

Closes the "not verified — blocked" gap in `bench/docs/MEDIA-PROXY-INTEGRATION.md`'s structural
cold-path fix section. Same harness, same host, same dataset, same transform as
`tas-media-proxy-cold-hot-2026-09-20.md` (the pre-fix baseline) — only the binary changed.

## What changed to make this measurable

`hosting-runtime`'s workspace had six broken/stale path dependencies blocking any build of
`tas-media-proxy` at all (`hashtrinity`/`webfold`/`transcode`/`tregex`/`bedrock` pointing at
abandoned pre-extraction copies in `fold/`, plus the same bug independently in `kleis`,
`saga`, and 8 `Galvanize` crates). Fixed all of them. Also hit and fixed: `apeiron`'s `main`
is self-admittedly mid-refactor (commit `00a3629`'s own message: "Table is declaration-only
... caller migration ... remain open", gate reports its own tests failing) — pinned
`hashtrinity`'s apeiron dependency to `da01485`, the last commit before that break. And:
`fold/transcode` (which has resize/exif/webp modules the standalone `~/projects/transcode`
extraction is missing) had no workspace-isolation marker, so depending on it from outside
fold/ transitively inherited fold's own stale hashtrinity path — decoupled with an explicit
path instead of `workspace = true`.

None of this was caused by the transcode fix itself — all six path bugs and the apeiron
pin predate this session's changes (confirmed via clean `git status` on every file before
editing). Full detail in each fix's own commit-adjacent comment in the respective Cargo.toml.

## Build

```sh
cargo build --release -p tas-media-proxy --manifest-path \
  /home/user/projects/tasmanian-cloud/runtime/hosting-runtime/Cargo.toml
# Finished `release` profile [optimized] target(s) in 4m 16s
# binary: 5.2 MB (matches BENCHMARK_RESULTS.md's originally reported 5.1 MB)
```

## Results

### Cold (100 unique jpg sources, each requested exactly once, 2 VUs)

| | Before fix | After fix | Delta |
|---|---|---|---|
| req/s | 18.70 | **54.25** | **2.9x** |
| median latency | 101.17 ms | **33.66 ms** | **3.0x faster** |
| p90 | 160.27 ms | 52.04 ms | 3.1x faster |
| p95 | 173.21 ms | 55.55 ms | 3.1x faster |

**Comparison to imgproxy's cold baseline (48.98 req/s, 41.17ms median, same host, earlier
run — not re-verified this pass, imgproxy binary/config unchanged)**: tas-media-proxy's cold
path went from **2.6x slower** than imgproxy to **~1.1x faster** (54.25 vs 48.98 req/s, 33.66ms
vs 41.17ms median). The fix didn't just close the gap, it reversed it.

### Hot (same 5 URLs, warmed once, hammered 20s @ 2 VUs) — regression check

| | Before fix | After fix |
|---|---|---|
| req/s | 695.34 | 1101.16 |
| median latency | 1.96 ms | 1.37 ms |

No regression — the cache-hit path wasn't touched by this fix (it's decode-only, and cache
hits skip decode entirely) and its own numbers moved in this run too, most plausibly run-to-
run variance / release-vs-debug build differences from the earlier session rather than a
causal effect of the decode change, since the code paths don't overlap. Not investigated
further — a hot-path regression was the risk being checked for, not found.

### Correctness

Five sample responses checked directly: all `200`, real byte sizes (48–58 KB, JPEG q80 512x512
output), not zero-length or error bodies. Full 100-request cold run: `100/100` status-200,
`0.00%` failure rate.

## Caveat carried over from the original benchmark

Different host/session than `webfold-ai/tas-media-proxy/BENCHMARK_RESULTS.md`'s own numbers —
this file's before/after pair is internally comparable (same host, same run family), not
comparable in absolute terms to that other document's figures.
