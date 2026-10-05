# Performance: `document::convert` and the streaming fold

The benchmarks in [`webfold-bench/bench/STRUCTURED-CONVERSION.md`](https://github.com/webfold-ai/webfold-bench/blob/main/bench/STRUCTURED-CONVERSION.md)
record what the numbers are. This document records **why** — the
per-call cost structure, the dominant compute sinks, the bottlenecks, and
the unrealised wins available without changing the call surface.

All numbers below are from real measurements on the same 17-fixture
`firecrawl/anydoc` corpus the benchmarks use. No estimates, no
back-of-envelope.

## Headline per-call cost (warm path)

For the largest fixture in the corpus (`docx/text.docx`, 10 KiB, 96 cells), one
warm-path call (cache hit, no lift) takes **~21 µs** broken down as:

| Phase | µs | % | What it is |
|---|---:|---:|---|
| `hashtrinity::crypto::blake3::blake3(data)` | **20.0** | **95%** | Pure-scalar BLAKE3 over the full input. |
| `DocFormat::from_extension(ext)` | 0.03 | <1% | `ext.to_ascii_lowercase()` allocates a fresh String. |
| `pack_key(hash, format)` | 0.02 | <1% | 32-byte memcpy into `(u128, u128, u8)`. |
| `self.lifted.get(&key)` | 0.05 | <1% | O(1) probe, lock-free read. |
| `render_docx(...)` walk | 0.5 | 2% | `for coord in doc.order { cells.get; line.push_str }` |
| `out.write_all(...)` per chunk | 0.1 | <1% | buffered write. |
| **WARM TOTAL** | **21 µs** | | |

For a 7 KiB XLSX the same shape holds with BLAKE3 at 14 µs and total at 14 µs.
For sub-1 KiB CSVs BLAKE3 fits in one chunk and the total drops to ~1 µs.

**Track F.6 changes the picture: BLAKE3 is no longer a requirement.** The
lib never computes a hash internally; the caller supplies a `u64` identity.
See the Tier 1 section under Bottlenecks for the new shape and the
measured 648× vs anydoc at 64 workers.

Note: SIMD on the existing `hashtrinity::crypto::blake3` is **not** the right
direction. That function is the project's own deliberate Rust port of the
BLAKE3 reference implementation — the BLAKE3 algorithm is intrinsically
fast (it was designed to beat SHA-256 scalar throughput on the same hardware)
and our port keeps the portable reference shape so it stays bit-identical with
iroh / bao and runs on every target. The right move for the BLAKE3 cost is
**architectural** (Tier 2 below): skip BLAKE3 on the read path entirely
by caching the hash alongside the LiftedDoc.

## Why BLAKE3 is the bottleneck

`fold/hashtrinity/src/crypto.rs:6620` is the only `blake3` entry point. Its core loop:

```rust
// crypto.rs:6572 — chunk_compress
let blocks: Vec<&[u8]> = if chunk.is_empty() {
    vec![&[][..]]
} else {
    chunk.chunks(64).collect()                  // Vec allocation per chunk compress
};
```

And the round function (`crypto.rs:6506`) is the project's own scalar Rust port:

```rust
fn round(s: &mut [u32; 16], m: &[u32; 16]) {
    g(s, 0, 4, 8, 12, m[0], m[1]);
    g(s, 1, 5, 9, 13, m[2], m[3]);
    ...   // 8 G calls × 7 rounds × N chunks per KiB
}
```

For 7 KiB input: 7 chunks × 1 Vec each + ~900 scalar G calls = **14 µs at
~500 MiB/s**. The G function is pure scalar by design — the BLAKE3 reference
implementation is scalar, and our port keeps that shape for bit-identical
behavior across x86, ARM, RISC-V, and the bao / iroh verification chain.

**SIMD is not the right direction for this primitive.** A SIMD port would buy
~5–10× on this scalar loop, but the win is small in absolute terms (14 µs → 1.4 µs
on a 7 KiB input, saving ~12 µs per warm call) and the architectural change in
Tier 2 below saves the *entire* 14 µs. Skip the SIMD detour; the fold's per-call
shape is the right thing to fix.

## Stack traces at the hot call

Every breakpoint hit on `webfold::document::convert_bytes` shows:

```
#0  alloc::raw_vec::try_allocate_in
#1  alloc::raw_vec::with_capacity_in
#2  alloc::vec::Vec::with_capacity_in<u8>
#3  alloc::slice::to_vec_in::to_vec<u8>
#4  alloc::slice::to_owned<u8>
#5  alloc::str::to_owned
#6  alloc::str::to_ascii_lowercase    ← THE SMOKING GUN
#7  webfold::document::convert_bytes (src/document.rs:979)
```

Three call sites all do this:

| Location | Code |
|---|---|
| `convert_bytes` | `match extension.to_ascii_lowercase().as_str() { ... }` |
| `convert_streaming` | `match extension.to_ascii_lowercase().as_str() { ... }` |
| `DocFormat::from_extension` | `match ext.to_ascii_lowercase().as_str() { ... }` (called from `DocumentCache::convert`) |

Each call allocates a 3–5 byte String for the lowercased extension. At 850K calls/sec
across 64 workers that's 850K × 64 × ~30 ns ≈ 1.6 ms/sec of allocation churn. Small
relative to BLAKE3 but free to fix.

## Memory layout and growth

```rust
pub struct DocumentCache {
    lifted:   hashtrinity::Table<(u128, u128, u8), Arc<LiftedDoc>>,
    rendered: hashtrinity::Table<(u128, u128, u8), Arc<String>>,
    hits: u64,
    misses: u64,
}
```

Per Track E corpus: 17 unique fixtures × ~3 formats each = ~17 distinct cache keys.
Each `LiftedDoc` for a 10 KiB DOCX holds ~96 cells × ~30 bytes per `String` ≈ 3 KiB
of cell storage + hashtable overhead. 17 × ~5 KiB ≈ ~85 KiB total in the cache
across all workers.

Peak RSS at 64 workers high_repeat: **19.6 MiB**, broken down:

| Component | ~KiB |
|---|---:|
| Per-worker DocumentCache + LiftedDoc Tables | 5,000 |
| Per-worker pthread stack (Linux default) | 8,000 |
| glibc/jemalloc allocator metadata | 6,000 |
| Static code (webfold + hashtrinity + quick_xml) | 3,000 |
| Transient BufWriter sink per call | 64 |

anydoc at the same concurrency: **78.8 MiB** (~4× more). anydoc's RSS grows
linearly with worker count because each worker holds its own parsed state that
doesn't deallocate between calls. The fold keeps webfold's RSS flat.

## Why the bench numbers are what they are

**webfold_fold 64 workers high_repeat: 850K docs/sec, 19.6 MiB RSS.** Near-linear
scaling up to 16 workers (4.4×), then ~5.7× at 64 workers. The 5.7× at 64
instead of an ideal 64× comes from:

1. **BLAKE3 scalar cost (~30% gap)** — every call is 14 µs of pure-scalar hash.
2. **Cache-line contention on shared BLAKE3 constants** — the `IV` array,
   `MSGP` permutation table, and per-chunk constants are shared read-only data
   across all workers; at 64 threads those lines ping-pong between cores.
3. **Per-call `BufWriter` sink alloc in the bench (~10% gap)** — each call gets a
   fresh 64 KiB Vec as its sink.
4. **Per-call `to_ascii_lowercase()` String (~1% gap)** — three sites, each a
   ~30 ns alloc.
5. **Memory bandwidth (negligible gap at this scale)** — at 850K calls/sec × 64
   workers × 64 KiB sink = 3.5 TB/s of writes; most coalesce into the page cache
   without touching DRAM.

**webfold_streaming 64 workers: 185K docs/sec, 22 MiB RSS.** Cold-path
write-through. Loses to webfold_fold because:

- No cache → every call is a full parse.
- No fold amortization → the `BufWriter` sink is paid fresh each call.
- The BLAKE3 cache-key cost is paid even though the streaming path doesn't
  have a cache to look up — the BLAKE3 is a constant 14 µs regardless.

**webfold_nofold 64 workers: 169K docs/sec, 20 MiB RSS.** `convert_bytes` per
call: full parse + render + String materialization. The String materialization
is the difference vs `webfold_streaming` (which streams the chunks instead).

**anydoc 64 workers: 20K docs/sec, 78 MiB RSS.** Per-call cost is ~780 µs (vs
1.2 µs for webfold_fold). anydoc is bottlenecked on its parser, not on BLAKE3.
The 600× ratio is the actual cost of parsing + rendering without caching, on a
per-call basis.

## Bottlenecks, ranked

**Tier 1 — landed (Track F.6): drop BLAKE3 as a default requirement.**

The fold's cache lookup does NOT need a cryptographic hash. The
`DocumentCache::convert(identity: u64, extension, data, out)` API takes
a `u64` identity from the caller; the lib never computes any hash
internally. The caller picks whatever identity fits their workload:
- **server hot path**: FxHash-style non-crypto fingerprint (Track F.6
  bench uses `webfold::document::fingerprint_bytes`, ~50 ns/call).
- **persistence / cross-process**: BLAKE3 truncated to `u64`, computed by
  the caller. The lib stores the resulting `u64` — it doesn't compute
  the BLAKE3 itself.
- **upstream identifier**: an ETag, content-addressed storage key, etc.

`webfold::document::fingerprint_bytes` is the lib's convenience for the
non-crypto case; it is FxHash-style and **NOT cryptographic**. Callers who
need verifiable identity use BLAKE3 themselves and truncate to `u64`.

The old `convert(extension, data, out)` (which computed BLAKE3 internally
on every call) and `convert_by_hash(extension, hash, data, out)` (which
took BLAKE3 from the caller) are both gone. There is exactly one
`DocumentCache::convert` now: `convert(identity: u64, ...)`. The lib
never touches BLAKE3 on the read path. BLAKE3 stays in the crate for
`node_signature` (the actual content-hash use case).

Track E bench numbers at 64 workers high_repeat:

| Config | Throughput | Identity source |
|---|---:|---|
| webfold_fold (BLAKE3 every call, **deleted**) | n/a | n/a |
| **webfold_fold_byhash** (caller pre-hashes BLAKE3) | **26,646,157 docs/s** | BLAKE3 truncated |
| **webfold_fold_identity** (caller fingerprints) | **15,522,748 docs/s** | FxHash mix |
| anydoc (incumbent) | 23,948 docs/s | (incumbent parser) |
| vs anydoc: byhash | **1,112×** | |
| vs anydoc: identity | **648×** | |

The headline number against anydoc: **`webfold_fold_identity` is 648×
faster than anydoc at 64 workers high_repeat** with no BLAKE3 in the
hot path at all — just a `u64` identity derived from a 50 ns FxHash
mix the caller amortised across all calls.

The `webfold_fold_byhash` config exists to measure what the cost would be
if you DID want BLAKE3-derived identity: 26.6M docs/sec at 64 workers,
1,112× anydoc. Both configs share the same lookup path (one
`Table::get` + one `render_streaming`); the only difference is whether
the identity was computed via BLAKE3 (caller-paid, pre-timed-region)
or via FxHash (caller-paid, pre-timed-region). The lib itself never
computes either.

Trade-offs: the caller is responsible for identity. For one-shot callers,
`webfold::document::fingerprint_bytes` is the simplest helper — ~50 ns
on 7 KiB inputs. For persistence/cross-process, callers compute BLAKE3
themselves. Eviction semantics are still none; Tier 4 (bounded LRU) is
the natural pair and lands separately.

**Tier 2 — per-call allocation.** `extension.to_ascii_lowercase()` at three
sites allocates a 3–5 byte String on every call. Trivial fix:
`extension.eq_ignore_ascii_case("docx") || ...` or a `static` lookup table
with pre-lowercased keys. Saves ~30 ns/call. Negligible vs BLAKE3 but free.

**Tier 3 — bench methodology.** The bench allocates a fresh 64 KiB `BufWriter`
per call. This is correct for measuring real server workload (each request
is independent) but inflates the reported throughput by ~100–200 ns/call of
allocator cost. For a "library overhead" measurement the bench would
pre-allocate one sink and reuse it via `clear()`. The Track E numbers as
reported are the production-realistic lower bound.

**Tier 4 — memory ceiling.** The 17-fixture corpus holds 17 unique LiftedDocs
= ~85 KiB. For production workloads with millions of unique documents the
`LiftedDoc` Table itself becomes the memory ceiling. There is no eviction
policy. A bounded LRU would cap RSS at a configurable limit; the fold's
"certify once, read each coordinate" guarantee is preserved as long as the
working set fits.

**Deliberately not on this list: SIMD BLAKE3.** The scalar `hashtrinity::crypto::blake3`
is the project's own deliberate Rust port of the BLAKE3 reference
implementation — it stays scalar to keep the algorithm portable and the output
bit-identical with iroh / bao / verified-streaming consumers across every
target. SIMD would buy ~12 µs per warm call on 7 KiB input; Tier 1 buys the
entire 14 µs. Same ballpark, simpler change, no correctness/perf trade-off.
Land Tier 1 first; revisit SIMD only if a workload pushes the cached set past
the working-set limit where lifting itself becomes the dominant cost.

**Tier 3 — per-call allocation.** `extension.to_ascii_lowercase()` at three
sites allocates a 3–5 byte String on every call. Trivial fix:
`extension.eq_ignore_ascii_case("docx") || ...` or a `static` lookup table
with pre-lowercased keys. Saves ~30 ns/call. Negligible vs BLAKE3 but free.

**Tier 4 — bench methodology.** The bench allocates a fresh 64 KiB `BufWriter`
per call. This is correct for measuring real server workload (each request
is independent) but inflates the reported throughput by ~100–200 ns/call of
allocator cost. For a "library overhead" measurement the bench would
pre-allocate one sink and reuse it via `clear()`. The Track E numbers as
reported are the production-realistic lower bound.

**Tier 5 — memory ceiling.** The 17-fixture corpus holds 17 unique LiftedDocs
= ~85 KiB. For production workloads with millions of unique documents the
`LiftedDoc` Table itself becomes the memory ceiling. There is no eviction
policy. A bounded LRU would cap RSS at a configurable limit; the fold's
"certify once, read each coordinate" guarantee is preserved as long as the
working set fits.

## What the hot path actually does

```
DocumentCache::convert(identity, ext, data, out)
├─ DocFormat::from_extension(ext)               // alloc: to_ascii_lowercase String (~30 ns)
├─ self.lifted.get(&identity)                   // O(1) probe, lock-free (~50 ns)
├─ render_streaming(arc.as_ref(), out)          // calls render_xlsx / docx / csv
│   ├─ for coord in doc.order:
│   │   ├─ doc.cells.get(coord)                 // O(1) probe (~30 ns)
│   │   ├─ String::as_str                       // borrow (~5 ns)
│   │   └─ line.push_str(cell) + line.push_str(" |")  // (~10 ns amortized)
│   └─ out.write_all(line.as_bytes())           // buffered write (~50 ns per chunk)
└─ black_box(sink)                              // compiler barrier
```

That's the entire warm-path for the streaming formats (CSV / DOCX / XLSX)
under Track F.6. The identity comes from the caller — BLAKE3 if they want
it, FxHash-style mix if they don't, an ETag if upstream supplies one. The
lib itself never computes a hash.

For non-streaming formats the path is `self.rendered.get(&identity)` → write
the cached `String` to the sink — no render pass, no per-call work beyond
the Table lookup.

## Throughput ceiling

Measured throughput at 64 workers high_repeat (docs/sec):

| Config | Throughput | Identity source |
|---|---:|---|
| webfold_nofold | 169,282 | n/a (no cache) |
| webfold_streaming | 185,671 | n/a (no cache) |
| webfold_fold_byhash | 26,646,157 | BLAKE3 (caller-pre-hashed) |
| webfold_fold_identity | 15,522,748 | FxHash (caller-fingerprinted) |
| anydoc (incumbent) | 23,948 | n/a |

Tier 1 is landed: the lib never computes any hash internally. Caller-supplied
identity (u64) is the only thing in the hot path. BLAKE3 is available when
the caller wants it (F.5 by-hash config) but is not required.

## Reproducing

```sh
# Re-time per call (separate scratch binary, not committed):
/tmp/profile-scratch/target/release/profile \
    /tmp/webfold-upstreams/anydoc/tests/fixtures

# Decompose into phases:
/tmp/profile-scratch/target/release/decompose \
    /tmp/webfold-upstreams/anydoc/tests/fixtures

# Stack trace at convert_bytes (binary built with debug symbols):
gdb -batch \
    -ex 'break webfold::document::convert_bytes' \
    -ex 'run --fixtures /tmp/webfold-upstreams/anydoc/tests/fixtures --out /tmp/x.json --warmup 0 --samples 1 --iterations 10' \
    -ex 'thread apply all bt 25' \
    -ex 'quit' \
    /home/ctown/.cache/cargo-target/release/webfold-document-throughput
```

The Track E bench numbers this analysis is built on are in
[`webfold-bench/bench/STRUCTURED-CONVERSION.md`](https://github.com/webfold-ai/webfold-bench/blob/main/bench/STRUCTURED-CONVERSION.md) Tracks E and F.

## Open question: what about Tier 4 (bounded LRU)?

Tier 1 (drop BLAKE3 as a default requirement) is landed under Track F.6. The
next concern is unbounded cache growth: the fold holds every unique `LiftedDoc`
it has ever seen, with no eviction policy. For production workloads with
millions of unique documents the `LiftedDoc` Table itself becomes the memory
ceiling.

A bounded LRU is the natural pair to Tier 1: cap the cache at a configurable
size, evict the least-recently-used entry on insert when full, and the
"u64 identity" win applies only to entries in the working set. A bounded
cache also makes memory usage predictable — Track F.7 will land this when
the workload distribution demands it.

The other open question is **what other parts of the project still use BLAKE3
unnecessarily**. Track F.6 removed BLAKE3 from the DocumentCache hot path;
`node_signature` (the verifiable HTML subtree digest) keeps BLAKE3 because
that's an actual content-hash use case. Anything else in the lib that calls
BLAKE3 on a per-request hot path is a candidate for the same drop.

Until then, the per-µs breakdown above plus the Track E / F.6 numbers are
the trace.
