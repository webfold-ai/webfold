# Operating the Computer gateway

## Running

```sh
cargo build --release -p computer-gateway        # builds computer-gateway and computer-probe
computer-gateway --config /etc/computer-gateway.json
computer-gateway --print-default-config          # a starting point
```

Needs, on the host: `Xvfb` (default `/usr/bin/Xvfb`), a writable `session_dir` on a filesystem with
unix-socket and `0700` support, and for confinement a kernel with Landlock (Linux 5.13+, enabled at
boot; ABI 6, Linux 6.12+, for the whole policy), seccomp (any current kernel) and, for resource limits, a
delegated cgroup (see "cgroup delegation"). What the host really gave is in the Computer's `enforcement`
status; nothing is assumed. The gateway should run as an unprivileged user (a root gateway works, but root
workloads keep their capabilities and `RLIMIT_NPROC` does not bind them). It listens on loopback by default; put the platform proxy in front.

**The proxy contract.** The gateway trusts the tenant header and `X-Forwarded-For` **only** from the
addresses in `trusted_proxies`. The proxy must authenticate the user, set the tenant header
(overwriting any client value), append the client address to `X-Forwarded-For`, terminate TLS, pass
WebSocket upgrades unchanged (including `Origin` and `Sec-WebSocket-Protocol`), and decide which
users may mint which scope of token. The gateway never authenticates a human; it authorises
capability tokens.

On start it removes sessions left by a previous gateway that died (`reap_stale`: pid and start time
must both match before anything is signalled). On `SIGINT` it stops accepting and closes every
Computer.

## Configuration (JSON; every field optional; unknown fields are rejected)

