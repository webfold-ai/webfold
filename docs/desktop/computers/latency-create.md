# Create latency: where the time goes, what was cut, and the warm pool

This is the account of creating a Computer: from "create" until a frame can be read, on the process
tier (an Xvfb child) and the container tier (runc), cold and from a warm pool, plus the same through
the gateway. The micro-VM tier is at the end: its fast path is written and tested against the strict
fake and the real Firecracker binary as far as a host without KVM goes, and **its restore time is NOT
measured**.

## How to read the numbers

* **Machine.** A 4 vCPU shared sandbox VM (Intel Xeon @ 2.80 GHz) on which other builds and test suites
  were running the whole time. The load average is printed with every table because it was between 5 and
  15 on a 4 vCPU machine. Medians are reasonably stable between runs; p90 and max are not, and the
  third before/after round below is visibly worse for both sides because the load doubled. An idle
  machine is faster: treat every absolute value as an upper bound and every ratio as approximate.
* **Statistics.** n = 50 per row (after 2 uncounted warm-ups), median / p90 / max in ms. Percentiles are
  nearest-rank.
* **What a row means.** `backend.create` is `OciBackend::create` / `LocalXvfbBackend::create`
  returning: the display accepts an authenticated connection. `first frame` is the first full-screen
  `GetImage` after that. `manager.create` is `ComputerManager::create` with a real, fsynced, anchored
  audit trail. `claim` is `manager.create` served from the pool.
* **Release and debug.** Release is `cargo bench`; debug is the same harness built unoptimised
  (`computer-init` and the gateway too). Debug is what `cargo test` runs.
* **Reproduce.** `cargo bench -p computer-oci --bench create -- --runs 50 --pool` (release; needs
  root, runc and Xvfb); `cargo test -p computer-oci --bench create -- --runs 50 --pool` (debug);
  `cargo test --release -p computer-gateway --test create_latency -- --ignored --nocapture profile`.
  The before/after harness is `tests/create_latency.rs` of `computer-oci` and `computer-session`
  (`-- --ignored --nocapture profile`, `COMPUTER_CREATE_RUNS=50`), run against this tree and against
  the commit before the work (`5f602cc`).

## Cold create, phase by phase (final code)

Release, load average 9.3 at the start (7.4 at the end):

| container tier (runc) | median | p90 | max |
|---|---|---|---|
| `state_file` | 0.24 | 0.33 | 1.49 |
| `session_dirs` | 0.25 | 0.35 | 0.39 |
| `cookie_xauth` | 0.07 | 0.09 | 0.14 |
| `resolv_conf` | 0.05 | 0.11 | 0.16 |
| `build_spec` | 0.33 | 0.53 | 2.21 |
| `write_config` | 0.12 | 0.18 | 0.84 |
| **`runc_run`** (`run --detach`: create + start in one runtime process) | **97.5** | 151.4 | 224.9 |
| `read_pid` | 0.08 | 0.15 | 6.82 |
| **`xvfb_ready`** (display accepts an authenticated connection) | **56.5** | 86.0 | 140.0 |
| `backend.create` | 159.2 | 232.8 | 292.7 |
| `audit.open` (runs **alongside** `backend.create`) | 30.8 | 56.9 | 181.1 |
| `manager.create` | 171.0 | 235.8 | 301.9 |
| first frame (after) | 10.9 | 21.7 | 58.9 |
| **READY** (create + frame) | **182.4** | 244.1 | 360.8 |
| destroy (not create) | 179.9 | 211.8 | 274.4 |

| process tier (Xvfb child) | median | p90 | max |
|---|---|---|---|
| `preflight` | 1.73 | 5.75 | 9.10 |
| `cgroup` | 1.24 | 2.71 | 20.42 |
| `dirs` | 0.20 | 0.49 | 0.66 |
| **`xvfb_start_to_ready`** | **82.4** | 96.7 | 153.7 |
| `pids_file` | 0.32 | 0.47 | 0.79 |
| `backend.create` | 87.0 | 103.0 | 157.6 |
| `audit.open` (alongside) | 37.1 | 71.3 | 104.8 |
| `manager.create` | 102.4 | 128.2 | 162.4 |
| first frame (after) | 12.5 | 15.6 | 19.4 |
| **READY** (create + frame) | **115.2** | 139.6 | 179.7 |
| destroy (not create) | 14.6 | 44.2 | 60.8 |

