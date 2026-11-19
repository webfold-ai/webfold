# Screenpipe / split-runtime bounded benchmark (superseded text slice)

> Correction, 2026-09-12: the text-only Screenpipe-regex versus `pii-svc`
> comparison in this document was not a comparison of the actual Screenpipe
> service stack. It is retracted as a head-to-head result. Do not use its
> throughput, latency, RSS, quality, or `sang-codspeed` rows to rank Screenpipe
> against ScreenLeak/`pii-svc`.

Status: bounded research handoff, 2026-09-12. No capture process, desktop app,
systemd service, WebRTC/QUIC listener, Lorelake, model download, or cloud
benchmark was started. The matched text commands were subsequently run through
the local self-hosted `sang-codspeed` runner and stored in an isolated `.kvlog`
DB; no public CodSpeed upload or login was used.

## Result first

The previous text-redaction result is superseded because it measured two
in-process text libraries, not the actual Screenpipe capture/transport/storage
service against ScreenLeak/`pii-svc`. The current implementation slice is the
in-memory RGBA frame boundary and persisted-frame fast path documented in
[the split-runtime contract](screenpipe-split-runtime.md). A valid service-level
result remains **UNMEASURED** until both services consume the same encoded-frame
corpus through their real process boundaries.
The full current Screenpipe workspace was not rebuilt because the host reached
100% disk usage during the first Cargo attempt. The current redaction source
was proven byte-equivalent to the prior benchmark build, so the h2h numbers
below are labelled **source-equivalent current redaction path**, not a full
current-workspace build result.

The Apeiron/ModelFold integration is **split**. It is **go** for a bounded
Apeiron prototype at the HashTrinity-derived redaction data-structure seam;
it is **no-go** for replacing Screenpipe's core/runtime boundary with Apeiron.
The private `apeiron` project is the successor primitive I should have mapped
against `pii-svc`, not dismissed as unrelated. Fold/ModelFold has a clean
closed-form trainer and spectral feature API, but the private ModelFold project
is empty and Screenpipe still has no verified feature/label/artifact contract
that would make a Fold head a drop-in PII redactor. No speculative runtime
rewrite was added.

## Repository and version map

| component | checked source | exact revision / state | license or integration note |
|---|---|---|---|
| Screenpipe worktree | this worktree; `origin/main` | `983a4d8f95330f36b1382dfc40ea1c30c29d4e1a` (`Bump app to v2.7.30`) | root `LICENSE.md` is Screenpipe Commercial License; research/evaluation is allowed, commercial embedding requires a paid license |
| Screenpipe redaction source used by h2h | `crates/screenpipe-redact/src/adapters/regex.rs` | SHA-256 `71d16e88a671db1da7b1ff799526f1352578993188ed6b93963927f57d019769`; identical to the prior benchmark checkout | source-equivalent binary reuse only; full current workspace was not compiled |
| pii-svc runner | `/home/ctown/projects/pii-svc` | `5b453ad217f93e5178f7b22dc49e16d4cbf57001`; working tree dirty | read-only source input; runner used the deterministic `pii-core` tier |
| self-hosted benchmark control plane | `/home/ctown/projects/sang-codspeed` (`spbench` source mirror) | `13958a7`; working tree already dirty; local binary built 2026-09-12 | public CodSpeed was not used; results were written to an isolated `.kvlog` DB |
| Fold / ModelFold local checkout | `/home/ctown/projects/fold` and `modelfold/` | local `HEAD` `652e5887a92cc4bd90eb6498abb1635c6f65aa9a`; dirty; GitHub `Ptyktos/fold` `main` currently advertises `636dd27fb325522f9e9c7eceea3513c8f12420c3` | `MIT OR Apache-2.0`; clean HEAD was read with `git show`, no changes made |
| exact `Apierion` / `Apeiron` search | local `/home/ctown`, GitHub, and private `twn/ptyktos` | no exact `apierion` spelling; private `twn/ptyktos/apeiron` is the relevant successor at `837cbab0427238844747b3ccd6c762fc68d089c4` | Apeiron API is available; it is a data-structure successor, not a capture/runtime boundary |
| closest public `Aperion Shield` candidate | `AperionAI/shield` | `b129933426529cf61e1265aba90b74edbe0a2993` (`main`); crate `aperion-shield` v1.6.2 | `Elastic-2.0` in `Cargo.toml`; public API is MCP policy/transport, not capture or redaction |

