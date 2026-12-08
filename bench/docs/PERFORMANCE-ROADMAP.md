# Performance roadmap — parallelism, GPU, binaries, versatility, cost

Answers, in order: what's actually done and verified this pass, what was investigated and
deliberately NOT pursued (with the real reason), and what's proposed but not yet built.

## Done and verified

### 1. Fixed a real concurrency bug: CPU-bound work was blocking the async runtime

`tas-media-proxy/src/service.rs` called `process_media` (synchronous decode/resize/encode)
directly inside an `async fn`, with no `tokio::task::spawn_blocking`. Every request occupied
a tokio async worker thread for its *entire* CPU-bound duration — under real concurrent load
this starves the runtime (worker threads meant for scheduling/I/O get stuck doing pixel math),
capping throughput far below what the CPU cores could deliver. Fixed: wrapped in
`spawn_blocking`, which runs on tokio's dedicated blocking pool (default up to 512 threads),
so concurrent requests' CPU work genuinely runs in parallel across cores instead of
serializing on however many async worker threads exist. **Not fully demonstrated at scale
this pass** — the benchmark ran at 2 VUs (matching the earlier before/after comparisons), too
low to expose worker-thread starvation. Needs a real multi-VU load test to show the actual
scaling win, which is the same missing-tooling gap already flagged in `bench/docs/BREAKING-IT.md`
(no k6/wrk installed with sudo access this session for a proper concurrency sweep).

### 2. Parallelized resize across CPU cores

`fold/transcode/src/resize.rs`'s `resize_area` was a single-threaded scalar loop. Each output
row is independent (reads the source, writes its own row), so rows now split into contiguous
chunks computed on `std::thread::scope`d threads — **`std`-only, no `rayon`**, respecting
transcode's own "zero third-party deps" stance. Below 32 output rows it still runs sequentially
(thread spin-up isn't worth it for tiny resizes). Verified via a new test
(`threaded_resize_matches_sequential_computation`) asserting byte-identical output between the
threaded and sequential code paths — not just "plausible," exact.

### Combined measured result (both fixes together, 2 VUs, same host/harness as before)

| | Previous (DCT-decode fix only) | Now (+ blocking fix + parallel resize) |
|---|---|---|
| Cold req/s | 54.25 | **60.63** |
| Cold median | 33.66 ms | **29.55 ms** |

A real, modest win (~12%) at low concurrency — the bigger expected payoff from the
`spawn_blocking` fix specifically is under *concurrent* load, not visible in a 2-VU test.

## Investigated and deliberately not pursued: GPU (dp4a/Vulkan)

Real infrastructure exists — `webfold-ai/modelfold`, a hand-rolled Vulkan/SPIR-V runtime (no
ash/vulkano/wgpu, raw `dlopen("libvulkan.so.1")` FFI) with working DP4A-quantized GEMV/GEMM,
RMSNorm, RoPE, attention kernels. **It's a transformer-decode kernel library, not a general
GPGPU toolkit** — there is no image/pixel/convolution kernel anywhere in it. Reusing it for
JPEG decode or resize means writing entirely new SPIR-V kernels from scratch — the device/
buffer/dispatch plumbing is reusable, the actual compute kernels are not, and that's the same
class of effort the existing kernels took to build.

Worse: there's already a real measurement (`fold/docs/MODELFOLD-VISION-H2H.md`) that the
*current CPU* `resize_area` was **1.18x slower** than a competing CPU-only implementation
(PureCV) on a comparable resize workload — and the GPU path was never even applied to resize
at all. For small per-request thumbnail sizes (the actual workload — 512x512, not batch
processing), GPU dispatch/transfer overhead plausibly eats any compute win before it starts;
GPU wins measured elsewhere in this codebase (SAM2.1 segmentation, 1.95-3.62x) are for
bulk/heavy-compute-per-byte workloads, not this shape.

**Recommendation: don't build GPU image kernels now.** If the actual bottleneck after the
CPU-side fixes above is still decode/resize latency, the next real move is checking what
PureCV does differently on CPU (found faster in the existing h2h doc) before reaching for GPU
kernel development — a smaller, cheaper investigation than a new SPIR-V kernel project, and
addresses a *measured* gap rather than a hoped-for one. Not investigated this pass — flagged
as the next concrete step if resize is still the bottleneck after real load testing.

## Proposed, not yet built

### Static/AOT worker binaries

Every `webfold` worker in the fleet (`webfold_fleet::Pool`) currently runs whatever binary
`cargo build --release` produces against the host's glibc. Options not yet applied:
- **musl static linking** (`--target x86_64-unknown-linux-musl`) — no dynamic linker
  resolution at process start, portable across any Linux kernel/distro on the BinaryLane/PVE
  fleet regardless of glibc version drift. Direct win for `Pool`'s cold-start latency
  (currently ~5s worst-case per `bench/docs/SRE-SCALING-RUNBOOK.md`) and for `.tofu`-provisioned
  workers needing zero runtime dependency installation.
- **`target-cpu` tuning** — `hosting-runtime`'s `[profile.release]` already has
  `lto = "thin"`, `codegen-units = 1`, `strip = true` (good defaults). Missing:
  `-C target-cpu=x86-64-v3` (or `native`, if BinaryLane/PVE hardware is known and fixed) to
  unlock AVX2 auto-vectorization for exactly the kind of per-pixel loops in
  `resize_area_rows`/the IDCT path — free SIMD from the existing scalar code, no rewrite.
- **`.elf`/`.s`**: not a distinct action beyond the above — a stripped, statically-linked,
  LTO'd release binary already *is* the minimal ELF this implies. Emitting raw `.s` assembly
  has no deployment use case here (no reason to hand-tune assembly over relying on rustc/LLVM's
  own codegen with the above flags) — flagged as understood-but-not-applicable rather than
  skipped without consideration.

### Product versatility

Already scoped, not re-derived here: the customer asset index (an internal planning document, not published), "Partial"/"Real gaps"
sections (screenshot CDP wiring exists at the rendering-primitive level, not exposed;
zero S3/rustfs upload path; zero video/frame-recording capability) are the concrete versatility
backlog. Building the S3 client unblocks both the customer-asset-delivery story and the
long-blocked S3-chaos-testing gap in `bench/docs/BREAKING-IT.md` in one piece of work.

### Cost

Every fix in this document reduces $/request directly (more requests served per BinaryLane
Entry-tier instance = same `bench/docs/COST-MODEL.md` worker-count tiers, lower `$/worker` column)
— not re-run here since the underlying `D`/`A` density assumptions in that model are still
unmeasured (same real load-testing gap as above). Once a real concurrency sweep exists, it
directly updates that model's density assumptions from "unmeasured range" to "measured."