| field | default | meaning |
|---|---|---|
| `listen` | `127.0.0.1:8099` | bind address |
| `session_dir` | `/var/lib/computer-gateway/sessions` | per-Computer directories (created `0700`; refused if group/other accessible or not owned by the gateway user) |
| `xvfb` | `/usr/bin/Xvfb` | Xvfb binary |
| `trusted_proxies` | loopback | peers whose tenant header and `X-Forwarded-For` are believed (must not be empty) |
| `tenant_header` | `x-ptyktos-tenant` | header the proxy sets |
| `allowed_origins` | `[]` | exact origins allowed to open a stream; empty means no browser can; no wildcards |
| `allow_missing_origin` | `false` | accept a stream upgrade with no Origin (non-browser clients) |
| `max_body_bytes` | 16384 | request body limit (max 1 MiB) |
| `max_ws_frame_bytes` / `max_ws_message_bytes` | 65536 / 262144 | WebSocket limits |
| `max_streams_per_computer` / `_per_tenant` / `_total` | 4 / 8 / 128 | concurrent streams |
| `max_connections` / `max_connections_per_ip` | 1024 / 64 | TCP connections |
| `rate_requests` | 30/s burst 60 | per client address, ordinary requests |
| `rate_upgrades` | 2/s burst 10 | per client address, stream upgrade attempts |
| `rate_input` | 600/s burst 300 | per stream, key and pointer events (excess dropped) |
| `header_read_timeout_ms` | 10000 | slowloris guard |
| `body_read_timeout_ms` | 5000 | body must arrive within this |
| `stream_idle_timeout_ms` | 60000 | a stream silent for this long (pongs count) is closed |
| `ping_interval_ms` | 15000 | WebSocket ping |
| `reauth_interval_ms` | 1000 | how often an open stream re-checks its token and the Computer (max 5000) |
| `max_token_ttl_secs` | 3600 | longest token lifetime; requests are clamped |
| `max_computers`, `max_computers_per_tenant` | 32, 4 | admission |
| `landlock` | `best_effort` | `off`, `best_effort`, `required` (refuse to start a workload without full enforcement) |
| `backend` | `process` | isolation tier: `process`, `container` or `microvm` (sections below). The status says which one a Computer got: `isolation.tier` (`process`, `container`, `microvm`, `microvm-unjailed`) and `isolation.shared_kernel` |
| `hardening` | see below | seccomp and cgroup policy of the process tier |
| `container` | absent | required when `backend` is `container` |
| `microvm` | absent | required when `backend` is `microvm` |
| `max_fps` | 30 | update ceiling per stream |
| `audit` | absent | durable, anchored audit (below). Absent: the audit is in memory and a restart loses it |
| `warm_pool` | absent | ready, unclaimed desktops: `{"size": N, "max_idle_secs": 600}` (size 1 to `max_computers`, idle 1 to 86400). Served only to creates that use the default size and spec. See [latency-create.md](latency-create.md#pool-operator-knobs-and-sizing) |
| `workloads` | `{}` | named presets: `{"name": {"program": "/abs/path", "args": [], "env": {}}}`; the only programs an API caller can start |

### Backends

```jsonc
{ "backend": "process" }                       // default: Xvfb under Landlock, seccomp, cgroups (shared kernel)

{ "backend": "container",                      // one OCI container per Computer; root + runc; see oci.md
  "container": {
    "base_dir": "/var/lib/computer-gateway/containers",   // 0700, one gateway per directory
    "rootfs": { "bundle": { "path": "/var/lib/images/desktop", "digest": "sha256:..." } },
    // development: { "host_closure": { "binaries": [{"host":"/usr/bin/Xvfb","dest":"/usr/bin/Xvfb"}, ...], "trees": [...] } }
    "memory_mb": 1024, "pids": 256, "cpu_millis": 2000, "tmpfs_mb": 64,
    "scratch": "tmpfs", "require_cgroup_limits": true,
    "runtime": "/usr/bin/runc", "runtime_kind": "runc", "exec_wrapper": [], "allow_wx": false, "allow_memfd": false } }

{ "backend": "microvm",                        // one Firecracker / Cloud Hypervisor VM per Computer; see microvm.md
  "microvm": {
    "base_dir": "/var/lib/computer-gateway/vms",
    "vmm": "firecracker", "vmm_binary": "/usr/bin/firecracker",
    "kernel": "/var/lib/vm/vmlinux", "rootfs": "/var/lib/vm/rootfs.ext4",
    "jail": { "jailer": { "jailer": "/usr/bin/jailer", "exec_file": "/usr/bin/firecracker",
                          "chroot_base": "/srv/jailer", "uid": 65500, "gid": 65500 } },   // or "unjailed" (development; status says so)
    "vcpus": 2, "mem_mib": 2048 } }
```

Unknown fields are rejected; a missing section for the chosen backend is a start-up error, as are an unreachable runtime,
a rootfs that cannot be built, or a jailer without root: the gateway does not fall back to a weaker tier. Not exposed
through the config: the container egress allow-list (every container starts deny-all) and micro-VM tap networking
(micro-VMs have no network device). The gateway code is identical over the three; `computer-gateway/tests/binary_backends.rs`
starts the real binary over `process` and `container` (create, watch, take over, hand back, audit, delete, verify the sealed
record) and `tests/backends.rs` runs the micro-VM tier against the strict fake VMM. A real Firecracker was not run here.

### Hardening (process tier)

| `hardening.` field | default | meaning |
|---|---|---|
| `seccomp` | `best_effort` | `off`, `best_effort`, `required` |
| `seccomp_profile` | `desktop` | `desktop` (allows W+X mappings and `memfd_create`) or `strict` |
| `cgroup` | `best_effort` | `off`, `best_effort`, `required` |
| `cgroup_root` | absent | a delegated, process-free cgroup v2 directory to place Computers under |
| `cgroup_memory_mb` / `cgroup_pids` / `cgroup_cpu_percent` | 4096 / 2048 / none | per-Computer ceilings; `0` means no limit |

`landlock` (above) is the third control. A control set to `required` that the host cannot enforce makes
`POST /v1/computers` answer **503** `{"error":"hardening_unavailable","gaps":[{"control":"seccomp","code":"seccomp_unavailable"}]}`
before any process is started; `best_effort` starts the Computer and the status says what is missing:
`enforcement.{landlock,seccomp,cgroup}.state` (`enforced`, `partial`, `unavailable`, `off`, `not_reported`),
`enforcement.not_enforced[]` with stable codes, `enforcement.degraded`, and the kernel facts. A backend that does not
report (the container tier applies its own controls) says `not_reported`, never `enforced`. `/metrics` carries
the `computer_hardening_*` counters (`computer_hardening_computers_total`, `…_refused_total`, `…_degraded_total`).

### The `audit` section

```json
"audit": {
  "dir": "/var/lib/computer-gateway/audit",        // append-only logs, one directory per Computer (0700)
  "anchor_dir": "/mnt/anchors",                     // signed anchors: ANOTHER trust domain (other volume/host)
  "key_file": "/etc/computer-gateway/anchor.key",   // Ed25519 signing key, 0600, outside both directories
  "anchor_every_events": 64, "anchor_interval_secs": 30, "anchor_on_transition": true,
  "fail_grace_secs": 60,                            // close a Computer whose audit has been failing this long
  "on_tamper": "refuse",                            // or "quarantine"
  "ship": { "audit_url": "http://127.0.0.1:9000/audit", "anchor_url": "http://127.0.0.1:9000/anchors",
            "bearer_file": "…", "webhook_secret_file": "…", "include_tenant": true }   // optional, http:// only
}
```

Create the key with `computer-audit keygen /etc/computer-gateway/anchor.key` (it prints the public key; publish
that, keep the file). The gateway logs the public key at start (`verify_with`). All fields besides the three paths
are optional; unknown fields, nested directories and a key inside either directory are refused at start.

Per-Computer defaults (in `ComputerSpec`, overridable in the create body within bounds): 1280x800,
`max_lifetime` 4 h (at most 24 h), `idle_timeout` 30 min, takeover idle timeout 5 min, longest
takeover 30 min, workload limits: 1 h CPU, 4 GiB address space, 1024 files, 512 processes, 1 GiB per file.

## Hardening policy (process tier)

Three controls, each with the same three modes:

| mode | meaning |
|---|---|
| `off` | not applied; listed in `not_enforced` as `disabled_by_policy` (a choice, not degradation) |
| `best_effort` | apply what the host offers; everything else is listed in `not_enforced`, logged at `warn`, and counted. **Never silently claims isolation** |
| `required` | the **whole** control must be enforceable, otherwise the Computer is refused before any process, session directory, socket or cgroup exists: `BackendError::HardeningRefused(HardeningRefusal)` (`ManagerError::HardeningRefused` through the manager), listing every gap with its code |

| control | where it is set | default | `required` means |
|---|---|---|---|
| Landlock | gateway config `landlock`; library `Hardening.landlock` | `best_effort` | kernel ABI >= 6 (filesystem rights incl. `refer`, `truncate`, `ioctl_dev`, and the signal scope) **and** a trial `restrict_self` succeeds for this process now |
| seccomp | library `Hardening.seccomp = SeccompPolicy { mode, profile }` | `best_effort`, profile `desktop` | this process can install a filter and the architecture has a syscall table (x86_64, aarch64) |
| cgroup | library `Hardening.cgroup = CgroupPolicy { mode, limits }`; `LocalConfig.cgroup_host.root` | `best_effort`, memory 4 GiB, pids 2048, no cpu limit | every requested limit is applied and reads back from the kernel |

Notes:

* `Required` for Landlock means ABI 6. A Debian 12 kernel (ABI 3) or Ubuntu 24.04 (ABI 4) is refused with the list
  of missing rights; run those hosts at `best_effort` and read the status, or upgrade. An ABI floor lower than
  the whole policy is not built.
* Newer ABIs (7, 8, 9) are capped at ABI 6: rights the policy was not written for are never requested (ABI 9's
  `resolve_unix` would stop the workload from connecting to the X socket).
* seccomp profile `desktop` allows write+execute mappings and `memfd_create` (JIT, Mesa, GTK and Chromium need
  them); `strict` is the `hosting-core` baseline unchanged. Both are default-allow: see "Denylist".
* The gateway's JSON config exposes `landlock` and the `hardening` section (seccomp, seccomp profile, cgroup mode,
  root and limits).