Debug, load average 7.1 at the start and 14.1 at the end (the second half of this run was the noisiest
of all, which is why its p90 and max are large):

| | container median / p90 / max | process median / p90 / max |
|---|---|---|
| `backend.create` | 196.1 / 447.8 / 1036 | 115.4 / 490.0 / 787.8 |
| `runc_run` / `xvfb_start_to_ready` | 119.6 / 295.9 / 729 | 105.3 / 363.9 / 702.0 |
| `xvfb_ready` (container) | 62.1 / 227.5 / 708.7 | |
| `audit.open` | 31.8 / 48.0 / 199.9 | 39.9 / 304.8 / 592.7 |
| `manager.create` | 224.0 / 467.2 / 1064 | 158.9 / 744.0 / 893.4 |
| first frame | 37.7 / 54.0 / 64.0 | 34.0 / 59.6 / 194.4 |
| **READY** | **268.5** / 499.2 / 1128 | **211.3** / 814.5 / 949.0 |

Everything the gateway does itself before the runtime or Xvfb starts (state file, directories, cookie,
resolv.conf, spec, config, pid, cgroup, preflight) adds up to **under 2 ms** in the container tier and
**under 4 ms** in the process tier. The create is two things: starting the runtime and starting Xvfb.

## What was cut, with before and after

### Before and after, back to back

The harness (`tests/create_latency.rs`, create + first frame through the backend, no manager and no
audit, n = 50, release) was run against the commit before this work (`5f602cc`) and against this tree,
alternating, three rounds. The second and third rounds were run while the load average rose; the third is
shown because it is the truth about this machine, not because it is a good measurement.

| | before: median / p90 / max | after: median / p90 / max | load (before, after) |
|---|---|---|---|
| container, round 1 | 142.6 / 191.5 / 262.4 | 138.8 / 194.7 / 234.0 | 6.7, 7.7 |
| container, round 2 | 164.2 / 396.4 / 804.8 | 126.1 / 173.4 / 282.4 | 7.7, 6.1 |
| container, round 3 | 345.5 / 965.6 / 1561 | 123.7 / 219.7 / 425.2 | 14.3, 10.9 |
| process, round 1 | 135.0 / 173.8 / 185.5 | 80.1 / 100.7 / 129.4 | 6.9, 7.3 |
| process, round 2 | 141.3 / 271.7 / 843.8 | 96.2 / 136.5 / 227.2 | 10.0, 6.5 |
| process, round 3 | 169.8 / 269.6 / 432.7 | 138.8 / 312.6 / 582.6 | 14.7, 12.2 |
| container, debug (1 round) | 159.5 / 201.2 / 274.5 | 128.0 / 160.2 / 191.8 | 5.8, 6.6 |
| process, debug (1 round) | 167.0 / 200.1 / 238.7 | 113.9 / 135.1 / 171.5 | 5.6, 6.0 |

Median of the three release medians: **container 164 ms → 126 ms (about -23 %)**, **process 141 ms →
96 ms (about -32 %)**. Honest reading: the process tier improved clearly; the container tier improved
by a fifth at most, and in the quietest round (round 1) by almost nothing, because what it waits for is
dominated by the runtime and by Xvfb, which this work did not make faster inside the container.

### Per cut

Not every cut could be switched off on its own; where it could not, the evidence is a direct
measurement of the thing it removed.

