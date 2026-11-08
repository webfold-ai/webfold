# The container tier (`computer-oci`)

`OciBackend` is a `computer_session::ComputerBackend` that runs each Computer as one OCI container, driven by
an OCI runtime from a bundle. It sits between the process tier (`LocalXvfbBackend`) and the micro-VM tier:
real namespaces, cgroup limits, a seccomp filter and a default-deny network, **on the host's kernel**. A kernel
bug in the shared surface is an escape; for hostile tenants use the micro-VM tier. The status endpoint says
`"tier": "container", "shared_kernel": true`, and a Computer with an egress allow-list stops claiming
`network_isolated`.

Labels, as in the README: **enforced+tested** (a test fails if it stops), **enforced-untested**,
**documented-only**. "This host" is a Firecracker guest, kernel 6.18, cgroup v1 (hybrid), runc 1.5.1, root.

## Layout

```text
 gateway (root)                               container (one per Computer)
 ┌─────────────────────────────┐             ┌───────────────────────────────────────────────────┐
 │ OciBackend                  │  runc       │ pid 1  computer-init ── Xvfb :1 (uid 65532)       │
 │  rootfs (shared, read-only) ├─create/start►   + workloads via `runc exec` (same limits)       │
 │  <base>/cmp_<id>/           │             │ / read-only · /tmp /dev/shm /scratch tmpfs noexec │
 │    state.json  bundle/      │ bind        │ /tmp/.X11-unix ◄── <base>/cmp_<id>/x11 (own dir)  │
 │    x11/ xauth/ ctl/ home?   ├─────────────► /run/xauth (ro cookie)  /run/ctl (exit status)    │
 │ EgressAttachment (optional) │ veth        │ lo only ─ or ─ eth0 10.200.x.2/30 → host .1       │
 │  nft table · veth · DNS stub├─────────────► (no caps, no_new_privs, seccomp, cgroupns)         │
 └─────────────────────────────┘             └───────────────────────────────────────────────────┘
```

* `computer-init` (this crate's `src/bin/computer-init.rs`) is PID 1: it runs Xvfb, reaps orphans (a PID 1 that
  does not reap fills `pids.max` with zombies), forwards SIGTERM, caps Xvfb's log at 8 KiB, and writes
  `exit N`/`signal N` to `/run/ctl/exit` so the host can say how the desktop ended.
* The X socket is created **inside the container** in a directory that is a bind mount of
  `<base>/cmp_<id>/x11`. The gateway connects to `<base>/cmp_<id>/x11/X1` with the cookie it generated. This
  removes the shared `/tmp/.X11-unix` (README row 29): the host's directory is never mounted, and every
  Computer uses display `:1` in its own mount namespace, so there is no display-number collision. Xvfb is
  started with `-nolisten tcp -nolisten local` (no abstract socket).
* The session directory is `0700`; `state.json` is written **first**, so whatever happens next a restarted
  gateway can find and remove everything (container, veth, nft table, cgroup, directory).
* One gateway per base directory (an exclusive `flock`); this is what lets startup treat every other Computer
  directory as stale.

## One generator, one auditor

`computer_session::oci::hardened_config` builds the baseline bundle and `computer_session::oci::weaknesses`
audits any bundle. `computer-oci::spec` only **adds** to that baseline (the id range, cgroup resources, the
mounts a desktop needs, seccomp argument filters) and then runs `weaknesses` plus the container rules. A
bundle that fails is never started (`OciError::Spec`). The syscall deny list is one constant,
`computer_session::oci::DENIED_SYSCALLS`, the seccomp policy's `DENIED_ALWAYS` set: the
auditor and the tests read the same list.

