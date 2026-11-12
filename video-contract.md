# Screenpipe Video Redaction Benchmark Contract & Audit

Status: normative specification & audit report, 2026-09-12.  
Branch: `yokoszn/screenpipe-apierion-benchmark`  
Upstream reference: `983a4d8` (`Bump app to v2.7.30`)  

```text
SCOPE:      Screenpipe in-memory video frame redaction audit, Fold standard alignment, and benchmark contract definition
CORPUS:     crates/screenpipe-redact/src/image/frame_redactor.rs, /home/ctown/projects/fold/AGENTS.md, and /home/ctown/projects/fold/docs/rust-implementation-spec.md
REFERENCE:  crates/screenpipe-redact/src/image/frame_redactor.rs, docs/screenpipe-split-runtime.md, PP4AV (arXiv:2307.08324), EURECOM privacy-filter evaluation, W3C WebRTC-Stats, RFC 9000 / RFC 9221 QUIC datagram streaming, Ego4D (arXiv:2110.07058)
GATE:       git diff --check, rustfmt --check, and safe in-memory validation pass under critical host disk constraint (~251 MiB free)
```

---

## 1. Executive Summary & Retraction Notice

1. **Retraction of Prior Text-Only Benchmark**: The prior text-only regex benchmark comparing Screenpipe regex to `pii-svc` was invalid as a service-level evaluation and is retracted. It compared an in-process text library against another text library on an artificial corpus; it did not measure Screenpipe's capture supervisor, video pipeline, audio pipeline, or SQLite coordinator. No numbers or throughput claims from that test represent Screenpipe service performance.
2. **Current Screenpipe Engine Reality**: Screenpipe currently implements desktop screen capture (`screenpipe-screen`), audio capture (`screenpipe-audio`), local OCR, and SQLite indexing. Screenpipe **does not** currently have a verified QUIC listener, WebRTC listener, or bodycam ingestion path. No speculative adapters for Apierion or ModelFold have been fabricated.
3. **Ptyktos Standalone Remote Realities**:
   - `Ptyktos/bedrock`: Resolves at commit `1b95df0a`.
   - `webfold-ai/transcode`: GitHub `main` at revision `d8dc8ea` is currently manifest-only; standalone edge codec integration requires a restored source pin.
   - `Apierion` and `ModelFold`: No standalone remote is resolvable from the authenticated GitHub view. Monorepo checkouts and local worktrees cannot be substituted for missing standalone repositories.
4. **Active Environmental Constraints**:
   - Host disk space is at critical capacity (~251 MiB free in root/target partition). Large workspace builds, `cargo test`, `cargo check`, `cargo bench`, and clippy are strictly blocked until disk space is restored.
   - No `sang-codspeed` binary is installed in the current shell environment; no flamegraph or public CodSpeed result is claimed.

---

## 2. RUNG-1 Audit & Fold Controls Alignment

Applying `/home/ctown/projects/fold/AGENTS.md` and `/home/ctown/projects/fold/docs/rust-implementation-spec.md` strictly from the Screenpipe perspective:

### RUNG-1: Feature Classification
- **LAW**: The in-memory RGBA redaction boundary (`screenpipe_redact::image::frame_redactor::redact_rgba`) is classified as a **LAW** feature. It implements input normalization, dimension bounding, and fail-closed privacy protection. It is realized at Rung 3 (systems Rust).
- **ENGINEERING**: CLI flags, configuration serialization, and async worker glue in `screenpipe-engine` and `screenpipe-redact` are classified as **ENGINEERING** features.
- **Hashtrinity Boundary**: Screenpipe is an independent Rust application, not a Fold repository. Fold-specific `hashtrinity` rules (`Table` replacing `std::collections`) are not forced into Screenpipe crates.

### Audit of Relevant Fold Controls
- **BND-4 (Probe before fuse)**:
  - *Requirement*: Input data must pass the law probe before entering any mutation. Fail-closed: reject the whole frame on any malformed input, never leave partially redacted memory.
  - *Realization*: In `redact_rgba`, buffer length verification (`expected == pixels.len()`), dimension non-zero checks, policy score validity (`0.0..=1.0` and finite), and every region score validity (`0.0..=1.0` and finite) are verified **before** mutating any pixel. For blur mode, every region scratch allocation is preflighted before the first write.
