# SCANNER-TEST-HARNESS.md — running the scanner where this container can't

Author: Clay Townsend, Liam Lloyd, Lucas Rose-Winters · September 2026

The scanner lives in `webfold` (`proof/scan_algebra.rs` + `proof/ScanProofs.lean`
for the proven kernel, `src/scan.rs` for the implementation). Most of it builds
and tests in any environment; three things need a capability or a network this
build container does not have. This document says exactly what is verified where,
what is missing, and how to run the blocked parts on a host that has the
requirements.

## What is verified in the ordinary build container

- `cargo test --features scan` — 13 tests: target planning (coverage-once across
  shards, disjoint shards), RFC 1071 checksums verify, `wire::sweep` classifies
  open/closed/filtered over a mock transport, dry-run counts, and
  `sweep_drives_real_loopback_socket` (built SYN buffers transit a real UDP
  socket on 127.0.0.1).
- `cargo test --features scan-raw` — same, plus the real raw-socket types
  compile. The one raw end-to-end test is `#[ignore]` (see below).
- The kernel's algebraic properties are additionally checked numerically (see
  `bench/webfold/proof/SCAN-PROOF-STATUS.md`).

## Blocked here, and what each needs

| Blocked item | Why it can't run in the build container | Requirement to run it |
|---|---|---|
| Raw-socket send/recv end to end | Needs `CAP_NET_RAW`. (This container happens to have it, but a normal CI runner will not.) | Linux/Unix host with `CAP_NET_RAW` — root, or `setcap cap_net_raw+ep` on the test binary. |
| Any non-loopback probe | Outbound is proxied/blocked, and scanning non-owned space is disallowed. | An **authorized** target range you own or have written permission to scan (INTERNET-SCAN-LANE §0), on a host with direct egress. |
| Lean proof check | No Lean/Aeneas toolchain installed. | A host with `leanprover/lean4:v4.31.0` + charon + aeneas; run `bench/webfold/proof/regen.sh` then `lake build`. |

## Harness A — raw-socket path (privileged host, loopback, no external traffic)

Proves the real `SOCK_RAW`/`IP_HDRINCL` send and the raw reply parser, entirely
on `127.0.0.1`. Needs `CAP_NET_RAW`; sends nothing off-box.

```sh
# as root, or: sudo setcap cap_net_raw+ep <test-binary>
cd webfold
cargo test --features scan-raw -- --ignored raw_socket
# expect: raw_socket_send_and_capture_loopback ... ok
```

## Harness B — authorized live sweep (egress host, owned range)

Only on a range you are authorized to scan. This is the one that needs the
INTERNET-SCAN-LANE §0 conditions in place first (scanner identified by reverse
DNS + a hosted notice + WHOIS abuse contact, opt-out blocklist applied, per-network
rate limit). Skeleton, not a turnkey command:

```rust
use webfold::scan::{TargetPlan, build_syn};
use webfold::scan::wire::{RawSocketSink, RawSocketReplySource, sweep};

// AUTHORIZED range only. base = network addr (host bits zero).
let plan = TargetPlan::new(base, prefix_len, key, worker, workers);
let mut tx = RawSocketSink::new()?;             // CAP_NET_RAW
let mut rx = RawSocketReplySource::new(4096)?;  // CAP_NET_RAW
let results = sweep(plan, src_ip, sport, dport, seq, &mut tx, &mut rx)?;
```

Run it on the smallest authorized block first and confirm the result map matches
a known-good reference (e.g. a single host you control with a known open port)
before widening. The rate pacer and blocklist wiring (INTERNET-SCAN-PARITY.md
"partial" rows) must be in place before any block larger than a lab subnet.

## Harness C — Lean proof check (toolchain host)

```sh
cd bench/webfold/proof
./regen.sh        # charon+aeneas: (re)generates WebfoldMath.lean + ScanMath.lean
lake build        # discharges WebfoldProofs + ScanProofs
```

Until this runs, treat the Lean theorems as stated-and-numerically-confirmed, not
machine-checked (SCAN-PROOF-STATUS.md).

## CI wiring (recommendation, not yet added)

- Default CI job: `cargo test --features scan` — runs anywhere, no privilege.
- Privileged job (self-hosted runner with `CAP_NET_RAW`, loopback only):
  `cargo test --features scan-raw -- --ignored raw_socket`.
- Toolchain job (Lean image): Harness C.
- No job scans a real external range; that stays a manual, authorized operation.