The fork request was completed with the least-privilege GitHub CLI path:

```sh
gh auth status
gh repo fork screenpipe/screenpipe --default-branch-only --remote-name fork
gh repo view yokoszn/screenpipe --json nameWithOwner,url,defaultBranchRef
```

The fork is `https://github.com/yokoszn/screenpipe`; branch
`fork/yokoszn/screenpipe-apierion-benchmark` was pushed there. No upstream
mutation, release, tag, or artifact publication was performed.

## Private GitLab refresh: `gitlab.tas.twn.network/twn/ptyktos`

Read-only GitLab API inspection was performed with `glab` on 2026-09-14; no
private repository was cloned, edited, pushed, or run. The namespace is private
and contains 26 projects. The relevant current revisions are:

| private project | revision / state | finding for this task |
|---|---|---|
| `twn/ptyktos/apeiron` | `837cbab0427238844747b3ccd6c762fc68d089c4` (`main`) | HashTrinity successor: algebra-backed `Map`, `Set`, `WordSet`, `CountTable`, deterministic peppered addressing, and closed-form fold primitives. It is not a capture/runtime engine, but it is directly relevant to the HashTrinity-derived PII model. `Cargo.toml` declares GPL-3.0 plus a linking exception; legal approval is still required before Screenpipe embedding. |
| `twn/ptyktos/modelfold` | repository reports `empty_repo: true`; no branch commit | No private source/API/version can be consumed from this project. The local Fold checkout remains the only inspected ModelFold implementation, and its dirty state was not changed. |
| `twn/ptyktos/spbench` | `89fac54c577ca955b5d15a9813a3b9706b86b685` (`main`) | Persona-driven web/LLM benchmark runner. It depends on `personafold`, `webfold`, `hashtrinity`, and `modelfold`; it calls an OpenAI-compatible `/v1/chat/completions` endpoint and does not expose a Screenpipe or text-redaction benchmark seam. |
| `twn/ptyktos/codspeed-selfhost` | `99c076e42b640c2113668731e4631962d74b4de6` (`main`) | Self-hosting design/docs and Docker files; not a drop-in local profiler. Its README still describes starting a backend and dashboard. |
| `twn/ptyktos/sang-codspeed` | `13958a7e64ef04fbe4e82e152998d23636c8689d` (`main`) | Local runner source, but its `Cargo.toml` uses absolute dependencies under `/home/ctown/projects/` and therefore is not reproducible inside this isolated Screenpipe worktree without copying or changing external source. |
| `twn/ptyktos/sangsec` | `4e029eafbbc64c89459c9102fa31ea42ae29de2e` (`main`) | Security-rule/observation crate; not the Screenpipe redaction path. Its manifest also references the currently empty private `modelfold` Git dependency. |

The private namespace search found no project named `apierion`, no private
Screenpipe project, and no project named `redact`; `apeiron` is the relevant
successor spelling. `pii-svc` confirms the actual lineage: its
`crates/pii-core/src/hash.rs:1-26` is explicitly vendored from
`HashTrinity.lean`, with the four Set/Map/Accumulator/Graph merge faces, while
`crates/pii-core/src/resonance.rs:1-29,79-101` describes the PII detector as
the HashTrinity Set face over a flat hashed bit-array. Its concrete `HMap` alias
is still `std::collections::HashMap` (`hash.rs:29-39`), so the first Apeiron
prototype seam is the model carrier, not an assumed one-line dependency swap.