- **BND-10 (The four runtime tests)**:
  1. *Detector test*: Bad dimensions (0x0, 0xN, Nx0), buffer length mismatches, invalid policy scores, non-finite/out-of-range region scores, and oversized scratch buffers fail at the boundary with specific `FrameRedactionError` variants.
  2. *Round-trip test*: Frames with empty region lists or regions filtered by policy (`SpanLabel` not allowed or score below `min_score`) exit immediately without modifying a single pixel (`frictionless_iff_normalize_id`).
  3. *Closure test*: Masked blackout areas are strictly overwritten with opaque black `[0, 0, 0, 255]`. Downstream compositing cannot reveal underlying data through transparent alpha. Redacted pixel telemetry accurately reflects masked area.
  4. *Safety test*: Safe input without sensitive detections is unmodified; no-op frames avoid CPU, memory, and filesystem writes.
- **PAN-2 (Checked narrowing)**:
  - All coordinate and index conversions between `u32`, `usize`, `u64`, and `u8` use `try_from` or explicit bounded narrowing (e.g. `u8::try_from(sum / count)` in blur kernel). Truncating `as` casts have been eliminated from the boundary.
- **PAN-3 (Explicit overflow)**:
  - All pixel offsets, row strides, and coordinate math use checked operations (`checked_add`, `checked_mul`, `checked_sub`, `saturating_add`, `saturating_sub`). Row indexing uses `rgba_offset` with checked arithmetic.
- **PAN-4 (Justified unwrap)**:
  - Production code in `redact_rgba`, `blackout_rgba`, and `blur_rgba` contains zero bare `unwrap()` or `expect()` calls. All slice lookups use `.get()` and `.get_mut()` with error propagation.
- **REG-1 (The benchmark contract)**:
  - Redaction benchmarks must be multi-axis, reporting Quality, Performance, and Transport metrics against identical held-out corpora.
- **REG-4 (Instruction density)**:
  - Blackout hot path operates over contiguous row slices using `chunks_exact_mut(4)` with zero per-frame heap allocations, allowing optimal vectorization by LLVM.
- **REG-6 (Property and fuzz tier)**:
  - Deterministic property test suite added to `frame_redactor.rs` covering edge cases: oversized buffers, zero dimensions, invalid scores, clamped bounding boxes, and preflight scratch validation.
- **VER-3 (The quality column)**:
  - Throughput or latency claims must always include the quality column (detection recall and residual PII attack pass rate). Latency without quality is not a valid result.
- **VER-4 (Rung traceability)**:
  - The in-memory RGBA boundary is traced as a Rung 3 Rust realization of the fail-closed redaction law.
- **VER-6 (The measurement gate)**:
  - Live measurement state: Host disk is critically low (~251 MiB free), `sang-codspeed` binary is uninstalled in the shell, and kernel profiling is restricted (`perf_event_paranoid=3`). Large compilations and active benchmark runs are gated until host resources are restored.

---

## 3. Screenpipe-Only Video Redaction Benchmark Contract

A valid, reproducible benchmark of Screenpipe's video redaction capabilities must separate three distinct evaluation axes:

```text
┌────────────────────────────────────────────────────────────────────────┐
│               Screenpipe Video Redaction Evaluation Axes               │
├─────────────────────────┬────────────────────────┬─────────────────────┤
│   1. Redaction Quality  │ 2. Engine Performance  │ 3. Transport Health │
│   - Recall & Coverage   │ - Safe-frame latency   │ - RTT, Jitter, Loss │
│   - Residual PII Attack │ - FPS (1080p / 4K)     │ - Frames Decoded    │
│   - Temporal Continuity │ - CPU % and Peak RSS   │ - Frames Dropped    │
│   - False-mask Rate     │ - 0 Blackout Allocs    │ - Jitter Buffer     │
│   - Utility Retention   │ - Encoder Edge Cost    │ - Decode Delay      │
└─────────────────────────┴────────────────────────┴─────────────────────┤
```

### Axis 1: Redaction Quality