| cut | what changed | evidence |
|---|---|---|
| **Xvfb without GLX** | the default extra arguments are `-extension GLX`. GLX pulls in the software GL stack at server start | measured on bare Xvfb, interleaved, n = 58, load 10 to 12: time from `fork` to the first answered X setup request, **GLX on 106.5 ms median (p90 143.5), GLX off 53.2 ms (p90 82.2)**. This is the largest single cut of the process tier and the reason its first frame also got faster (14 to 10 ms) |
| **event-driven readiness** | the display wait is `inotify` on the socket directory + a `pidfd` on the server + one setup exchange, instead of polling every 25 ms (and 10 ms in the display start) | not ablated alone. Derived from the old intervals: a 25 ms poll adds on average half the interval, **about 12 ms**, and a death was noticed at the next tick. The deterministic tests (`computer-display::x11/tests/ready.rs`: late socket, late reply, wrong cookie, death before the socket, timeout, directory not there yet, no pidfd) show the wait ends within a few ms of the event |
| **runtime child wait on a `pidfd`** | `wait_until` polls a `pidfd` instead of `try_wait` + `sleep(2 ms)` | derived: about 1 ms mean saved per runtime call; with the next cut there is one call instead of three |
| **`run --detach` instead of `create`, `state`, `start`** | a Computer that has no network interface to attach needs nothing done between create and start, so the runtime is started once, and the init pid is read from the pid file the runtime wrote (`read_pid` 0.08 ms) instead of asking `runc state` | the removed calls were whole runtime processes (a runc invocation is tens of ms under this load). Not ablated: `runc_run` above is the one remaining call |
| **fsyncs off the create path** | see the table below | measured fsync cost on this disk |
| **audit open alongside the desktop start** (new in this change) | `ComputerManager::create` opens the audit trail (first record durable) on another thread while the backend creates the desktop; both finish before `Computer::start` | `manager.create` 171 ms vs `backend.create` + `audit.open` = 190 ms in the container tier (-19 ms, about -10 %); 102 vs 124 ms in the process tier (-22 ms, about -18 %). If the audit cannot be opened, the desktop that was started meanwhile is destroyed and no Computer exists (tests: `a_cold_create_costs_the_longer_of_audit_and_desktop_not_their_sum`, `a_cold_create_whose_audit_cannot_open_destroys_the_desktop_it_started`) |

**Not done, and why.** *Spec / bundle caching:* `build_spec` + `write_config` are 0.45 ms of 159, so there is
nothing to cache; the rootfs was already cached by content digest. *Further parallelising:* the two
big phases (the runtime and Xvfb) are sequential in the container tier because Xvfb is a process inside
the container the runtime is starting; the cgroup / dirs / cookie steps are under 2 ms in total. The
only independent pair was the audit open and the start, now overlapped.

### The fsync decisions

Measured on this machine's disk (200 small file creates, median / p90 ms, repeated twice):
**no fsync 0.05 to 0.26 / 0.16 to 0.36; with fsync 3.99 / 4.2 to 5.1** (maxima up to 68 ms). Five
fsyncs on the create path were about 20 ms of every create at idle and more under I/O load.

| file | decision | why |
|---|---|---|
| container `state.json`, `config.json`, `resolv.conf` (`write_private` in `computer-oci`) | **dropped** | they describe a container, cgroup, veth and firewall table that do not survive the host. After a gateway crash the page cache still holds them; after a power loss the thing they describe is gone. `reap_stale` already treats a missing or torn `state.json` as "remove the directory" |
| Xauthority cookie (`computer-display::x11`) | **dropped** | fresh per start, in a per-Computer directory removed on destroy and by crash recovery; the server it authenticates dies with the host |
| process tier `pids` file (written by rename) | **dropped** the fsync, kept the rename | the file lets a restarted gateway find processes of a crashed one; a process crash leaves the page cache intact; a power loss kills the processes it names. The rename still keeps a half-written file from being seen |
| **audit trail: first record, anchors, key** | **kept** | this is the one thing that must be true on disk before a Computer exists: nothing a Computer does may happen unrecorded. `Computer::start` refuses a Computer whose first record is not durable. This is now also the floor of the warm claim, see below |
| snapshot files of the micro-VM tier | the template's `meta.json` is synced; the snapshot itself is a cache that is rebuilt if damaged | a lost snapshot costs one boot, not data |

## Warm claim: the numbers

The pool keeps desktops started and unclaimed (design below). A claim pops one, verifies it, binds an id,
a tenant, an audit trail and tokens, and returns. n = 50, pool of 2, one claim at a time, each claim
followed by a wait for the refill (not counted).

Release (load 9.3 to 9.7):