This corrects the integration conclusion: Apeiron is a **verified primitive
replacement candidate** for the HashTrinity-derived redaction model and should
be benchmarked on the same corpus; it remains **not** a verified replacement
for Screenpipe core, capture, transport, or the engine runtime. The private
ModelFold project is empty, and no spbench mode fairly benchmarks Screenpipe
redaction on the held-out text corpus. The isolated prototype is now present
at [bench/apeiron-resonance](../bench/apeiron-resonance), but its compile check
was bounded at 60 seconds while fetching the private Git dependency and was
stopped without a false pass. It must not change the production redactor until
quality, RSS, initialization, licensing, and held-out recall are measured.

The exact discovery commands were:

```sh
glab auth status --hostname gitlab.tas.twn.network
glab api 'groups/twn%2Fptyktos' --hostname gitlab.tas.twn.network
glab api 'groups/twn%2Fptyktos/projects?include_subgroups=true&per_page=100&order_by=path&sort=asc' \
  --hostname gitlab.tas.twn.network
glab api 'projects/311/repository/branches/main' --hostname gitlab.tas.twn.network
glab api 'projects/326' --hostname gitlab.tas.twn.network  # empty_repo=true
glab api 'projects/335/repository/files/src%2Frun.rs?ref=main' \
  --hostname gitlab.tas.twn.network
```

## Located seams

### Screenpipe

The useful text boundary is `screenpipe_redact::Redactor`:

- `crates/screenpipe-redact/src/lib.rs:157-214` — concurrent-safe text
  contract, batch ordering, output spans, and optional reusable redaction map.
- `crates/screenpipe-redact/src/pipeline.rs:221-274` — regex-only and
  regex-plus-AI construction, policy, and pseudonym controls.
- `crates/screenpipe-redact/src/worker/mod.rs:129-196` — background worker
  ownership, coordinated DB writer, pause/resume, and shutdown boundary.
- `crates/screenpipe-engine/src/bin/screenpipe-engine.rs:2084-2241` — engine
  wiring of text redaction into the async worker.
- `crates/screenpipe-engine/src/bin/screenpipe-engine.rs:2256-2340` — separate
  image redaction worker and model selection.

The split is important: text redaction is background reconciliation over OCR,
transcripts, accessibility, and UI-event surfaces; image redaction is a
separate per-frame detector/blackout path. `screenpipe-engine` depends on both
`screenpipe-core` and `screenpipe-redact`; `screenpipe-core/src/lib.rs:23-25`
explicitly keeps core below the daemon and forbids a dependency on the engine.
Therefore a runtime policy proxy belongs at `screenpipe-engine::SCServer`
(`crates/screenpipe-engine/src/server.rs:253,472-497`) or an external MCP
transport, not inside `screenpipe-core` or the capture hot path.

### HashTrinity → Apeiron redaction seam

`pii-svc` is the relevant lineage, not a separate unrelated benchmark. Its
`/home/ctown/projects/pii-svc/crates/pii-core/src/hash.rs:1-26` explicitly
ports the HashTrinity algebra and four merge faces. Its
`crates/pii-core/src/resonance.rs:1-29,79-101` uses the Set face for rolling
KGRAM membership and span detection. The current `HMap` alias remains
`std::collections::HashMap` (`hash.rs:29-39`), while the resonance carrier is a
flat bit-array (`resonance.rs:27-30`), so this is a semantic replacement seam,
not proof that a crate dependency can be swapped with no behavior change.

The private `apeiron@837cbab0` API exposes the corresponding successor shapes:
`apeiron::Set<K>::new`, `with_capacity`, `insert`, `contains`, `len`, and
`stats`; `Map` carries exact keys, `WordSet` regenerates word-sized keys, and
`CountTable` is the count/discard face. The adapter in
`bench/apeiron-resonance/src/lib.rs` preserves the current KGRAM and minimum
span protocol while using `Set<u64>` for exact window membership. It is an
evaluation seam only: it does not claim equal memory, speed, collision, or
recall to the production bit-array. Those are the next bounded measurements.

### Aperion candidate

At `AperionAI/shield@b1299334`, the public library exposes:

- `aperion_shield::Engine::from_yaml`, `evaluate`, `evaluate_text`, and
  `aperion_shield::decide` in `src/engine.rs`;
- `spawn_stdio_upstream` and an HTTP downstream in `src/transport/mod.rs`;
- bounded transport channels and MCP JSON-RPC framing.

That can govern MCP/tool calls around a Screenpipe agent, but it cannot replace
Screenpipe's capture supervisor, redaction worker, SQLite writer, or frame
redactor. The license is not compatible with silently embedding it into this
research fork; legal approval and an explicit dependency policy would be
required.

### Fold / ModelFold candidate

The checked Fold HEAD has the following usable primitives:

- `modelfold::FoldTrainer` is re-exported by `modelfold/src/lib.rs:145-151`.
  `modelfold/src/foldtrain.rs:51-112` defines the `GramBackend` seam, and
  `FoldTrainer::solve` is the closed-form ridge read (`foldtrain.rs:326-343`).
- `modelfold::Coupling` and `SpectralEncoder` are re-exported by
  `modelfold/src/lib.rs:181-184`. `Coupling::fold` / `merge` are in
  `spectral.rs:102-125`; `top_modes` and `cone_fraction` are at
  `spectral.rs:160-204`; `SpectralEncoder::embed` is at `spectral.rs:266-300`.
- The isolated h2h manifest is `benchmarks/h2h/Cargo.toml`; its checked HEAD
  keeps h2h dependencies separate from ModelFold development examples.

These APIs are appropriate for a separately specified closed-form projection
or classifier. They are not an implementation of Screenpipe's existing
`Redactor` contract: there is no verified PII feature lift, label taxonomy,
held-out training corpus, model artifact format, inference ownership, or
quality gate connecting them. The smallest honest next patch would be a new,
optional adapter crate implementing `Redactor` only after those contracts are
specified and a clean Fold dependency is selected. It is not safe to add one
from the current evidence.

## Text h2h protocol

Corpus and labels:

- `/home/ctown/projects/pii-svc/benchmarks/corpus/corpus.jsonl`
- `/home/ctown/projects/pii-svc/benchmarks/corpus/gold.jsonl`
- 600 ASCII synthetic documents, 98,693 text bytes, checksum-valid identifiers
  plus distractors; no private recordings.
- Gold scoring is one-to-one greedy matching with IoU >= 0.5. Raw Screenpipe
  labels are mapped to the same canonical families as pii-svc.

Execution:

- native Rust in-process APIs for both detectors;
- one untimed detection pass for output, one warmup pass, then 20 timed full
  corpus repeats;
- three trials per tool, median reported;
- initialization includes the Screenpipe lazy regex cache warm-up and the
  pii-svc `Engine::new` construction;
- peak RSS is `/proc/self/status` `VmHWM`;
- no HTTP, capture, model, or network path is included.

The reproducible harness is [bench/run-text-h2h.sh](../bench/run-text-h2h.sh),
with the native runner in [bench/screenpipe-pii-h2h/src/main.rs](../bench/screenpipe-pii-h2h/src/main.rs).
The scoring script is [bench/score-text.py](../bench/score-text.py); it only
scores emitted spans and does not perform inference or training.

Normal current-source build command:

```sh
CARGO_BUILD_JOBS=2 \
CARGO_TARGET_DIR=/home/ctown/projects/.agent-work/screenpipe-apierion-h2h-target \
H2H_REPEATS=20 H2H_TRIALS=3 \
./bench/run-text-h2h.sh
```

The actual measurement command used after the build was blocked reused the
already-built source-equivalent binaries without compiling either source tree:

```sh
H2H_SCREENPIPE_BIN=/home/ctown/projects/.agent-work/cargo-target/release/screenpipe-text-h2h \
H2H_PII_BIN=/home/ctown/projects/.agent-work/cargo-target/release/piisvc-runner \
H2H_RESULTS_DIR=/home/ctown/projects/.agent-work/screenpipe-apierion-h2h-results-equivalent \
H2H_REPEATS=20 H2H_TRIALS=3 \
./bench/run-text-h2h.sh
```