* `LocalConfig.probe` takes a `KernelProbe`. The default reads the real kernel; `FixedProbe` scripts a kernel
  (for example `FixedProbe::landlock_abi(3)` builds the policy a 6.2 kernel would get, and the host's kernel then
  enforces exactly that subset). That is how every ABI is exercised without owning every kernel.

### What the status says

`Status.enforcement` (and `enforcement.to_json()`):

```json
{
  "landlock": { "mode": "best_effort", "state": "partial",
                "enforced": ["abi=5", "handles:execute", "handles:truncate", "..."],
                "not_enforced": [ { "control": "landlock.scope_signal", "code": "landlock_abi_too_old",
                                    "detail": "needs Landlock ABI 6; the kernel has ABI 5: the workload can signal processes outside its domain (Xvfb, the gateway)" } ] },
  "seccomp": { "mode": "best_effort", "state": "enforced",
               "enforced": ["profile=desktop", "denied_syscalls=67", "action=errno", "x32_syscalls=denied", "allows=wx_mappings,memfd_create"],
               "not_enforced": [] },
  "cgroup":  { "mode": "best_effort", "state": "enforced",
               "enforced": ["layout=v1", "memory.limit_in_bytes=4294967296", "pids.max=2048"], "not_enforced": [] },
  "not_enforced": [ "... every entry above, in one list ..." ],
  "degraded": true,
  "kernel": { "landlock": "available (ABI 5)", "landlock_abi": 5, "lsm": ["lockdown","capability","landlock"], "lsm_unreadable": null,
              "seccomp_installable": true, "self_seccomp_mode": 0, "cgroup_layout": "v1" }
}
```

