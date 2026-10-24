# The micro-VM tier

`computer-microvm` is the tier for code that must not share a kernel with anything else. A Computer is
a micro-VM: its own kernel, its own Xvfb and workloads, **no network device** unless the operator opts
in, and one narrow, authenticated channel to the host (a vsock). The host keeps the RFB server, so the
gateway, noVNC and the takeover arbiter work unchanged.

Labels used for every control, as in [README.md](README.md): **enforced+tested**, **enforced-untested**,
**documented-only**.

> **Guests boot under QEMU TCG only.** The kernel lab (`lab/`) boots guest kernels under QEMU TCG and runs
> the ladder, seccomp, compat, cgroup and in-guest suites. On kernel 5.15.0-198 all of them pass, including
> the NIC refusal (the agent refuses, the guest powers itself off), the in-guest `hidepid` checks, clean
> shutdown and an RFB key round trip. Kernels 5.4, 5.19, 6.2 and 6.8 through 6.17 were run before the last
> fixes; 5.4 is unconfirmed on the final code. The Firecracker path with KVM has **not run**: this host has no
> `/dev/kvm`, so `tests/real_vmm.rs` and its CI workflow (`crates/computer-microvm/ci/real-vmm.yml`) remain
> **NOT RUN**. Each item below states what was run for it.

## Shape

```text
  gateway ── Computer ── MicroVmInstance (this crate)             host
                           │  FrameSource / InputSink / exec / status        one authenticated vsock
                           │  per use: its own connection, one role each      connection per use
  ─────────────────────────┼──────────────────────────────────────────────────────────────────────────
                           ▼                                                  guest (micro-VM)
              computer-guest-agent  (PID 1)  ── Xvfb (uid 1000) ── workloads (uid 1000, no_new_privs, rlimits)
```

* **`VmmDriver`** starts a guest and returns a `Vmm` handle: `FirecrackerDriver` (primary, jailer),
  `CloudHypervisorDriver` (REST), `KataDriver` (`kata-runtime` OCI CLI). One backend, any driver.
* **`MicroVmBackend`** is a `computer_session::ComputerBackend`. `computer-session`, `computer-gateway`
  and `computer-takeover` are not modified.
* **The link** is `GuestLink`: connect through the VMM's vsock proxy (`CONNECT <port>` over a unix
  socket for Firecracker and cloud-hypervisor; native `AF_VSOCK` for others), authenticate, check the
  guest's capabilities. Roles: `Control` (exec, status, shutdown), `Frames`, `Input`, `Heartbeat`.
* **The guest agent** is a 0.9 MB static musl binary (`--no-default-features`), PID 1 in the guest.

## Boot, in order

1. `MicroVmConfig::validate`: image files regular, non-empty, world-readable, not writable; extra kernel
   arguments cannot touch `root=`, `init=`, `ro`, `console=`, `panic=`, `ipv6.`, `computer.`; resources
   follow Firecracker's rules; jail refuses uid/gid 0 and a disabled seccomp; unjailed paths fit
   `sun_path`. *Enforced+tested.*
2. A 0700 state directory per Computer; a fresh 256-bit **session key**; a 4 KiB **configuration block**
   (JSON: key, screen, port, workload uid/gid, `network`, `scratch_noexec`, exit mode).