| | cold `manager.create` | warm claim, audit **on** | warm claim, audit **off** |
|---|---|---|---|
| container | 171.0 / 235.8 / 301.9 | **56.0 / 90.8 / 233.3** | **1.34 / 4.80 / 141.9** |
| process | 102.4 / 128.2 / 162.4 | **46.6 / 62.5 / 161.9** | **1.11 / 4.03 / 7.26** |
| container, claim + first frame | 182.4 / 244.1 / 360.8 | 68.2 / 98.2 / 242.2 | 11.6 / 20.3 / 150.2 |
| process, claim + first frame | 115.2 / 139.6 / 179.7 | 57.1 / 73.5 / 173.2 | 15.2 / 21.2 / 36.7 |

Debug (load 7 to 14; same shape, larger and noisier): container claim 69.9 (audit on) / 3.0 (off);
process claim 174.0 (audit on) / 2.4 (off); claim + first frame 138.3 / 61.6 and 292.0 / 58.3.

**What the table says.** The mechanical claim is **1 to 3 ms** in both tiers (earlier, in a quiet moment,
a real container claim was 1.8 ms). What is left with the audit on is the audit trail's durable first
record: **about 45 to 55 ms of fsync-bound work on this loaded disk** (`audit.open` is 31 to 37 ms
median in the cold tables, on its own thread there, but on the critical path here because nothing else
is left to overlap it with). The pool cannot take that off: an audit trail is bound to the Computer's id
and the tenant, which do not exist before the claim (see the security argument). Reducing it means
making the audit's own durable open cheaper (batching its fsyncs), which is the audit component's
business, not the pool's.

### Through the gateway: `POST /v1/computers` to the first frame on a viewer's WebSocket

Real gateway on loopback, the fsynced and anchored audit **on**, default-size Computer, view token,
WebSocket upgrade, RFB handshake, first framebuffer update; n = 50 each.

| | `POST /v1/computers` median / p90 / max | create → first frame median / p90 / max | load at start |
|---|---|---|---|
| cold, release | 74.9 / 90.1 / 111.1 | **102.2** / 119.7 / 142.7 | 4.9 |
| **warm, release** | **9.8** / 13.7 / 52.0 | **39.0** / 45.0 / 85.1 | 4.9 |
| cold, debug | 92.0 / 106.6 / 134.6 | 279.2 / 314.4 / 357.2 | 3.7 |
| warm, debug | 21.2 / 26.3 / 44.0 | 208.4 / 235.6 / 251.0 | 3.4 |

Release: the warm create answers in about a tenth of the cold time and the whole path to a visible
frame takes 39 ms instead of 102 ms (-62 %). In debug the first frame itself (WebSocket, token, RFB
handshake and the encoder, all unoptimised) is about 190 ms and hides most of it. The POST here is
cheaper than `manager.create` in the table above because this machine was quieter during these runs.

## The pool: design and security argument

`ComputerManager::with_pool(PoolConfig)`; the gateway's `warm_pool: {size, max_idle_secs}`. Supported by
the process tier and the container tier, and by the micro-VM tier **only through snapshot restore**
(below). A backend opts in with `supports_pool()` and makes members through `create_pooled`.

**What a member is.** A complete, running, unclaimed desktop: the display up, the container started.
It has **no tenant, no Computer id, no capability token, no audit trail and no workload**. Those come
into existence at claim time, in the claimant's own request. The class of a member is its backend-visible
spec (size, hardening, accessibility bus), keyed by the spec's `Debug` text with the per-request timers
reset, so a field added to the spec joins the key automatically instead of being ignored.

**A claim, in order** (`ComputerManager::create`):

1. Under the registry lock the member is popped from its class. Exactly one claimant can own it; a
   second sees an empty queue and creates cold.