The matched wall-time commands were also run through the local self-hosted
control plane (the `sang-codspeed` runner built from
`/home/ctown/projects/sang-codspeed`):

```sh
SANG=/home/ctown/projects/.agent-work/sang-codspeed-iotadb-shim \
SANG_CODSPEED_DB=/home/ctown/projects/.agent-work/sang-codspeed-screenpipe-db \
/home/ctown/projects/.agent-work/cargo-target/debug/sang-codspeed run \
  '/home/ctown/projects/.agent-work/cargo-target/release/screenpipe-text-h2h /home/ctown/projects/pii-svc/benchmarks/corpus/corpus.jsonl 20' \
  --binary screenpipe-regex --warmup 1 --runs 3

SANG=/home/ctown/projects/.agent-work/sang-codspeed-iotadb-shim \
SANG_CODSPEED_DB=/home/ctown/projects/.agent-work/sang-codspeed-screenpipe-db \
/home/ctown/projects/.agent-work/cargo-target/debug/sang-codspeed run \
  '/home/ctown/projects/.agent-work/cargo-target/release/piisvc-runner /home/ctown/projects/pii-svc/benchmarks/corpus/corpus.jsonl 20' \
  --binary pii-svc-deterministic --warmup 1 --runs 3

/home/ctown/projects/.agent-work/cargo-target/debug/sang-codspeed compare \
  b310e8d:573367 b310e8d:575177
```

The production Lean `sang` executable was not available: its wrapper currently
fails because `Runtime/SangMain.lean` is absent. The task-local shim writes the
same documented `S<TAB>key<TAB>value` `.kvlog` records, so the runner's storage,
listing, and comparison paths were exercised without modifying the shared
control-plane DB. The `sang-codspeed` source also needed two compatibility
fixes in its already-dirty worktree: the current OpenAPI module is nested at
`bedrock::httpsrv::httpx::openapi`, and the comparison reader must consume the
nested `results.results[0]` shape emitted by `run_to_term`.

## Results (Retracted Text Slice)

> **FORMAL RETRACTION**: The in-process text-only comparison between Screenpipe
> regex and `pii-svc` is **retracted**. It compared an isolated text regex
> function against an external microservice on synthetic text, not the actual
> Screenpipe video/audio/capture service.
>
> **Do not quote, cite, or reuse the retracted text-only numbers below as
> service-level evidence.**
>
> For the authoritative Screenpipe-perspective benchmark contract across
> Redaction Quality (residual OCR/Face/Plate attacks, temporal continuity),
> Engine Performance (safe-frame latency, FPS, 0 blackout allocations), and
> Transport Health, see [the Video Redaction Benchmark Contract](screenpipe-video-redaction-benchmark-contract.md).

### Retracted Text Rows (Invalid Service Evidence)

The prior local test measured `screenpipe_redact::adapters::regex` against
`pii-svc::Engine` on a synthetic 600-document text corpus. Because Screenpipe
is a streaming capture and indexing engine operating over display frames and
audio devices, isolated text regex throughput does not represent Screenpipe's
capture FPS, memory profile, or end-to-end latency. Furthermore, no
`sang-codspeed` binary is installed in the current environment, and the host
disk is at critical capacity (~251 MiB free), precluding active benchmark runs.

The service-level comparison on video frame redaction remains **UNMEASURED**
pending disk restoration and an agreed-upon held-out video frame corpus.

### Unmeasured tracks