3. `build_plan`: the exact `jailer … --` command line and the chroot layout, or the direct command.
4. Stage: hard links to the shared read-only kernel and rootfs (never chowned), a per-VM `cfg.img`
   (0400, owned by the VMM's user). Staging refuses to reuse an existing directory.
5. Spawn (clean environment, own process group, bounded output capture), wait for the API socket.
6. Configure over the API in a fixed order, **read the configuration back** and refuse to start if it is
   not what was asked for, then `InstanceStart` and check the state:
   `machine-config → boot-source → drives/rootfs (ro) → drives/cfg (ro) → [network-interfaces] → vsock →
   GET /vm/config → InstanceStart → GET /`.
7. Wait (boot timeout) for the agent to answer on a `Heartbeat` connection: it must prove it holds the
   key, report the capabilities the host requires, and report the configured screen size.
8. Start the heartbeat thread; return the `Instance`.

Any failure after the VMM is spawned kills it and removes everything (the handle's `Drop`).

## The host-guest protocol

Length-prefixed (`u32be length, u8 type, body`; at most 1 MiB + 64) typed messages in `proto.rs`.
Every decoder is bounded, a message must consume its frame exactly, nothing is allocated from an
unchecked length. Authentication is a mutual HMAC-SHA-256 challenge-response on **every** connection:

```text
host → guest  Hello{version, role, nonce_h}
guest → host  HelloAck{caps, nonce_g, mac_g = HMAC(key, "guest" ‖ role ‖ nonce_h ‖ nonce_g), screen}
host → guest  Auth{mac_h = HMAC(key, "host" ‖ role ‖ nonce_g ‖ nonce_h)}
guest → host  AuthOk
```

The guest proves the key **first**; a host that gets a bad MAC hangs up without sending its own. The two
MACs differ in label and nonce order (no reflection), and bind the role. The key is delivered on the
configuration block device (`/dev/vdb`, `root:disk 0660`), never on the kernel command line, which a
workload can read. The agent also accepts only vsock peers with context id 2 (the host). A grab is at
most 1 MiB; the host splits a larger one into bands and checks each reply carries exactly the requested
rectangle and `w·h·4` bytes. Damage rectangles from the guest are clamped to the screen.

## Containment of the VMM

| control | status |
|---|---|
| Firecracker's seccomp filters on (the default; `--seccomp-level` no longer exists and is rejected by 1.17, the plan passes nothing, `--no-seccomp` is refused unless the dev flag is set) | argument form: enforced+tested against the real binary. Filter active on the API thread of the real process: enforced+tested (`Seccomp: 2`). The vCPU/VMM thread filters exist only after a start (needs KVM): **enforced-untested** |
| jailer: chroot + `pivot_root`, uid/gid drop (never 0), `--new-pid-ns`, `--resource-limit no-file/fsize`, cgroup limits (`cpu`, `memory`, `pids`), optional `--netns` | enforced+tested against the **real jailer 1.17** as root on cgroup v1: chroot contents match the plan, the VMM ran as `nobody`, the API was configured inside the chroot and read back, then everything was torn down (no process, jail directory or per-VM cgroup left). cgroup v2: the arguments are tested as strings; the real jailer here refused them (`Controller cpu is unavailable`, no controllers delegated), so v2 against a real hierarchy is **enforced-untested** |
| the jailer needs root; without it the backend refuses to start (it never falls back to an unjailed VMM) | enforced+tested |
| `--new-pid-ns` makes the jailer exit after forking; the VMM is then tracked by its pid file (start time recorded) | enforced+tested against the real jailer (found by it) |
| chroot socket paths exceed `sun_path` (107): the host connects through a descriptor of the directory | enforced+tested (found by the real jailer test) |
| kill without the handle: pid-file process (verified by name), cgroup (`cgroup.kill`, or each pid in `cgroup.procs`), the spawned child (verified by start time) | pid file, child, `cgroup.procs` listing: enforced+tested; `cgroup.kill` on a real cgroup v2: **enforced-untested** |
| gateway crash: `reap_stale` kills what the recorded `vm.json` names (each target re-verified, a recycled pid is never signalled) and removes it | enforced+tested (fake processes) |
| cloud-hypervisor has no jailer: the driver refuses `JailMode::Jailer`; seccomp is passed explicitly; Landlock is opt-in via the REST config | seccomp argument: enforced+tested against the real binary's parser; Landlock rules: **enforced-untested**, default off. Containment of the process is the operator's (service manager) |
| unjailed mode exists for development: the status endpoint says `microvm-unjailed` | enforced+tested |

## Network: denied by hardware

Default: the VMM is never given a network device, so there is nothing for the guest to send on.

* No `PUT /network-interfaces` is ever issued. After configuring, the driver reads `GET /vm/config` back
  from the VMM and **refuses to start** if it lists a NIC (or a balloon, a metadata service, a logger, a
  writable drive, a persistent-memory device). *Enforced+tested*, including against the real Firecracker's
  real read-back format.
* The guest agent lists `/sys/class/net` at boot, **before any workload runs**, reports `NO_NETWORK`
  only if the sole device is loopback, and refuses to start if the host promised no NIC and it sees one.
  The host requires that capability. This is the guest's word, not an independent measurement: the
  enforcement is the first bullet. *Enforced+tested* (agent logic, over the stand-in transport);
  *enforced-untested* in a real guest.
* The guest kernel must not have loopback vsock (`image/kernel.config`), so a workload cannot dial its
  own agent; the agent additionally accepts only context id 2. The key-less check is defence in depth.

Opt-in tap mode (`NetworkMode::Tap`): one tap-backed device, an explicit allow-list (never empty,
never `0.0.0.0/0`, never loopback/link-local/metadata), the VMM must join a dedicated network namespace
(`JailConfig::netns`). `host::net::render_nft` produces the ruleset to load in that namespace (default
drop in and out, replies for established flows, the listed destinations, no access to the namespace's own
addresses, frames without the guest's MAC dropped at ingress). *Validation and rendering: enforced+tested,
and the ruleset is accepted by the real `nft -c`.* **Not done:** creating the namespace and tap, loading
the ruleset, the address plan, and the guest's address configuration (use a kernel with `CONFIG_IP_PNP`
and pass `ip=…` in the extra boot arguments). **Documented-only.**

## Inside the guest

| control | status |
|---|---|
| authentication, role separation, bounded parsing, connection and per-role caps, handshake deadline | enforced+tested (13 tests with raw hostile clients against the real agent) |
| `Exec` validated again in the guest (absolute program, env charset and deny-list, limits); a differential test over a corpus keeps it equal to `computer-session`s rule (the guest is stricter in one way: it refuses a NUL in the program path) | enforced+tested |
| workload start through a re-exec shim: `setrlimit` CPU/AS/NOFILE/NPROC/FSIZE/CORE and `no_new_privs` before `exec`, scrubbed environment, own process group, killed as a group | enforced+tested (a workload reads its own `NoNewPrivs`, `ulimit` values and environment) |
| display and workloads as uid 1000, agent as root, `WORKLOAD_UNPRIVILEGED` capability | **enforced-untested**: tests ran as the test user without a user switch; the capability is correctly *not* claimed there |
| writable areas `nosuid,nodev,noexec` tmpfs, read-only root, `hidepid=2` | the mount table is pure data and tested; **applying it (PID 1) is enforced-untested** |
| orderly shutdown: `Shutdown` → workloads killed, connections closed, display stopped → `reboot(2)` (reset for Firecracker, power-off for ACPI VMMs) | the agent logic: enforced+tested (display and workloads gone, other connections closed); the `reboot(2)` call: **enforced-untested** |
| zombie reaping as PID 1 (a `/proc` scan of untracked zombie children) | **enforced-untested** |
| in-guest root of the agent and display: the VM is the boundary; a workload that escapes the display to root inside the guest is inside the guest | documented-only (design) |

## Lifecycle and failures (all against the fake VMM + real agent + real Xvfb)

Create/serve/close leaves no process, directory, socket, descriptor or thread behind (five rounds);
dropping the last handle takes the graceful path and the fake VMM ends *by itself* (its guest powered off)
while `close()` is a hard stop (it kills first by design); a VMM that dies while booting, that never
serves its API (timeout, killed), that exits at once (its output is in the error), a configuration the
VMM rejects half way, a guest that reports a NIC, a guest missing a required capability, creating the
same Computer twice, a frozen guest (status is bounded, the heartbeat notices, the Computer closes as
`desktop_died`, `status()` never claims a workload runs), a VMM that crashes mid-session, the limit on
workloads, four Computers at once. *All enforced+tested.* Full RFB path (ZRLE pixels from the guest
display, a key from the RFB client reaching the X client, the repaint coming back) *enforced+tested*;
the gateway is now selected with `"backend": "microvm"` (OPERATIONS.md) and its scenario (create, watch, take over, key, hand back, delete) runs against the fake VMM in `computer-gateway/tests/backends.rs`; the gateway *binary* was not run over this tier, and no real Firecracker was.

## What the real binaries showed

Firecracker v1.17.0, jailer v1.17.0 and cloud-hypervisor v54.0 were downloaded and run here
(`tests/real_binaries.rs`, `#[ignore]`, needs `COMPUTERS_FC_RELEASE_DIR`/`COMPUTERS_CH_BIN`):

* `firecracker --version` and the whole driver sequence against the real API socket: every request up to
  `InstanceStart` is accepted, the read-back verification passes on the real `GET /vm/config`, and the
  start fails with Firecracker's own `Error creating KVM object: No such file or directory`.
* The same through the real jailer (chroot, uid 65534, new PID namespace, cgroup v1 limits): same wall
  (`No such device`, the jailer made `/dev/kvm` in the chroot from the default numbers), and a clean teardown.
* 41 probes (valid and invalid requests) replayed at the real server and at the fake: **0 status
  differences**. The fake was corrected from the first replay (for example the real server accepts
  `guest_cid` 0 to 2 and does not open a tap before the start).
* cloud-hypervisor: `--version` and the driver's command line parse; it then stops with `no supported
  hypervisor` before opening its API socket. So the REST half is **only checked against a fake modelled
  on the upstream OpenAPI document**, and the command-line Landlock flags were found invalid (they demand
  `--kernel`), so Landlock is configured over REST instead (untested).
* Kata: not installed. The configuration generator and the bundle (`computer_session::oci` audit minus the
  user-namespace rule, no host path, no host mount) are tested; the `kata-runtime` lifecycle is tested
  against a strict fake script; the configuration keys and the hybrid-vsock socket path
  (`/run/vc/vm/{id}/clh.sock`) are from the upstream documentation and **must be verified** against the
  installed release. **Enforced-untested** against Kata itself.
* `AF_VSOCK`: the host has the driver (to reach its own VMM) but no loopback transport, so the agent cannot
  be reached over a real vsock here. A real listener binds (and a second bind on the port is refused);
  connecting to a context that does not exist is an error, not a hang. The vsock *stream* code is
  otherwise **enforced-untested**; the protocol was run over unix sockets and Firecracker's `CONNECT`
  proxy emulated by the fake.

## Residual gaps

1. No guest booted; `tests/real_vmm.rs` and `ci/real-vmm.yml` are the ready answer, on a KVM runner.
2. The guest image (`image/`) was not built: `guest.nix` only parses, the kernel was not built.
3. Kata and cloud-hypervisor were not run at all past argument parsing.
4. cgroup v2 against a real hierarchy; `cgroup.kill`.
5. Tap mode application, guest address configuration, an egress proxy.
6. Snapshots, memory ballooning, a console, metrics and a logger sink are deliberately absent (the
   read-back refuses a logger/balloon/metadata service).
7. A guest-to-host call (guest-initiated vsock) does not exist: the host never listens on a vsock.
8. One Computer's frame and input channels share the host CPU of the gateway; nothing meters them.

## Reproducing

```sh
cargo test -p computer-microvm                                   # 113 tests, needs Xvfb
COMPUTERS_FC_RELEASE_DIR=… COMPUTERS_CH_BIN=… \
  cargo test -p computer-microvm --test real_binaries -- --ignored --test-threads=1   # 6 tests, root for the jailer
COMPUTERS_REAL_VMM=1 COMPUTERS_FC_BIN=… COMPUTERS_GUEST_KERNEL=… COMPUTERS_GUEST_ROOTFS=… \
  cargo test -p computer-microvm --test real_vmm -- --ignored --nocapture                 # NOT RUN here
cargo build --release -p computer-microvm --no-default-features \
  --bin computer-guest-agent --target x86_64-unknown-linux-musl                          # the static agent
```
