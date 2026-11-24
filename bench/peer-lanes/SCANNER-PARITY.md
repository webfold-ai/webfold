# SCANNER-PARITY.md — feature parity vs the incumbents

Author: Clay Townsend, Liam Lloyd, Lucas Rose-Winters · September 2026

How close the webfold scanner (proven kernel in `bench/webfold/proof/`, impl in
`bench/webfold/src/scan.rs`) is to the incumbents, feature by feature. Companion to
[`INTERNET-SCAN-LANE.md`](INTERNET-SCAN-LANE.md) (what the incumbents are) and
[`SCANNER-CLEANROOM-PLAN.md`](SCANNER-CLEANROOM-PLAN.md) (how we build). Status is
from the code on branch `claude/festive-goldberg-08rdyb` of webfold as of
2026-09-30; incumbent capabilities are from their source/docs per
INTERNET-SCAN-LANE §1.

Status key: **DONE** (built + tested/proven here), **PARTIAL** (kernel proven or
impl present but not wired into a runnable engine), **MISSING** (not started),
**N/A**.

## Matrix

| # | Feature | ZMap | masscan | RustScan | naabu | nmap | ZGrab2 | ours | Status (ours) |
|---|---|:--:|:--:|:--:|:--:|:--:|:--:|:--:|---|
| 1 | Randomized full-space address permutation (no repeat) | ✓ | ✓ | – | – | – | – | ✓ | **DONE** — apeiron odd-multiplier bijection, proven + `TargetPlan` cycle-walk |
| 2 | Correct IPv4+TCP SYN packet build + checksums | ✓ | ✓ | – | – | ✓ | – | ✓ | **DONE** — `build_syn` + RFC 1071, tests verify |
| 3 | Real raw-socket send (`IP_HDRINCL`) | ✓ | ✓ | – | – | ✓ | – | ✓ | **DONE** — `RawSocketSink`, loopback-verified (CAP_NET_RAW) |
| 4 | Raw reply capture + TCP flag parse | ✓ | ✓ | – | – | ✓ | – | ✓ | **DONE** — `RawSocketReplySource` |
| 5 | Port-state classification (open/closed/filtered) | ✓ | ✓ | ✓ | ✓ | ✓ | – | ✓ | **DONE** — `classify_tcp`, proven total/deterministic |
| 6 | Result dedup / identity | ✓ | ✓ | – | – | ✓ | – | ✓ | **DONE** — `dedup_key` injective (proven) → hashtrinity |
| 7 | Worker sharding (single host) | ✓ | ✓ | – | – | – | – | ✓ | **DONE** — `shard_*` proven partition, in `TargetPlan` |
| 8 | Exclude/blocklist ranges | ✓ | ✓ | – | – | ✓ | – | ~ | **PARTIAL** — `blocklist_emit` proven; not yet a real exclude-set in `TargetPlan` |
| 9 | Rate limiting / pacing | ✓ | ✓ | ✓ | ✓ | ✓ | – | ~ | **PARTIAL** — `rate_ok`/`backoff_ms` proven; no async pacer wired |
| 10 | Retry / timeout | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ~ | **PARTIAL** — proven (termination); not wired into a send loop |
| 11 | High-rate async engine (Mpps, sendmmsg/batched) | ✓ | ✓ | – | ~ | – | – | ✗ | **MISSING** — send loop is synchronous; no batching |
| 12 | Port ranges (ip×port sweep) | ✓ | ✓ | ✓ | ✓ | ✓ | – | ~ | **PARTIAL** — `probe_index` grid proven; `TargetPlan` is hosts-only so far |
| 13 | TCP connect scan | – | – | ✓ | ✓ | ✓ | – | ✗ | **MISSING** — easy add via `std::net::TcpStream` |
| 14 | L7 banner grab — HTTP/TLS | – | ~ | – | ~ | ✓ | ✓ | ~ | **PARTIAL** — webfold fetch/headless covers HTTP/TLS; not wired to scan results |
| 15 | L7 banner grab — non-HTTP protocols | – | ~ | – | – | ✓ | ✓ | ✗ | **MISSING** — no ssh/mysql/redis/etc. modules |
| 16 | Service/version fingerprint DB | – | ~ | – | – | ✓ | – | ~ | **PARTIAL** — `scanner/` packs + `tech_stack`; small corpus vs nmap/recog |
| 17 | OS detection | – | – | – | – | ✓ | – | ✗ | **MISSING** |
| 18 | Mass DNS | – | – | – | ~ | ✓ | – | ~ | **PARTIAL** — webfold `dns.rs` (correct, not mass-tuned) |
| 19 | TLS fingerprint (JARM / JA4) | – | – | – | – | – | ✓ | ✗ | **MISSING** — planned clean build (INTERNET-SCAN-LANE) |
| 20 | Output formats (JSON / greppable) | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ~ | **PARTIAL** — in-memory result map; no serializer yet |
| 21 | IPv6 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✗ | **MISSING** — IPv4 only |
| 22 | Distributed / multi-host coordination | ✓ (shards) | ~ | – | – | – | – | ~ | **PARTIAL** — shard math supports it; no coordinator |
| 23 | Formal correctness guarantees (coverage, termination, dedup) | – | – | – | – | – | – | ✓ | **DONE — unique.** No incumbent has this |

(✓ has it, ~ partial/config-dependent, – not its job, ✗ we don't yet.)

## Where we stand

- **The address/packet/result core is at parity and then some.** Rows 1–7 —
  permutation, packet build, raw send, raw capture, classification, dedup,
  sharding — are DONE, and rows 1/5/6/7 carry machine-checkable proofs (row 23)
  that no incumbent offers. This is the hard, correctness-critical half of a
  masscan/ZMap.
- **The engine and breadth are where the gap is.** The missing/partial rows are
  the high-rate async send loop (11), connect scan (13), non-HTTP L7 (15), OS
  detection (17), JARM/JA4 (19), IPv6 (21), and output serialization (20) — plus
  wiring the already-proven pacer/blocklist/retry/port-grid (8, 9, 10, 12) into
  the runnable engine.

## Rough parity estimate

Counting the 22 capability rows (excluding row 23, which is ours alone):
**7 DONE, 8 PARTIAL, 7 MISSING.** Weighting DONE=1, PARTIAL=0.5, that is
≈ **50%** of incumbent capability surface, concentrated in the correctness core;
the remaining ~50% is engine throughput and protocol breadth. As a *masscan-class
SYN sweeper* specifically (rows 1–12, 20, 21) we are closer — the only true blanks
there are the async engine (11) and IPv6 (21); everything else is done or a wiring
task. As a *nmap-class service/OS profiler* (15, 16, 17) we are early.

## Shortest path to a usable masscan-class tool

1. Put ports in `TargetPlan` (wire the proven `probe_index` grid) — row 12.
2. Wire `rate_ok`/`backoff_ms` into the send loop as a real pacer — rows 9, 10.
3. A real exclude-set in `TargetPlan` from a blocklist file — row 8.
4. JSON/greppable output — row 20.
5. Batched send (`sendmmsg`) for throughput — row 11.

Rows 1–7 and 23 already hold, so after 1–4 we have a correct, authorized,
rate-limited, resumable SYN scanner with formal coverage/dedup guarantees; step 5
is the throughput climb toward masscan's Mpps.