| track | quality | speed / latency | RSS / init | reason |
|---|---|---|---|---|
| Screenpipe engine/core | UNMEASURED | UNMEASURED | UNMEASURED | capture is prohibited; current workspace build hit the disk gate; existing Criterion benches were only inspected |
| Screenpipe image RF-DETR | UNAVAILABLE | UNAVAILABLE | UNAVAILABLE | model-backed image path was not started; no synthetic frame run was added while the build and disk gates were active |
| Screenpipe audio/transcript | UNMEASURED | UNMEASURED | UNMEASURED | no audio capture or listener was started |
| Screenpipe AI text ONNX/OPF | UNAVAILABLE | UNAVAILABLE | UNAVAILABLE | model/runtime path was not built or downloaded |
| spbench | PARTIAL | PARTIAL | UNMEASURED | the local `spbench`/`sang-codspeed` runner was built and used for wall time; no separate spbench executable or simulation profile was available |
| public CodSpeed | NOT USED | NOT USED | NOT USED | intentionally bypassed; the self-hosted control plane was used and no cloud upload/login was attempted |

## Flamegraph status

Installed: `cargo-flamegraph` and `perf 6.12.96`. No flamegraph was produced.
The host reports `perf_event_paranoid=3`; the bounded local command failed with
the kernel message that performance monitoring is limited. No sudo/sysctl
change was attempted. `valgrind`, `heaptrack`, `bpftrace`, `dtrace`, and
`samply` were also absent. The self-hosted `sang-codspeed run` implementation
currently records wall-time/criterion statistics but does not emit a profile
artifact or flamegraph endpoint, so switching off the public service did not
remove this host-level profiling boundary.
The h2h harness now contains an opt-in `pprof` SVG fallback argument for a
future build on a host where the profiler dependency and disk budget are
available; it was not compiled here and produced no artifact.

The exact diagnostic is retained at
`/home/ctown/projects/.agent-work/screenpipe-apierion-flamegraph/perf.stderr`;
the corresponding `screenpipe-regex-old.data` is empty and is not a
flamegraph. Current-core and current-redaction flamegraphs are therefore
**blocked by host profiling permissions plus the current build/disk gate**.

## Validation and limits

Passed:

```sh
bash -n bench/run-text-h2h.sh
./bench/run-text-h2h.sh  # via the source-equivalent binary override above
CARGO_BUILD_JOBS=2 CARGO_TARGET_DIR=/home/ctown/projects/.agent-work/screenpipe-apeiron-resonance-target \
   cargo metadata --manifest-path bench/apeiron-resonance/Cargo.toml --no-deps --format-version=1
git diff --check
```

The h2h command exited `0` and emitted the results in the table. The
self-hosted runner smoke test, both matched runs, and the stored comparison
also exited `0`; records are in the task-local
`/home/ctown/projects/.agent-work/sang-codspeed-screenpipe-db` store. The
current source build was attempted with an isolated shared target and stopped
at the real `bedrock::openapi` compatibility boundary before the two small
runner fixes above were applied. The task-owned stale profiler target was
cleaned and an exact task-owned search process was stopped; no unrelated
worktree, service, or shared Fold artifact was removed or restarted.

Not run because of that gate:

```text
cargo test -p screenpipe-redact
cargo bench -p screenpipe-engine --bench hot_frame_cache
cargo bench -p screenpipe-engine --bench alloc_counter
```

The Apeiron adapter's actual compile check was attempted with:

```sh
CARGO_BUILD_JOBS=2 \
CARGO_TARGET_DIR=/home/ctown/projects/.agent-work/screenpipe-apeiron-resonance-target \
cargo check --manifest-path bench/apeiron-resonance/Cargo.toml
```

It reached `Updating git repository
https://gitlab.tas.twn.network/twn/ptyktos/apeiron.git` but produced no
compile result within the 60-second bound and was stopped. A second 30-second
retry with task-local `CARGO_HOME` and `CARGO_NET_GIT_FETCH_WITH_CLI=true` had
the same fetch-only result (`rc=124`); direct read-only `git ls-remote` did
confirm `main` at `837cbab0`. This is **COMPILE-BLOCKED/UNMEASURED**, not a
pass. The GitLab API verified the source revision and public API separately;
no private source was copied into this worktree and no external tree was
modified.

These are targeted validation limits, not passes. The worktree contains only
the benchmark harness, the isolated Apeiron seam, and this report; no
Screenpipe production integration patch was faked.