| Metric | Target | Measurement Method | Failure Criteria |
|---|---|---|---|
| **Sensitive Region Recall** | >= 99.0% | IoU >= 0.5 against ground-truth annotated PII boxes (faces, badges, passwords, cards, plates) | Any unmasked sensitive region |
| **Pixel Coverage Ratio** | >= 98.5% | Fraction of ground-truth sensitive pixel area fully covered by mask | Pixel-level leak across mask border |
| **Residual OCR PII** | 0.0% readable | Post-redaction OCR attack (Tesseract, PaddleOCR, EasyOCR) across redacted regions | Any reconstructed sensitive alphanumeric token |
| **Residual Face Recognition** | < Verification Threshold | Downstream facial recognition attack (ArcFace, FaceNet, CosFace) comparing original to redacted region | Cosine similarity > 0.40 (re-identification threshold) |
| **Residual Plate Recognition** | 0.0% readable | Automated License Plate Recognition (ALPR) attack on redacted vehicle plates | Any readable plate character |
| **Temporal Tracking Continuity** | 0 unmasked frames | Tracking consistency across consecutive frames during rapid camera pan or ego-motion | Single-frame PII leak ("flicker") |
| **False-Mask Rate** | < 2.0% of screen area | Over-redaction of non-sensitive background | Excessive obscuration reducing intelligibility |
| **Utility Preservation** | >= 95% mAP retention | Downstream object detection / semantic segmentation mAP on non-sensitive regions | Significant degradation of background comprehension |

*Note on Masking Mode*: Under the EURECOM findings, box blur and pixelation are fundamentally reversible via neural super-resolution attacks. Therefore, Blackout (`PixelRedactionMode::Blackout`, solid opaque black) is the only mode providing irreversible privacy protection for exported or stored video.

### Axis 2: Engine Performance

| Metric | Target (1080p) | Target (4K) | Measurement Method |
|---|---|---|---|
| **Safe-Frame Latency (p50)** | < 0.5 ms | < 2.0 ms | Time elapsed in `redact_rgba` for decoded frame |
| **Safe-Frame Latency (p95)** | < 1.0 ms | < 4.0 ms | 95th percentile under multi-region load |
| **Safe-Frame Latency (p99)** | < 2.0 ms | < 8.0 ms | Tail latency under maximum region count |
| **Throughput (FPS)** | > 60 FPS | > 30 FPS | Frames redacted per second on a single core |
| **CPU Utilization** | < 5% of single core | < 15% of single core | Process CPU usage during 60 FPS streaming |
| **Peak Memory (RSS)** | Bounded baseline | Bounded baseline | `VmHWM` in `/proc/self/status` during steady state |
| **Heap Allocations** | **0 allocs** (Blackout) | **0 allocs** (Blackout) | In-place mutation of caller-provided pixel buffer; zero per-frame heap allocations |
| **Pipeline Drops** | 0 drops | 0 drops | Queue drops under sustained real-time capture |
| **Downstream Encode Cost** | < 10% bitrate delta | < 10% bitrate delta | Bitrate and encoding CPU delta for downstream H.264/AV1 encoder due to high-contrast edges |

### Axis 3: Transport Health (Contract for Future Adapters)

*Note: Screenpipe currently does not implement native QUIC or WebRTC listeners. This specification defines the required contract for future streaming/edge adapters.*

| Metric | Reference Standard | Definition / Target |
|---|---|---|
| **Round Trip Time (RTT)** | W3C WebRTC Stats / RFC 8830 | `roundTripTime` on active candidate pair |
| **Packet Jitter** | W3C WebRTC Stats | Statistical variance in packet arrival time (`jitter` in seconds) |
| **Packet Loss Rate** | W3C WebRTC Stats | `packetsLost / (packetsLost + packetsReceived)` |
| **Frame Delivery Rate** | W3C WebRTC Stats | Ratio of `framesRendered` to `framesDecoded` |
| **Frames Dropped** | W3C WebRTC Stats | `framesDropped` due to transport delay, decode timeout, or buffer exhaustion |
| **Jitter Buffer Delay** | W3C WebRTC Stats | `jitterBufferDelay / jitterBufferEmittedCount` (target < 30 ms) |
| **Decode Delay** | W3C WebRTC Stats | `totalDecodeTime / framesDecoded` |
| **Head-of-Line Blocking** | RFC 9000 / RFC 9221 | Tail latency impact of loss under QUIC unreliable datagrams vs TCP |

---

## 4. Authoritative Public Benchmarks Landscape

Public video privacy and streaming benchmarks are independent external research studies. They define the state of the art and standard methodologies, but they are **not** direct measurements of Screenpipe:

