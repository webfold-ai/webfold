# Performance contracts

The current HTML result is in the [README](../README.md), with raw samples and
commands in the [measurement manifest](../benchmarks/review/h2h/manifest.json).
The earlier receipt remains in [`proof/verification.json`](../proof/verification.json). Historical
conversion experiments are in the
[benchmark repository](https://github.com/webfold-ai/webfold-bench/blob/main/bench/STRUCTURED-CONVERSION.md).
Different tracks answer different questions.

| Track | Timed work | Required disclosure |
|---|---|---|
| Hot HTML conversion | Loaded HTML through `to_blocks` + `render`, or the peer's conversion API | Fixture bytes, options, output consumption, per-fixture samples and aggregation |
| Fresh-process conversion | Process spawn, input read, conversion, output count and exit | OS cache remains warm; no disk-cold or service latency claim |
| Uncached document conversion | Parse and render each input | Format, fidelity checks, input distribution and failure denominator |
| Document cache hit | Caller supplies identity; cached lifted/rendered state is read | Identity computation, population and eviction excluded/included explicitly |
| HTTP crawl | Fetch and conversion for a complete job | Concurrency, redirects, cache, retries, status handling and all subprocesses |
| Browser workflow | Navigation, execution and declared final state | Browser/engine identity, readiness, protocol coverage and whole process tree |

## Mechanism and limits

The HTML scanner avoids constructing a full DOM on its basic conversion path,
but allocates output, links, stacks and hydration data. A scan pointer that
advances is insufficient to prove linear total cost. Output expansion and
stack-search behavior need their own complexity analysis.

`DocumentCache::convert(identity, extension, data, out)` keys cached state by a
caller-supplied `u64`. A hit avoids parsing. The caller must ensure that an
identity uniquely denotes both content and format within the cache. Reusing
an identity for different content or a different streaming format can return
previously cached content. No byte comparison or eviction policy enforces this.
`fingerprint_bytes` uses an FNV-1a-style byte loop; it is not cryptographic and
runs over every input byte. Truncating a cryptographic digest to 64 bits does
not restore collision-free identity.

Caching repeated documents and parsing a fresh document are different workloads.
The earlier 648×/1,112× headlines compared caller-keyed repeated reads with an
uncached parser. The underlying historical experiments belong to their named
tracks; those ratios are not general document-parser speedups.

The previous phase-cost and RSS breakdowns relied partly on untracked scratch
profilers and contained unsupported causal claims. Read-only constants do not
by themselves cause cache-coherence write contention; aggregate throughput
must not be multiplied by worker count again. Those breakdowns have been
withdrawn from current guidance. Git history retains their text.

## Publication protocol

Freeze source, dependencies, corpus hashes, options and the metric before
measuring. Check output quality and completion before reporting speed. Use
sequential paired arms on an otherwise quiet machine; retain failures and all
samples. Report repetitions as repeated measurements, not independent documents.

For a ratio, name its statistic: the ratio of two medians differs from the
median of paired per-fixture ratios. The current HTML runner uses the lower
middle observation for an even-sized set. Fresh-process and hot ratios are
reported separately. The current table is the median of five per-run aggregates, with observed
ranges reported separately. Arm order alternates by fixture; fixture order is
fixed across runs. No confidence interval or generalisation result follows
from these repeats.

For RSS and cost, measure the full declared process/service boundary. A combined
runner's `/usr/bin/time` peak is not a per-arm memory comparison. Wall time,
CPU time, resident memory, transferred bytes and monetary charges are distinct
quantities. The [paper draft](https://github.com/webfold-ai/webfold-research/blob/main/paper/webfold.md) specifies the next experiments.

## Diagnostic CLI boundaries

WARC commands report current process RSS, not a peak or decompressor memory.
The parallel timer excludes the whole-file load. Unbounded record lengths,
silent malformed-record stops and early decompressor shutdown still need repair.
The legacy live CSV benchmark is a separate diagnostic path; its dataset and
scoring contract do not reproduce the restricted Firecrawl evaluation. The
[CLI review](../benchmarks/review/cli-harness-audit.json) and
[harness review](../benchmarks/review/harness-audit.json) record these boundaries.

Later byte-identical HTML repeats have their own load-confounded manifest. The
first cohort's CPU affinity is not an exclusive reservation, and neither cohort
has a per-run host-load trace. Both remain descriptive timing records; a quiet
paired run is still required for performance acceptance.
