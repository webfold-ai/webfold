# Media proxy integration — reusing `tas-media-proxy`

Answers: reuse the existing sovereign media proxy as webfold's artifact-delivery layer,
rather than serving raw bytes off `rustfs` or building a new resize/transcode path.

## What exists today (verified, not assumed)

- `webfold-ai/tas-media-proxy` — "Sovereign pure-Rust media proxy for Tasmanian Cloud, 100%
  imgproxy API compatible, zero Cgo, IotaDB/Lorelake cache, Biota SSRF guards" per its GitHub
  description. Confirmed locally: `/home/user/projects/image-servers-benchmark/
  tas-media-proxy/Dockerfile` runs a compiled `tas-media-proxy` binary with `BIND` and
  `ALLOW_UNSIGNED` env vars — `ALLOW_UNSIGNED` is imgproxy's own config knob name, consistent
  with the API-compatibility claim (not independently verified beyond this).
- `webfold-ai/imgproxy` — a separate "restanding" of imgproxy on the fold stack
  (IotaDB/Lorelake, Apeiron, Biota, Bedrock, transcode). Two related but distinct repos exist
  — `tas-media-proxy` (the Tasmanian Cloud product) and `webfold-ai/imgproxy` (a lower-level
  restand) — not yet reconciled here; worth clarifying which is canonical before deeper
  integration work.
- **UPDATE 2026-09-20 — the cache-state-matched re-benchmark is done, and it corrects the
  claim, not just caveats it.** Full report: `bench/tas-media-proxy-cold-hot-2026-09-20.md`.
  Real DIV2K dataset, real k6 (v0.54.0, downloaded as a static binary, no sudo), both systems
  in Docker with matched (unconstrained) resources on the same host:

  | Comparison | imgproxy | tas-media-proxy | Verdict |
  |---|---|---|---|
  | Cold (first-touch, guaranteed cache miss both sides) | 48.98 req/s, 41.17ms median | 18.70 req/s, 101.17ms median | **tas-media-proxy is 2.6x SLOWER** |
  | Hot (repeated identical request) | 52.99 req/s, 36.70ms median | 695.34 req/s, 1.96ms median | **tas-media-proxy is 13.1x faster** |

  imgproxy has **no server-side response cache at all** (confirmed: its hot number is
  statistically identical to its cold number, 52.99 vs 48.98 req/s) — so its published number
  is *always* effectively cold. The original `BENCHMARK_RESULTS.md` 3.87x claim compared
  tas-media-proxy's *best case* (warm cache) against imgproxy's *only case*, which made
  imgproxy look like it was being beaten on speed when the real story is narrower and more
  interesting: **tas-media-proxy's own from-scratch transform path is currently slower than
  imgproxy's**, and its entire advantage is the Lorelake cache layer, which is very real
  (13.1x, 1.96ms median) but only pays off once a transform has been requested before.
  Practical consequence for this integration: cache hit rate under real production traffic
  determines whether tas-media-proxy nets out faster or slower than plain imgproxy overall —
  a low-diversity, repeat-heavy workload (thumbnails of a small fixed set of assets) favors it
  strongly; a high-diversity, mostly-unique workload (one-off screenshots per session, webfold's
  actual likely pattern per the customer asset index (an internal planning document, not published)) may not clear the cache-hit
  threshold to win, and could regress vs. plain imgproxy on the transform path alone.
  **"Faster than all competitors" is not an accurate claim as stated** — it's "faster once
  warm, slower until then," and thumbor/imagor were never benchmarked against it at all (still
  open, `image-servers-benchmark/results/` has no tas-media-proxy row for either).

## Why this belongs in the webfold pipeline

Every artifact-delivery recommendation in the real hosting requirements doc
(`bench/docs/DISTRIBUTED-HOSTING-REQUIREMENTS.md`, sourced from the cost-effectiveness research)
points at exactly what an imgproxy-compatible proxy does natively:

- "Prefer WebP/AVIF to PNG where acceptable" — imgproxy-API format negotiation is a URL
  parameter, not new webfold code.
- "Store content-addressed artifacts; deduplicate identical URLs/render profiles" — imgproxy
  caches processed variants; `rustfs` holds the canonical source bytes, `tas-media-proxy`
  holds the transformed/cached delivery variants. Two different jobs, correctly separated.
- "Cache artifact retrieval at BinaryLane nodes where it materially reduces Tasmania egress"
  — a `tas-media-proxy` instance at the BinaryLane edge node serves resized/reformatted
  screenshots without round-tripping full-resolution bytes back through the Tasmania uplink.
- SSRF guards already built (`Biota SSRF guards` per its description) — directly answers the
  hosting doc's own repeated warning: "A public 'fetch this URL' API is an SSRF product
  unless you deliberately make it safe."

## Proposed pipeline (once webfold's screenshot capability lands — see
the "Partial" section of the customer asset index (an internal planning document, not published), `Page.captureScreenshot` gap)

```text
webfold headless engine
  -> layout::layout_page + render::png_io::ops_to_png   (rasterization — exists today)
  -> upload raw PNG to rustfs                            (canonical store — S3 client, unbuilt, see below)
  -> customer requests via tas-media-proxy URL           (e.g. /plain/rustfs://bucket/key@webp)
  -> tas-media-proxy fetches from rustfs, resizes/reformats, caches, serves
```

webfold never serves transformed image bytes itself — it produces the canonical artifact,
`rustfs` stores it, `tas-media-proxy` is the only thing that transforms/caches/delivers it.
This keeps webfold's own responsibility narrow (extraction/rendering) and reuses an
already-fast, already-secure component rather than rebuilding image serving inside webfold.