`state` is `enforced`, `partial` (some of the control, listed), `unavailable` (none of it), `off`, or
`not_reported` (a backend that does not report; never a claim). `degraded` is true when something the operator
wanted is not in force. `enforced` lists only what was applied and, for cgroups, read back from the kernel.

Stable codes: `disabled_by_policy`, `landlock_not_built`, `landlock_disabled_at_boot`, `landlock_blocked`,
`landlock_probe_error`, `landlock_abi_too_old`, `landlock_restrict_failed`, `landlock_partially_enforced`,
`seccomp_unavailable`, `seccomp_arch_unsupported`, `seccomp_build_failed`, `cgroup_unavailable`,
`cgroup_not_delegated`, `cgroup_controller_missing`, `cgroup_write_failed`.

The older `hardening.landlock` block is unchanged in shape: `enforced {abi, fully}` where `abi` is the kernel's and
`fully` means no gap, or `unavailable {reason}` with the same sentence as the new detail.

**Metric and log.** `computer_session::render_hardening_metrics()` returns Prometheus text:
`computer_hardening_computers_total{control,state}`, `computer_hardening_degraded_total`,
`computer_hardening_refused_total{control}` (process-wide counters). Every created Computer logs one
`computer_session::hardening` event with `degraded=true|false` and `enforcement="landlock=… seccomp=… cgroup=…
not_enforced=landlock.truncate:landlock_abi_too_old,…"` (`warn` when degraded, `info` otherwise); a refusal logs a
`warn` with the codes. Alert on `computer_hardening_degraded_total` rising or a non-`enforced` state on a
production host.

### Gateway wiring