Where this differs from `hosting-core`'s baseline, deliberately: hosting-core's filter is a deny-list over
default-allow (it cannot know an arbitrary customer binary's syscalls). A Computer runs a known desktop, so
`computer-session` keeps its **allow-list** (default `EPERM`). The allow-list was extended for the container
tier from a trace of Xvfb, xkbcomp, sh and runc's own post-filter code (`bind/listen/accept`, `statfs`, the
`set*id` family Xvfb uses to "drop privileges", timers). The two profiles agree on what is denied:
`ptrace`/`process_vm_*`/`kcmp`, the mount API, modules/kexec, `bpf`/`perf_event_open`/`userfaultfd`/`io_uring`,
`unshare`/`setns`, keyring and handle syscalls, host-global state, NUMA. Argument filters add what hosting-core
has: no `clone` with a namespace flag, `clone3` answered `ENOSYS` (libc falls back to `clone`; the struct
cannot be filtered), sockets only `AF_UNIX/INET/INET6` (no netlink, packet, vsock, alg, key), no `PROT_WRITE|PROT_EXEC`
mappings, no `memfd_create` and no `execveat(AT_EMPTY_PATH)` (the fileless route around `noexec`). Each
relaxation is a named option (`SeccompOptions { allow_wx, allow_memfd }`), default off. The new mount API
(`fsopen`, `fsmount`, ...) is answered `ENOSYS`, not `EPERM`: runc 1.2+ uses it after the filter is installed
and falls back only on `ENOSYS`.

## Controls

| control | how | label |
|---|---|---|
| separate pid, mount, ipc, uts, cgroup, net, user namespaces | bundle; compared from the host by `/proc/<pid>/ns/*` | enforced+tested (`container.rs`) |
| private host uid range per Computer, host root never mapped | `id_base + slot * 65536`, size 65536 | enforced+tested; a freed range is reused |
| read-only root, noexec/nosuid/nodev tmpfs, masked `/proc` | bundle | enforced+tested (EROFS 30, EACCES 13) |
| no capabilities, `no_new_privs`, non-root | bundle | enforced+tested |
| seccomp allow-list with argument filters | bundle | enforced+tested, 37 syscall cases + the allowed set; **x86-64 only** (`SCMP_ARCH_X86_64`; aarch64 is generated but not run) |
| memory limit, swap zero, pids, cpu quota | `linux.resources` | enforced+tested (`cgroups.rs`, real kernel) |
| I/O weight | `blockIO.weight` only when the host exposes the file | **documented-only on this host** (no `blkio.weight`/`io.weight`; the code path and its absence are asserted) |
| deny-by-default egress | no interface but loopback | enforced+tested (`egress.rs`) |
| egress allow-list, DNS stub, masquerade, proxy mode | veth + nft + stub | enforced+tested against a second netns |
| reliable teardown, stale reap | `Setup` guard, `destroy`, `reap_stale` | enforced+tested (`lifecycle.rs`) |
| OOM and desktop exit as typed faults | `Instance::fault` | enforced+tested |
| per-Computer accounting | `Instance::usage` (cgroup) | enforced+tested |
| Landlock inside the container | not applied | **documented-only** - see "Landlock hook" |
| rootless operation | detected, spec generated | see "Rootful and rootless" |
| `crun` and `youki` | same bundle, same command line | **enforced-untested** (not installed here) |

## Host requirements and detection

`HostCaps::detect()` reports euid, user-namespace availability, cgroup layout (none, v1/hybrid, v2),
whether the tree is writable, which limits can be enforced (memory, swap, pids, cpu, io weight), IPv6, `nft`
and seccomp. `OciBackend::new` **fails closed** (`OciError::Host`, mapped to
`BackendError::HardeningUnavailable`) when a required control is missing: no user namespaces, no seccomp, no
writable cgroup tree, or a missing memory/swap/pids/cpu controller (`require_cgroup_limits`, default on).
There is no mode that runs a Computer without a resource boundary except switching that flag off explicitly.

On this host the cgroup is v1 with `memory`, `pids`, `cpu`, `cpuacct`, `blkio`, `devices` mounted and a
controller-less v2 mount at `/sys/fs/cgroup/unified`; `blkio.weight` is absent (the bfq files exist, the
scheduler is not bfq). The code reads v1 and v2 (`CgroupView`); v2 is covered by fake-filesystem unit tests
only (**enforced-untested** on a real v2 host).

### Rootful and rootless