**Still blocked on the same root cause as `bench/docs/BREAKING-IT.md`'s S3-chaos section**: webfold
has no `rustfs`/S3 upload path yet. This pipeline can't run end-to-end until that exists —
noted here so the two gaps (S3 client, screenshot CDP wiring) aren't tracked as unrelated.

## Mitigating the cold-path regression

Given the real result above, two concrete options if tas-media-proxy is still the right
choice (it likely still is, for reasons unrelated to raw transform speed — SSRF guards,
sovereignty, zero-Cgo — see below):

1. **Pre-warm the cache on upload**, not on first customer request — when webfold uploads a
   screenshot to `rustfs` (once that path exists), immediately issue the expected
   `tas-media-proxy` transform request(s) server-side so the customer's first real request is
   always a cache hit, not a cold path. Converts the 2.6x-slower cold case into a cost paid
   once internally rather than by every customer's first view.
2. **Run imgproxy directly for genuinely one-off, never-repeated transforms** (if any asset
   class is provably single-view) and reserve tas-media-proxy for anything likely to be
   viewed more than once — a routing decision, not an either/or product choice.

Neither is implemented — this is a documented option set given the new number, not a plan
already executed.

## Structural cold-path fix (2026-09-20) — "make it less naive"

Root cause of the 2.6x cold-path regression, found by reading the real source (not guessed):
`tas-media-proxy`'s pipeline (`pipeline.rs::process_media`, step 3) always did a **full-resolution
JPEG decode** via `transcode::decode_image` before resizing down — for a 512×512 thumbnail from
a ~2K DIV2K source, that's paying full entropy-decode + full 8×8 IDCT for every block, then
immediately discarding ~15/16 of the reconstructed pixels in the resize step. This is exactly
the class of missing optimization imgproxy/libvips gets for free via libjpeg-turbo's
DCT-domain "shrink-on-load" — decode a JPEG directly at 1/2, 1/4, 1/8 scale by only inverse-
transforming the low-frequency coefficients, never reconstructing detail the caller is about
to throw away.

**Implemented** (not merely proposed): `fold/transcode/src/jpeg.rs` gained
`peek_dimensions()` (cheap SOF-only dimension read, no decode) and `decode_scaled(data, denom)`
(`denom=2` = half-resolution decode via a new `idct4x4_half`/`dct_basis4` — the standard
DCT-domain half-scale technique, same normalization as the existing `idct8x8`, derived and
cross-checked two independent ways: a DC-only block reconstructs to the same flat value at
either resolution, and the sample-position algebra matches evaluating the existing basis at
the block's physical quarter-points). `tas-media-proxy/src/pipeline.rs` now calls
`decode_scaled(bytes, 2)` instead of the always-full decode, gated conservatively: only when
**no** operation needing original-pixel-space coordinates is requested (crop/trim/watermark/
padding/extend-aspect-ratio all reference absolute offsets a reduced decode would misplace —
excluded), and only when the source is at least 2x the target in both dimensions (so this is
always a downscale, never triggers an upscale afterward). The benchmark's own transform
(`rs:fit:512:512/f:jpg/q:80`, a plain resize with none of the excluded options) is exactly the
case this activates for.

**Verified**: `cargo test -p transcode --lib jpeg::` — 8/8 passing, including two new tests
written specifically for this change: `idct4x4_half_matches_downsampled_idct8x8` (the new
reduced IDCT agrees with box-downsampling the existing, trusted full IDCT's output, within
tolerance, on both a DC-only case and a realistic mixed-frequency case) and
`decode_scaled_half_matches_full_decode_downsampled` (a full encode→`decode_scaled(2)` round
trip agrees with encode→`decode()`→`resize_area` within a mean-abs-error bound). The existing
`jpeg_self_roundtrip_quality_high` and `dct_roundtrips` tests still pass unmodified — the
existing full-resolution `decode()` path is untouched (a new opt-in function, not a rewrite of
the trusted one), zero regression risk to any other caller of `transcode::jpeg::decode`
(including webfold itself, which also depends on this crate).

**UPDATE 2026-09-20 — verified, with a real measured number.** `hosting-runtime` now builds
(all six stale/broken path dependencies fixed — `hashtrinity`/`webfold`/`transcode`/`tregex`/
`bedrock` in `hosting-runtime` itself, the same bug independently in `kleis`, `saga`, and 8
`Galvanize` crates, plus an unrelated `apeiron`/`hashtrinity` upstream incompatibility pinned
around — full detail in `bench/tas-media-proxy-cold-hot-2026-09-20-post-fix.md`). Re-ran the
exact same cold-path benchmark against the release binary built from the now-working workspace:

| | Before | After | Delta |
|---|---|---|---|
| Cold req/s | 18.70 | **54.25** | **2.9x** |
| Cold median latency | 101.17 ms | **33.66 ms** | **3.0x faster** |

**This flips the imgproxy comparison, not just narrows it**: tas-media-proxy's cold path went
from 2.6x slower than imgproxy to ~1.1x *faster* (54.25 vs imgproxy's 48.98 req/s). Hot path
re-checked for regression (none — 695→1101 req/s, if anything faster, most likely release-
build/run variance since the cache-hit path shares no code with the decode change). Correctness
verified: 100/100 status-200 on the cold run, real non-empty JPEG bytes on spot checks.

## Immediate, low-cost next step

~~Run the existing benchmark harness with `tas-media-proxy` included~~ — **done**, see
`bench/tas-media-proxy-cold-hot-2026-09-20.md`. Remaining: benchmark against `thumbor`/`imagor`
(the harness supports both, neither was run — out of scope for this pass) to actually settle
"faster than all competitors" rather than just "faster than imgproxy, once warm." Not
executed, since it wasn't the scope of this session's actual ask.