Done: `hardening.*` in the config builds the `Hardening` of each Computer, `enforcement` is in the status JSON,
the hardening counters are appended to `/metrics`, and a refusal is HTTP 503 `hardening_unavailable` (see the
Backends and Hardening sections above).

### cgroup delegation

The module creates `computer-<id>` and writes `memory.max`, `pids.max`, `cpu.max` (v2) or
`memory.limit_in_bytes`, `pids.max`, `cpu.cfs_quota_us` (v1). The kernel decides whether the gateway may.

* **cgroup v1 or hybrid** (the sandbox this was built in): the gateway's own cgroup in each hierarchy is the
  parent; v1 has no "no internal processes" rule, so nothing else is needed beyond write access to those
  directories (root, or a `chown`ed subtree).
* **cgroup v2**: the parent must be a cgroup that contains **no processes** and has the controllers enabled (the
  module writes `+memory +pids +cpu` into its `cgroup.subtree_control`, and `EBUSY` means the parent has
  processes). With systemd, run the gateway in a unit that is not the parent of the Computers, for example a
  slice `computers.slice` with `Delegate=yes` and `LocalConfig.cgroup_host.root = /sys/fs/cgroup/computers.slice`,
  and let the unit's own cgroup be a sibling. The status reports `cgroup_not_delegated` with the errno when this
  is wrong, and `cgroup_controller_missing` when the controller is not offered (`cat cgroup.controllers`).
* A hybrid host prefers v2 only when the v2 parent offers every limit that was asked for; otherwise v1.
* `destroy`, the wedge terminator and `reap_stale` kill every member (on v2 with `cgroup.kill`), so a
  `setsid` escapee no longer survives the Computer.
* With cgroups the OOM killer acts inside the Computer; the gateway's own memory is not touched (v2 also sets
  `memory.oom.group=1` and `memory.swap.max=0`).

### Denylist

The seccomp filter is default-allow with `EPERM` for the listed syscalls. This is the `hosting-core` decision
for arbitrary workloads (an allowlist not captured against the real binary becomes an outage or an "unconfined"
override), kept here because a Computer runs whatever its user or agent installs. The deny list is **one
source of truth**: `crates/computer-session/src/seccomp_baseline.rs` is a verbatim copy of
`hosting-runtime/crates/hosting-core/src/hardening/seccomp.rs` (commit `e883f824…`, SHA-256 pinned in
`seccomp.rs`); the tests fail if the copy is edited or, when `HOSTING_CORE_SECCOMP_RS` (default
`/home/user/hosting-runtime/…`) exists, differs from it. To take an upstream change: copy the file, run
`cargo test -p computer-session`, update `BASELINE_SHA256` and the commit in the module doc. The local additions
(`pidfd_getfd`, `process_madvise`, `personality` with a non-default persona) are in `LOCAL_EXTRA` and are
candidates to move upstream. Syscall numbers are cross-checked against `seccompiler`'s own table in a test.

A workload can still use any syscall not listed, create files with `memfd_create` and execute them in the
`desktop` profile, and, as root, keep its capabilities. 32-bit x86 binaries do not run (their entry is killed).

### What was verified, and against what

Host: Linux 6.18.44 x86_64 (a Firecracker VM), root, Landlock ABI 7, LSM list
`lockdown,capability,landlock,selinux,bpf` (securityfs not mounted by default; mounted in a private namespace to
read it), cgroup **v1 + a v2 hierarchy that offers only `hugetlb`**, seccomp filters available, `int 0x80` works.