Rootful (gateway is root): the numbers above. Rootless: only one id is mappable without `newuidmap`, so the
container's uid 0 is the gateway's own unprivileged uid with every capability set empty; the auditor allows
exactly that one exception ("the process runs as root") and nothing else. Limits need a delegated cgroup; with
none, `OciBackend::new` refuses unless `require_cgroup_limits` is off, and an egress allow-list is refused
(setns into the container netns needs root). Rootless: spec generation and the audit exception are
**enforced+tested**; running a rootless Computer: **refused here, by design**. An unprivileged gateway (uid 65534 under `setpriv`) is refused by default ("/sys/fs/cgroup is not writable ... no cgroup delegation"); with `require_cgroup_limits` off it still cannot start, because the audit rejects a bundle with no memory or pids limit. A rootless Computer therefore needs a delegated cgroup tree (cgroup v2 with delegation, or a v1 subtree handed to the user), which this host lacks: **never run here**, so rootless operation is documented-only beyond the refusal and the spec/audit unit tests.

## Egress

Default: `EgressPolicy::DenyAll`. The container's network namespace holds `lo` and nothing else: no veth, no
route, empty `resolv.conf`. Inside, connecting to the host's loopback service gets `ECONNREFUSED` from the
container's *own* loopback (the host's listener never answers); the host's real address, the metadata address
`169.254.169.254`, public addresses and DNS resolvers all fail at once with `ENETUNREACH` (101).

Policy types match `hosting-core`'s egress contract (JSON shape and validation rules; redefined because it is
another repository, the reserved-space table is the one place to keep in step):

```json
{"mode":"allow_list","rules":[
  {"destination":"198.51.100.0/24","ports":[443]},
  {"destination":"api.example.com","ports":[443,8443],"protocol":"tcp"}]}
{"mode":"via_proxy","proxy":"10.9.9.9:3128","allow":["api.example.com"]}
{"mode":"deny_all"}
{"mode":"open"}      // representable only so it is refused by name
```

Entries may not overlap loopback, private, link-local (the metadata address), CGNAT or reserved space, may not
be broader than a /16, no wildcards or suffix patterns (the stub would become a tunnel), IPv4 only, at most
64 entries and 16 ports each. `via_proxy` opens exactly one address:port (the proxy may be private; it
enforces `allow` itself).

With an interface the backend builds, per Computer, with a built-in rtnetlink client (no `iproute2`):

* a veth pair, **routed** (never bridged), a `/30` from a configurable pool (default `10.200.0.0/16`), the
  container end created directly in the container's netns as `eth0`, forwarding enabled on the host end only;
* an nftables table `inet tcc_<hash>` in the **host** namespace (where the workload, with no capabilities and
  a netns of its own, cannot edit it), base chains at priority -5 scoped to the veth: input drops everything
  the guest sends to the host except UDP/53 to the stub (when there are host names); forward accepts replies
  to guest-initiated flows, drops anything else toward the guest, drops IPv6 and spoofed sources, accepts
  the rule list and rejects (`admin-prohibited`) the rest; named counters feed `egress_counters()`;
* a DNS stub on the host end (`DnsStub`): exact allowed names only, everything else `NXDOMAIN`, answers in
  reserved space dropped, 50 qps limit, UDP only. Before it answers it adds the resolved addresses to an nft
  set with a 120 s timeout, so a name-based rule opens exactly as wide as the answer.