2. A member older than `max_idle_secs` (by the manager's clock) is destroyed instead.
3. The backend's `claim_check` verifies it outside the lock: the display server and the init are alive,
   **no workload has ever run**, and, for the X-based tiers, `assert_pristine`: no client window under
   the root and no owner of the PRIMARY / SECONDARY / CLIPBOARD selection (so no clipboard content carries
   over). A member that fails is destroyed, never repaired and never offered again.
4. A **new random Computer id** is generated (the member's internal name is never returned by any
   tenant-facing API; `pool_origin` is for operators), the audit trail is opened for *that* id and the
   claimant's tenant, and `Computer::start` builds the arbiter, the token store and the input connection
   fresh around the instance. The request's own timers (lifetime, idle, takeover) start at claim time.
5. The workload, if any, starts after the claim, never before.

**Why this is not a hole.**

* *Nothing tenant-specific is baked in before the claim.* The class spec is the operator's, cloned at
  configuration time. A request can only select a class by matching it.
* *Nothing a previous party did survives.* There is no previous party: a member is claimed once and a
  claimed Computer is destroyed, never returned to the pool. The pristine check exists to turn "something
  touched it anyway" (a bug, a stray process) into a destroyed member instead of a leak.
* *Isolation of claimed Computers is the existing isolation.* A claimed Computer is an ordinary Computer;
  other tenants get 404 for its id; tokens are minted per claimed Computer and bind to it (tests:
  `another_tenant_cannot_reach_a_claimed_computer_or_a_members_internal_name`, `pool_e2e.rs`).
* *Audit is per Computer and starts at the claim.* The chain's context is the public id; the internal
  name appears in no chain (test: `a_claim_binds_a_new_id_the_claimants_tenant_and_a_fresh_audit_chain`).
  An audit outage at claim time leaves the member in the pool, unclaimed and unused.
* *Races.* 24 concurrent claims on 6 members hand each member out exactly once; the rest fall back to a
  cold create (test: `concurrent_claims_never_hand_one_desktop_to_two_tenants`).
* *Limits.* Live Computers + ready + creating + claiming + dying + cold creates in flight never exceed
  `max_total`, all decided under one lock; when the limit is reached and a member is idle, a cold create
  evicts one instead of failing (tests: the `max_total` ones, and a mutation run).
* *Crash.* A member is a Computer to the backend's own state files, so crash recovery (`reap_stale`)
  reaps it. Dropping the manager or `close_all` stops the worker and destroys every member.

The pool code was attacked with 15 hand-made mutations of the claim logic (no expiry check, no claim
check, internal name as public id, wrong tenant, refill ignoring `max_total`, no eviction, audit under the
internal name, class timers instead of the request's, ...): all 15 are caught by a test. Two initially
survived and led to the two tests added in the last round of that work.

## What still bounds the cold floor

In the final tables, with the load as it was:

| tier | floor | what it is |
|---|---|---|
| process | **Xvfb start, about 53 ms** here | bare Xvfb with GLX off needs 53 ms to answer its first setup request (11 ms of which is the socket appearing); the fonts are not it (`-fp built-ins` measured: no change, 52.3 vs 53.2 ms). On a quiet machine it is less, not zero |
| container | **runtime, about 70 to 100 ms**, plus **Xvfb inside it, 55 ms** | one `runc run --detach` (namespaces, cgroup, mounts, the `computer-init` exec) and then the same Xvfb start |
| both | **audit open, 30 to 40 ms** under this I/O load | an fsynced, anchored first record; overlapped with the above but not removable |
| container | destroy 180 ms | not on the create path, but a pool refill is a create and an eviction a destroy |

What would lower the floor, in order of size: a snapshot or CRIU of a started container (not attempted),
a cheaper audit open (the audit component), a smaller X server. The pool removes the first two from the
caller's view; it does not make them smaller.

## Pool operator knobs and sizing

| knob | where | default | meaning |
|---|---|---|---|
| `warm_pool.size` | gateway config | absent (no pool) | desktops kept ready, 1 to `max_computers`; the pool counts against `max_computers`, so a pool of 4 leaves 28 for tenants at the default of 32 |
| `warm_pool.max_idle_secs` | gateway config | 600 | a member idle longer is destroyed and replaced, not handed out (1 to 86 400) |
| class | the gateway's default create spec (default size, configured `landlock`) | | only a create that uses the default size and spec is served from the pool; a request with another width or height creates cold. There is exactly one class in the gateway |
| `PoolConfig::class(spec, size)` | library | | any number of classes; `manual()` for tests |
| `pool_stats()` | library | | `ready`, `creating`, `claiming`, `dying`, `claimed`, `cold_fallbacks`, `expired`, `poisoned`, `evicted`, `refill_failures`, `last_error` |

Sizing. The refill makes one member at a time (so it does not compete with the foreground for CPU) at the
cold-create rate of the tier: roughly 6 to 9 members a second at best on this machine in the process tier,
about 4 to 6 in the container tier (1 / 0.115 s and 1 / 0.18 s, load permitting). So:

* `size` should cover the **burst** you expect between refills: peak creates in a window of a few seconds.
  A pool of 2 served 50 sequential claims here with the refill always finished before the next claim.
* A member costs what an idle Computer costs: a fresh Xvfb was **12 to 14 MiB resident** (640x480 and 1024x768)
  (one that had served clients was 59 MiB); the container's init and the runtime's shim were not
  measured. Multiply by `size` and by the number of classes.
* An unused pool recycles itself every `max_idle_secs`: one create per member per interval, which is why
  the default is ten minutes and not ten seconds.
* Watch `cold_fallbacks` (pool empty when asked: raise `size`), `poisoned` (members failing their check:
  investigate, it should be 0), `refill_failures` and `last_error` (the backend cannot make members;
  creation backs off for a second between attempts).

## The regression guards

Generous on purpose: they exist to catch an accident (a sleep put back, an fsync per file, a second
runtime process, a pool that stopped working), not drift. All are ordinary `cargo test` tests; the
ceilings can be overridden with the variable named.

| test | ceiling | a quiet machine / these runs | override |
|---|---|---|---|
| `computer-oci/tests/create_latency.rs` `cold_create_has_not_regressed_badly` (median of create + first frame, 12 runs) | 1500 ms | 125 to 270 ms | `COMPUTER_CREATE_MAX_MS` |
| `computer-session/tests/create_latency.rs` `cold_create_has_not_regressed_badly` (process tier) | 1500 ms | 80 to 140 ms | same |
| `computer-session/tests/create_latency.rs` `a_warm_claim_has_not_regressed_badly` (no audit) | 250 ms | 2 to 3 ms | `COMPUTER_WARM_MAX_MS` |
| `computer-oci/tests/pool.rs` `a_warm_container_claim_has_not_regressed_badly` | 250 ms | 2 to 3 ms | `COMPUTER_WARM_MAX_MS` |
| `computer-gateway/tests/create_latency.rs` `warm_create_to_first_frame_has_not_regressed_badly` | cold and warm create → first frame < 2500 ms each; warm POST < cold POST **and** < 500 ms | release: cold 102 / warm 39 ms first frame, POST 75 / 10 ms. Debug first frame is about 230 ms for both (the RFB path dominates), so the POST is the check | |

`COMPUTER_CREATE_RUNS` sets the run count. Each guard prints its own table (median / p90 / max and the
load) with `--nocapture`.

## The micro-VM tier

Booting a kernel dominates a micro-VM create, and the cold path is unchanged (nothing here measured
it: no guest has been booted). The fast path is a **snapshot restore** with a **re-key**; the design, the
protocol, the files and what was checked against what are in [microvm.md](microvm.md#snapshot-restore-the-fast-path-and-the-pool-of-this-tier).
In short: a template is a parked, snapshotted guest; a restore loads it into a fresh Firecracker, resumes
it, and gives it its own session key through a one-shot exchange (accepted once, only before any workload,
the old key refused); a pool of micro-VMs is made of restored members only, never of idle booted guests.

* **Verified:** the request shapes against the real Firecracker v1.17.0 binary up to its snapshot reader
  (23 probes, the driver's own restore request, and the fact that a failed load ends the process); the
  re-key by raw clients against the real agent (9 tests, 10 mutations: 9 caught, 1 redundant by design);
  the template / restore / pool paths against the strict fake with the real agent and Xvfb (12 tests).
* **NOT measured, NOT run:** restore time, a real guest restoring, the guest kernel's behaviour after
  resume (RNG reseed, clock), pause and resume of a running guest on the real server. The gated test
  that measures restore time on a KVM host is written (`tests/real_vmm.rs`) and has not run.

## Not done

* A pool for the micro-VM tier has never held a real guest.
* The cold floor of the container tier is the runtime and Xvfb; CRIU or a container snapshot was not tried.
* The audit's durable open (30 to 40 ms under this I/O load) is the floor of every warm claim; reducing
  it is for the audit component.
* The before/after numbers are from a shared, loaded machine; the process-tier improvement and the GLX
  measurement are solid, the container-tier one is a fifth at best and is described as such.