| claim | evidence |
|---|---|
| ABI 1-7: each ABI enforces exactly its rights, and the report lists exactly the rest | **real kernel** (ABI 7) enforcing rulesets limited to each ABI; behaviours observed: cross-directory `link` (denied only below ABI 2), foreign `truncate(2)` (allowed below 3), `ioctl` on a device (EACCES from 5, ENOTTY below), signalling Xvfb (denied from 6). ABIs 8 and 9 are capped to 6 and not testable on this kernel |
| a kernel whose ABI really is 1-5: its own syscall handling | **not verifiable here**; only the policy built for it is. A real old kernel could differ in how it rejects an oversized `ruleset_attr` and the like (the `landlock` crate handles that; not exercised) |
| `landlock_*` returning ENOSYS / EPERM / EOPNOTSUPP; `restrict_self` or `add_rule` refused | **real**: a seccomp filter applied in a re-executed child makes the real syscall fail |
| 16 stacked domains | **real** `E2BIG` |
| a gateway that is itself under Landlock | **real**: the Computer's domain stacks on the outer one and the intersection is observed |
| a gateway that may not install seccomp filters | **real** (`seccomp(2)` returning EPERM in the child) |
| Landlock disabled at boot / `lsm=` without landlock | the **errno** is real (EOPNOTSUPP, above); the **boot parameter** could not be produced (it needs a kernel boot) and the LSM-list wording is **scripted** (`FixedProbe`). The real list was read through securityfs and parsed |
| kernel ABI other than the host's (1-5 as the "kernel", `required` refusals) | **scripted** `FixedProbe`; the refusal code path is real code |
| restricted-self combined with `required` | real (E2BIG child, confined-parent child) |
| seccomp deny list | **real**: 64 denied syscalls answered by the real kernel in a child; BPF programs additionally evaluated by an in-test interpreter for argument rules (clone flags, socket families with register garbage, W+X, personality), 32-bit and x32 |
| cgroup v1 limits, placement, kill, reap | **real** (fork bomb, memory hog, cpu quota, escapee, stale reaping) |
| cgroup v2 limits | **scripted** kernel only (unit tests in `cgroup.rs`); no v2 memory/pids/cpu controller exists on this host |
| aarch64 | the syscall table is generated from the same source as x86_64 and cross-checked against `seccompiler`'s on the build architecture only; not compiled or run on aarch64 here |

Test counts (this host): 65 unit tests (50 new: fake probes, fake cgroup filesystem, BPF interpreter), 15 + 2 helper
tests in `landlock_ladder` (10 real-kernel, 5 scripted-kernel), 8 + 2 helpers in `seccomp_real` (7 against the real kernel, 1 list-membership guard),
7 in `cgroup_real` (all real kernel, v1). Mutation checks: 28 deliberate breakages of the enforcement (ignoring the
ABI, `required` not refusing, `best_effort` claiming enforcement, the trial always passing, seccomp never
installed, a rule dropped, 64-bit argument compare, the x32 guard removed, no cgroup placement, `pids.max` not
written, members not killed, report hiding gaps, metrics not recorded, the refusal untyped, ...) were each caught
by at least one test.

## Metrics (`GET /metrics`, trusted peers only)

Counters (`computer_gateway_*_total`): `requests`, `rate_limited`, `unauthorized`, `untrusted_peer`,
`not_found`, `computers_created`, `computers_destroyed`, `takeovers`, `handbacks`, `streams_opened`,
`streams_rejected_origin`, `streams_rejected_auth`, `streams_rejected_limit`,
`streams_closed_revoked`, `streams_closed_idle`, `input_rate_dropped`, `ws_protocol_violations`,
`tokens_revoked`, `token_revocations_repeated`, `streams_closed_pushed`, `agent_resumes`, `agent_guards`.
Gauges: `computers_live`, `streams_open`, and (summed over live Computers) `human_input_accepted`,
`human_input_refused`, `view_input_dropped`, `agent_actions_accepted`, `agent_actions_refused`.
No label carries a token, tenant text or address. A rising `unauthorized` or `rate_limited` is
probing; a rising `streams_closed_revoked` is normal expiry; `human_input_refused` growing while a
human is "stuck" means they never took over, or lost control.

## Runbook