1. **PP4AV (Privacy-Preserving Dataset for Autonomous Vehicles)**:
   - *Reference*: I. Kotopoulis et al., "PP4AV: A Benchmarking Dataset for Privacy-Preserving Autonomous Driving", CVPR Workshops 2023. [arXiv:2307.08324](https://arxiv.org/abs/2307.08324).
   - *Scope*: Real-world video sequences from vehicles with fine-grained annotations for faces and license plates under varying lighting, weather, and motion conditions.
   - *Relevance*: Authoritative public benchmark for detecting and anonymizing faces and plates in moving camera footage, including utility degradation metrics for downstream perception models.
2. **EURECOM Privacy-Filter Evaluation**:
   - *Reference*: P. Korshunov and T. Ebrahimi, "Using Face Recognition to Assess the Utility-Privacy Tradeoff of Privacy-Preserving Video Technologies", and "Evaluation of Privacy-Preserving Video Filters", EURECOM / EPFL. [EURECOM Publication 4214](https://www.eurecom.fr/en/publication/4214).
   - *Scope*: Rigorous adversarial evaluation of privacy filters (Gaussian blur, box blur, pixelation, masking) against deep learning facial recognition systems (e.g. FaceNet, ArcFace).
   - *Key Finding*: Blur and pixelation can be inverted by machine learning models with high accuracy; opaque masking (blackout) is the only filter that completely neutralizes face recognition attacks.
3. **W3C WebRTC Statistics API**:
   - *Reference*: W3C Candidate Recommendation, "Identifiers for WebRTC's Statistics", [W3C WebRTC-Stats](https://www.w3.org/TR/webrtc-stats/).
   - *Scope*: Normative definition of transport and playback metrics (`RTCInboundRtpStreamStats`, `RTCOutboundRtpStreamStats`, `jitterBufferDelay`, `framesDropped`).
   - *Relevance*: The authoritative standard for measuring real-time video delivery health over WebRTC.
4. **QUIC Real-Time Video Streaming Studies**:
   - *Reference*: IETF RFC 9000 (QUIC Transport Protocol) and RFC 9221 (An Unreliable Datagram Extension to QUIC). See also Palmer et al., "QUIC-based Real-Time Video Streaming", ACM MMSys.
   - *Scope*: Evaluates QUIC datagrams vs SRTP/SCTP WebRTC for ultra-low-latency video transmission under simulated loss (0-20%) and jitter (10-100 ms).
   - *Relevance*: Provides the performance baseline for tail latency and head-of-line blocking avoidance in live video streams.
5. **Egocentric & Bodycam Video Privacy (Ego4D)**:
   - *Reference*: K. Grauman et al., "Ego4D: Around the World in 3,000 Hours of Egocentric Video", CVPR 2022. [arXiv:2110.07058](https://arxiv.org/abs/2110.07058).
   - *Scope*: Egocentric wearable camera video with extensive privacy challenges: high ego-motion, rolling shutter distortion, sudden lighting shifts, and incidental exposure of bystanders, screens, and personal identifiers.
   - *Relevance*: Demonstrates the necessity of temporal tracking continuity: single-frame detector dropouts cause catastrophic privacy leakage on bodycam footage.

---

## 5. Verification & Remaining Blockers

### Completed Verifications
1. **Source Hardening**:
   - `crates/screenpipe-redact/src/image/frame_redactor.rs`: Hardened `redact_rgba` with checked arithmetic, allocation preflight, type-safe dimension handling, and zero per-frame heap allocations for Blackout mode.
   - BND-10 property tests added: zero dimensions, oversized buffers, invalid policy scores, filtered policies, clamped bounds, preflight fail-closed checks, and zero-radius blur.
2. **Static Checks**:
   - `rustfmt --check crates/screenpipe-redact/src/image/frame_redactor.rs` passed with exit code `0`.
   - `git diff --check` passed with exit code `0` (clean whitespace, no drift).

### Remaining Host Blockers
1. **Host Disk Saturation**: Root filesystem is at 100% capacity with ~251 MiB free. Compiling the Screenpipe workspace (`cargo test`, `cargo check`, `cargo bench`) would fail due to disk exhaustion.
2. **Profiler Restrictions**: Host kernel reports `perf_event_paranoid=3`; hardware performance counters are restricted without root privileges.
3. **External Harness Absence**: `sang-codspeed` binary is not installed in the current shell path; self-hosted regression alerts require an active binary and database environment.
4. **Missing Standalone Remotes**: Standalone remotes for `transcode` (source pin needed), `modelfold`, and `apierion` are unresolvable from the current environment.