`masquerade` is off by default (the platform's routing decides how a /30 reaches the world); when on it
source-NATs the guest. The backend does not turn on the global `ip_forward`; it sets forwarding on its own
interfaces. **Operator prerequisites** for real egress (none of which this repository can do for you): the
host must route and forward the /30 pool toward the destinations, any other firewall (Docker's `FORWARD`
policy, an upstream ruleset) must not drop it (an `accept` in this table does not override another table's
`drop`), and the allowed destinations must be reachable. Tested here against a second netns standing in for
the internet (real routing, forwarding and NAT); no external network exists on this host, so "reach the real
internet" is **untested**.

Findings kept honest: two Computers' tables share a priority, so which one drops a lateral packet first is
unspecified; both drop, so it is blocked either way (asserted).

## Headless exec (`OciExecBackend`)

`OciBackend::exec_backend()` is the container tier behind `computer_exec::ExecBackend`: "run this argv with this
stdin in a sandbox and stream me what happens", with no desktop, no X server and no human. It is the same
container as a Computer, not a second isolation story: the bundle comes from the same generator and audit
(`spec::build_config_for`, which `build_config` now calls), and the id range, cgroup, session directory,
teardown, startup reap and egress attachment are the Computer path's. What differs is PID 1's job and the stdio:
`computer-init --stdio inherit -- PROGRAM ARGS...` runs the program (reaping orphans, recording `exit N` /
`signal N`), and its stdin/stdout/stderr are pipes the backend owns (`Runtime::create_piped`; the runtime's own
messages go to `--log`, never to the pipes).

| Property | How | Status |
|---|---|---|
| `computer-exec` conformance (ordering, IO and exit codes, output cap, cancellation, timeout, memory limit, no state bleed, hostile inputs, concurrency isolation, no head-of-line blocking) | `tests/exec_conformance.rs` | enforced+tested (10/10; 3 repeats) |
| unprivileged id, no capabilities, `no_new_privs`, seccomp filter active, loopback only | read from inside the exec | enforced+tested |
| request env and stdin delivered; session directory and container gone after the exec | | enforced+tested |
| allow-list egress opens exactly what it names; the rest is refused at once; veth and nft table removed | far-network fixture | enforced+tested |
| refuses `display`, `cwd`, `profile`, a limit above the ceiling, a non-absolute or whitespace-containing program | before anything starts | enforced+tested |
| memory (`memory.max`, swap 0), pids (`pids.max`), cpu seconds (`RLIMIT_CPU`), file size (`RLIMIT_FSIZE`) | cgroup + rlimits | memory enforced+tested; pids/cpu/file size **enforced-untested** (set, not tripped by a test) |
| fresh state per exec | one container per exec, destroyed at the end | enforced+tested (`no_state_bleed`) |

Order. Within a stream, bytes arrive in order. Between stdout and stderr the order is the order the backend
observed them: two pipes carry no timestamps, so writes made microseconds apart can swap. A program that needs a
visible interleaving separates its writes in time (the conformance fixture does).

Where this ran: a privileged LXC (nesting) on Proxmox 9.2 (kernel 7.0.14-pve), Debian 13, **cgroup v2**, runc
1.1.15, root. That is a different host from the one the rest of this document was written on (Firecracker guest,
cgroup v1, runc 1.5.1): the pre-existing container-tier suites (`cgroups`, `container`, `egress`, `pool`,
`lifecycle`, and the library tests) were re-run there with the same results (the one lifecycle result that is not a
pass is the rootless test, which refuses by design and counts as a failure only under `COMPUTER_OCI_REQUIRE=1`),
which closes the "cgroup v2" row of the residual gaps for those suites (`io.weight` is still untested). It is still a container sharing the host's kernel, not a VM, and webfold-ai
CI is failing, so these results come from that one run, not from CI. The microVM tier is a separate matter.

## Lifecycle

`create`: validate, take an id slot, write `state.json`, make the 0700 directories (owned by the mapped
uid), cookie, `resolv.conf`, bundle, audit, `runtime create`, build the veth and firewall against the
created-but-not-started container, `runtime start`, wait for an authenticated X connection. Any failure
removes everything built so far. `destroy` (also `Drop`): kill every process via the runtime and the cgroup,
reap `runtime exec` children, wait for the cgroup to empty, `runtime delete --force`, egress teardown, remove
the cgroup leaf and the directory, free the slot. `terminator()` kills without the instance (used by
`Computer::close` while another thread is stuck in the display).

`reap_stale` (run by `OciBackend::new`): for every `cmp_*` directory not live in this process, kill and
delete the container, remove the veth/table/cgroup named in its state file, check no mount remains under the
directory, remove it; then delete containers the runtime knows that have no directory. Only names found in
*this base directory's* state files are touched, so two gateways on one host cannot sweep each other. The
parent cgroup (`tascloud-computers`) is a stable parent and is left in place.

Faults: `Instance::fault()` returns `OomKilled { kills }` when the cgroup recorded an OOM kill and the desktop
is dead, else `DesktopExited { code }` from the status file, else `Boundary(..)`. `Computer::tick` closes the
Computer with reason `oom_killed` / `desktop_died` / `boundary_failed`. A *workload* killed for memory while
the desktop lives is not a fault: workloads run with `oom_score_adj` 500 so the hog loses to the display, and
`usage().oom_kills` counts it. Workload exit codes come back from `runtime exec` (`128 + signal`).

Accounting: `Instance::usage()` / `Computer::usage()` return memory (now, peak, limit), pids (now, limit),
CPU time, throttled periods and OOM kills, read from the Computer's own cgroup.

## Root filesystems

The root is read-only and **shared**: it is materialised once, content-addressed, and every bundle points at
it, so a Computer costs no image copy. The runtime cannot create mount points on a read-only root-owned tree
from inside a user namespace, so a rootfs must already contain `/proc /dev /dev/pts /dev/shm /tmp /scratch
/var/lib/xkb /run/xauth /run/ctl /etc/resolv.conf`; `missing_mount_points` names any that are absent and
adoption fails with that list. It must also contain `computer-init` and `Xvfb` (+ `xkbcomp` and the xkb data,
`sh`, and fonts unless `-fp built-ins`, the default).

```rust
trait RootfsSource { fn describe(&self) -> String; fn materialize(&self, cache: &Path) -> Result<Rootfs, OciError>; }
```

* `HostClosure` (development and tests): copies named binaries plus the `ldd` closure and named trees from the
  host, mirroring symlinks (`/bin -> usr/bin`) without ever writing through one; content-addressed, the
  digest is re-checked on every use, so a modified cache is refused. It runs `ldd` on what you name, which
  executes the binary's loader: only name binaries you trust.
* `BundleRootfs::new(dir, digest)` (**production**): adopt an unpacked directory. `hosting-runtime`'s
  `sandbox-oci` pulls a **digest-pinned** image, verifies the digest and unpacks the layers; hand that
  directory and the verified digest here. This crate checks ownership, that nobody else can write the top
  directory, and the mount points; it does not pull, verify signatures or re-hash a large tree, and does not
  claim to. Wiring `sandbox-oci` to `BundleRootfs` (and building the Computer image with `computer-init`) is
  the integration still to do.

## Runtimes

The contract is the OCI runtime command line and an OCI bundle: `create --bundle --pid-file`, `start`,
`state`, `kill --all`, `delete --force`, `exec --process`, `list --format json`, global `--root`. Every call
has a deadline. Verified here: **runc 1.5.1**. `crun` and `youki` implement the same interface and read the same
`config.json` (`RuntimeKind::{Crun, Youki}` select them; they are **enforced-untested**: not installed here).
There is no Docker or podman adapter, deliberately: `hosting-runtime`'s O2 rule bans a daemon dependency and
the OCI-runtime path is the contract.

## Landlock hook

Landlock inside the container is the landlock builder's work and is not applied here. `LandlockMode::Required`
is **refused** (`HardeningUnavailable`); `BestEffort` starts and reports
`LandlockStatus::Unavailable("not applied in the container tier ...")`. The hook is
`OciConfig::exec_wrapper`: a program (and arguments) inside the rootfs that every `runtime exec` workload is
started *through* (`wrapper... PROGRAM ARGS...`), so a launcher that applies a Landlock ruleset and then
`exec`s the program slots in with no change to the backend. The same wrapper idea applies to Xvfb via
`xvfb_args`. Seccomp already applies to the launcher, so it may only use allowed syscalls (`landlock_*` would
need adding to the allow-list by that builder).

## Measured numbers (this host, debug build, other builders running)

Debug build on a 4-CPU guest with four other builders compiling and testing, so read these as upper bounds.

| measurement | value |
|---|---|
| `create` (bundle, runc create + start, authenticated X connection) | min 99 ms, median ~120-130 ms, max 163 ms over 8 cycles; first Computer ~98 ms |
| `destroy` | median ~147 ms (of which `runc delete --force` is ~115 ms; cgroup removal retries); 150 ms with 150+ processes in the Computer |
| `terminator()` (kill everything, no instance needed) | ~14 ms |
| startup reap of 2 live containers + 1 half-built directory | ~0.5 s (150 ms per container) |
| idle Computer (640x480, Xvfb + init) | 5.2 MiB charged to its cgroup (peak 6 MiB), 3 pids, ~43 ms CPU to start, 2 host processes, 8.5 KB of session directory |
| shared read-only rootfs (Xvfb, xkbcomp, sh, libraries, xkb data, init, probe) | 20.9 MiB **once**, not per Computer |
| fork bomb against `pids.max=64` | 60 children, `EAGAIN`, `pids.current` peaked at 64 |
| memory hog against `memory.max=160 MiB` | killed (137) at 152 MiB, `oom_kill=1`, peak 160 MiB, desktop survived |
| CPU burner (4 threads) against a 0.25-core quota | 0.50 s of CPU in 2.00 s = 0.25 cores, throttled |
| tmpfs cap 16 MiB | `ENOSPC` after 15 MiB; two filled tmpfses cost 31 MiB of the memory limit |
| display server OOM-killed | `fault()` = `OomKilled`, `Computer` closed as `oom_killed` within a tick |

## Residual gaps

* Shared kernel (OCI-11). Seccomp narrows it; it does not remove it.
* No external network here: real-internet egress, upstream firewall interplay, `ip_forward` policy: untested.
* `io.weight`/`blkio.weight` enforcement: untested. cgroup v2 was exercised in a privileged LXC on a Proxmox
  host (see "Headless exec"), not on a bare-metal or VM host. `crun`/`youki`: untested.
* seccomp is x86-64; the aarch64 spec is generated but unrun.
* `HostDir` scratch has no disk quota; the default tmpfs scratch is bounded and ephemeral (no persistence
  story for user files).
* Landlock inside the container (hook only), the `sandbox-oci` image integration, signing/attestation of the
  Computer image.
* Same-uid workloads can still signal Xvfb and `computer-init` (all share uid 65532 inside the container); a
  workload can end its own desktop, which closes that Computer and nothing else. Separate uids for display and
  workload would need `runtime exec` with a different user and a display socket mode change.
* The DNS stub is UDP-only and answers `A` records only.
* `runc` creates the leaf in the `unified` hybrid hierarchy too; removal after `delete` is asserted for the
  v1 controllers and the leaf path in both.

## Tests

`cargo test -p computer-oci` (needs root, runc, cgroup limits, Xvfb, `nft`; an unsupported host prints
`SKIPPED <test>: <reason>` and, with `COMPUTER_OCI_REQUIRE=1`, fails instead). Unit tests: bundle, audit and
mutation of every container rule, rootfs, netlink parser, DNS stub, egress policy and ruleset, cgroup readers.
Integration: `container.rs`, `cgroups.rs`, `egress.rs`, `lifecycle.rs`, `gateway.rs` (the gateway's
view/takeover/handback/audit/delete scenario, unchanged in shape, over this backend). The gateway scenario
needs `computer-probe` built (`cargo build -p computer-gateway --bin computer-probe`; the test builds it when
missing).

## Mutation checks

Each row below was done by breaking the code (after switching off the build-time audit where the audit
would have refused the bundle first, so the **runtime** assertions are what is being tested), running the
named test, and requiring it to fail; then the change was reverted. All fifteen were caught.

| break | caught by |
|---|---|
| remove `pids.max` | `cgroups::a_fork_bomb_is_stopped_by_the_pids_limit` |
| remove `memory.max` | `cgroups::a_memory_hog_is_killed_at_the_limit_and_the_desktop_survives` |
| remove the CPU quota | `cgroups::a_cpu_burner_is_throttled_to_its_quota` |
| share the host network namespace | `egress::by_default_a_workload_can_reach_nothing` (the host loopback listener answers) |
| drop seccomp | `container::seccomp_blocks_the_escape_and_pivot_syscalls_...` |
| writable root; `/tmp` executable | `container::the_filesystem_is_read_only_noexec_and_private` |
| no user namespace | `container::every_namespace_is_a_new_one_...` |
| every Computer gets the same host uid range | `container::every_namespace_is_a_new_one_...` |
| firewall input chain accepts the guest | `egress::an_allow_list_opens_exactly_what_it_names_...` |
| firewall forward chain accepts everything | same |
| anti-spoof rule turned into an accept | `egress` unit test on the rendered ruleset |
| firewall table not removed at destroy | `egress::an_allow_list_opens_exactly_what_it_names_...` (teardown assertions) |
| `destroy` skips runtime delete and cgroup cleanup | `lifecycle::repeated_create_and_destroy_...` |
| `terminator()` does nothing | `lifecycle::the_terminator_kills_everything_...` |
| (bundle level) 24 ways to weaken `config.json` | `spec::every_container_rule_is_checked_by_breaking_it` |

The first pass of this exercise reported two breaks as "not caught"; both were a test-name filter that
matched no test, found because a run that executes zero tests is now treated as a failure of the check.