* **A Computer is misbehaving**: `POST …/suspend` with an operator token freezes all input (nobody can
  inject); `POST …/revoke` removes a human holder; `DELETE /v1/computers/{id}` kills it.
* **A token leaked**: `DELETE /v1/computers/{id}/tokens/{token_id}` with an operator token (idempotent; open
  streams of that token close at once; if it was the holder's, control goes back to the agent's resync).
  `GET …/tokens` lists ids to find it; `POST …/tokens/revoke-all` clears the table except the caller (add
  `{"include_self": true}` to end your own access too). If the *operator* token leaked, revoke-all with another
  operator token or delete the Computer. Tokens also expire within `max_token_ttl_secs`.
* **Read the audit trail**: `GET …/audit` (operator) for a quick look. To *check* it, use the files:
  `computer-audit verify <audit_dir>/<id>/audit.log <anchor_dir>/<id>/anchors.log --pubkey <public key> --require-sealed`.
  Exit codes are in [audit.md](audit.md); anything but 0 for a closed Computer is an incident. Run it from a host
  that holds neither the log nor the signing key, and add `--witness FILE` so a consistent rollback of the
  anchors is caught too.
* **The gateway refuses to start: "audit record(s) are suspected tampered with"**: a record is shorter than, or
  contradicts, its anchors. Nothing was appended to it. Run `computer-audit verify` on the named records for the
  evidence, preserve the files, investigate; remove `<log>.quarantined` only when done. `"on_tamper": "quarantine"`
  starts the gateway anyway and leaves those records untouched.
* **`audit_unavailable` on create, or a Computer closing with that reason**: the audit directory, the anchor
  directory or the key is unwritable/unreadable, or the disk is full. The status endpoint's `audit.degraded` shows
  the last error while it lasts. Fix the cause; new Computers start working at once.
* **After a crash**: nothing to do. Start the gateway; open records are sealed (`recovered_after_restart`) after
  being checked against their anchors. `<log>.repair-report` files record any torn final record that was removed.
* **Landlock reported `unavailable` or `partial`**: the workload runs without (all of) its filesystem and
  signal confinement. `enforcement.landlock.not_enforced[].code` says why: `landlock_not_built` (ENOSYS: no
  Landlock in the kernel, or a seccomp filter on the gateway hides it), `landlock_disabled_at_boot` (EOPNOTSUPP:
  add `landlock` to `lsm=` / `CONFIG_LSM`; `cat /sys/kernel/security/lsm`, mounting securityfs if absent),
  `landlock_blocked` (EPERM: a container or service seccomp profile forbids `landlock_*`; allow the three
  calls), `landlock_restrict_failed` (the gateway cannot restrict itself further: 16 nested domains, or a
  refusal), `landlock_abi_too_old` (one entry per right the kernel's ABI lacks). Use `required` to refuse
  instead.
* **seccomp reported `unavailable`**: the gateway may not install filters (a parent profile denies
  `seccomp(2)`). `required` refuses.
* **cgroup reported `unavailable` or `partial`**: see "cgroup delegation".
* **Stale files after a crash**: restart the gateway (`reap_stale`), or remove `session_dir/<id>` after
  killing the pids in its `pids` file. X sockets are `/tmp/.X11-unix/X<n>`, lock files `/tmp/.X<n>-lock`.
* **Display numbers** are drawn from 1000-59000 (client libraries overflow above 59535).

## Sizing (measured; details and method in [latency-pixels.md](latency-pixels.md))

Release build, 4 vCPU shared sandbox VM that was running other builds (load average 5 to 9 throughout; an
idle machine is faster), loopback WebSocket, 640x480, 200 samples, ZRLE.

| measurement | before | now |
|---|---|---|
| key at the human's WebSocket (40-90 ms apart, a person typing) → viewer's pixels, median / p99 | 21.0 / 36.5 ms | 2.3 / 6.8 ms |
| same, keys faster than the 30/s frame cap (0-4 ms apart) | 31.6 / 35.4 ms | 29.9 / 35.0 ms (the cap, by design) |
| X client draws 16x16 → viewer's pixels, median / p99 | 18.6 / 33.8 ms | 0.54 / 24.8 ms (p90 1.6) |
| X client draws 300x200 → viewer's pixels, median / p99 | 19.5 / 36.9 ms | 1.5 / 6.7 ms |
| agent key (XTEST) → viewer's pixels, median / p99 | 20.5 / 35.0 ms | 2.0 / 11.3 ms |
| one idle viewer with a request pending (CPU) | about 10 ms per second | under 3 ms per second |
| one pointer event through the gate (parse, rate limit, takeover check, XTEST) | not measured | about 8 to 12 µs |
| full-frame 640x480 back to back, Raw, solid / noise | 223 / 219 frames/s (4.99 / 5.01 ms CPU per frame) | 210 / 146 frames/s (3.8 / 4.6 ms) |
| full-frame 640x480 back to back, ZRLE, solid | 243 frames/s (3.6 ms) | 557 frames/s (1.5 ms) |
| full-frame 640x480 back to back, ZRLE, noise | 58 frames/s (17.2 ms) | 154 frames/s (4.9 ms; sent Raw once the link has proved fast) |
| token revoked → open stream closed | pushed on revoke (HTTP); timer path 0.94 s at the default 1 s interval | unchanged |
| token expiry → stream closed | 55 ms after expiry | unchanged |
| 5000 pointer events flooded at one stream | 54 injected, 4946 dropped, stream stayed up | unchanged |

### Create latency and the warm pool (measured; method and caveats in [latency-create.md](latency-create.md))

Release, 4 vCPU shared VM at load 7 to 10, n = 50, median ms:

| measurement | median | p90 | note |
|---|---|---|---|
| cold create → first frame, container (runc) | 182 | 244 | was 164 before the work (median of three rounds); the container tier improved about a fifth |
| cold create → first frame, process (Xvfb) | 115 | 140 | was 141 before; Xvfb without GLX is the largest cut (106 → 53 ms to first answer) |
| warm claim, process, audit off / on | 1.1 / 46.6 | 4.0 / 62.5 | audit on is the durable first record, fsync-bound |
| warm claim, container, audit off / on | 1.3 / 56.0 | 4.8 / 90.8 | a claim builds nothing |
| gateway POST → first frame, cold / warm (release) | 102 / 39 | 120 / 45 | warm POST 10 ms, cold 75 ms |

Sizing:

| question | answer |
|---|---|
| refill rate per class | one member at a time: about 6 to 9 per second (process), 4 to 6 (container), at the cold rates above |
| `size` | cover the burst between refills (a few seconds of peak creates); a pool of 2 kept up with 50 sequential claims here |
| memory per ready member | 12 to 14 MiB for a fresh Xvfb; the container's init and runtime shim were not measured |
| `cold_fallbacks` rising | the pool is empty when asked: raise `size` |
| `poisoned` above zero | members failed their claim check (touched or dead); investigate, it should stay 0 |
| `refill_failures` and `last_error` | the backend cannot make members; creation backs off one second between attempts |
| `max_idle_secs` | an unused member is destroyed and replaced once per interval; the default of ten minutes costs one create per member per ten minutes |

The old pipeline polled the X connection every 33 ms (the frame interval) while a viewer waited, so a change
was shown after a delay that was uniform between 0 and 33 ms. Frame rates above 30 per second need
`max_fps` raised (the tables were measured at 1000). Debug-build numbers are in latency-pixels.md.

Each stream costs one X connection for frames (with DAMAGE), one tokio task pair and a 256 KiB pipe;
the Computer shares one injector connection. Memory per stream is dominated by the shadow
framebuffer (width × height × 4). These are single-run numbers on a shared VM, not a benchmark.
