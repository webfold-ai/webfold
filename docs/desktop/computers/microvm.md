# The micro-VM tier

`computer-microvm` is the tier for code that must not share a kernel with anything else. A Computer is
a micro-VM: its own kernel, its own Xvfb and workloads, **no network device** unless the operator opts
in, and one narrow, authenticated channel to the host (a vsock). The host keeps the RFB server, so the
gateway, noVNC and the takeover arbiter work unchanged.

Labels used for every control, as in [README.md](README.md): **enforced+tested**, **enforced-untested**,
**documented-only**.

> **Guests boot under QEMU TCG only.** The kernel lab (`deploy/lab/desktop/`) boots guest kernels under QEMU TCG and runs
> the ladder, seccomp, compat, cgroup and in-guest suites. On kernel 5.15.0-198 all of them pass, including
> the NIC refusal (the agent refuses, the guest powers itself off), the in-guest `hidepid` checks, clean
> shutdown and an RFB key round trip. Kernels 5.4, 5.19, 6.2 and 6.8 through 6.17 were run before the last
> fixes; 5.4 is unconfirmed on the final code. The Firecracker path with KVM has **not run**: this host has no
> `/dev/kvm`, so `tests/real_vmm.rs` and its CI workflow (`src/crates/computer-microvm/ci/real-vmm.yml`) remain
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

## Snapshot restore: the fast path, and the pool of this tier

Booting a kernel is the slow part of this tier. With `MicroVmConfig.snapshot_dir` set (Firecracker
driver only, no network device), a Computer is **restored** from a snapshot of an already-booted guest
instead of booting one. This is the only way this tier is pooled: a pool member is a restored guest
that has been re-keyed, never a booted guest left idle (`ComputerBackend::create_pooled` refuses
otherwise, and `supports_pool()` is false without a snapshot directory).

> **Restore time is NOT measured.** No Firecracker guest has been booted or restored in this environment (no
> `/dev/kvm`); the QEMU TCG lab above is the only guest boot that has run. Everything below is tested against the real Firecracker v1.17.0 binary only as far as a
> host without KVM lets it go, and against the fake VMM. `tests/real_vmm.rs`
> (`a_real_guest_is_restored_from_a_snapshot_...`) is written and prints the numbers on a KVM host;
> it has **not run**.

### The template

`prepare_template(spec)` (called lazily by the first pooled request, or by the operator) builds one
template per **class**: screen size, resources, image files (path, size, mtime), the Firecracker binary
(path, size, mtime), agent port, user. Any change makes a new class; an old template is never reused for
it. Building a template: boot one guest as usual, send it `Park`, pause it, write a full snapshot, move
the two files into `snapshot_dir/<class>/`, destroy the guest. The booted guest does not outlive the
snapshot.

| file | mode | holds |
|---|---|---|
| `snap.state`, `snap.mem` | `0400`, owned by the jail user when jailed | the VMM state and the guest's memory **including the parked session key** |
| `meta.json` | `0600` | class, VMM identity, the parked key (hex) |
| `tplvm/cfg.img` (unjailed only) | `0400` | the configuration drive the snapshot names, with the key zeroed |

`snapshot_dir` is created `0700`. Anyone who can read it can read the parked key; see "What the parked
key is worth" below.

### Restoring, in order

1. `MicroVmBackend::create` uses a template if one already exists (a tenant's request never builds
   one) and otherwise boots as before. `create_pooled` builds the template if needed and only restores.
2. A fresh Firecracker process (jailed as usual) gets the snapshot files hard-linked in read-only, a
   **key-less** `cfg.img` at the path the snapshot recorded, and the same rootfs. No kernel is staged.
3. `PUT /snapshot/load` is the **first and only** configuration request (the real server refuses a load
   after any boot-specific resource: probed). It names the memory with the `File` backend (mapped
   privately, so many restores share one file), `resume_vm: false`, and a `vsock_override` for this
   Computer's socket. A failed load makes the real Firecracker **exit**; the driver treats it as dead and
   cleans up.
4. `GET /vm/config` is read back and checked exactly as for a boot (two read-only drives, no NIC, no
   balloon, no metadata service, no pmem), `GET /` must say `Paused`, then `PATCH /vm {Resumed}`.
5. The guest is **parked**: it answers only the `Restore` role. The host connects with the parked key and
   sends `Rekey`; the guest replies with a proof under the new key; the host checks it and from then on
   uses the new key for everything. Only after that is the Computer an ordinary one (heartbeat, frames,
   input, `Exec`).

### The re-key

New messages (protocol version unchanged; an old agent answers `NotAllowed`): `Park`, `ParkOk`, `Rekey`,
`RekeyOk`, and the role `Restore`.

```text
template:  host --Control--> Park        guest: refuses if any workload has ever run or if it was
                                         re-keyed before; closes every other connection; from now on
                                         answers only the Restore role
restore:   host --Restore--> Hello/Auth under the PARKED key K0 (mutual HMAC as always)
           host --> Rekey { nonce N (fresh, host-chosen),
                            sealed = K1 xor HMAC(K0, "pad" || N),
                            mac    = HMAC(K0, "mac" || N || sealed) }
           guest: under one lock, checks parked + no workload ever + mac; K := K1; phase := Live
           guest --> RekeyOk { mac = HMAC(K1, "ok" || N) }       host verifies it holds K1
```

* **Exactly once.** The guest leaves the parked phase in the same critical section that checks the MAC;
  afterwards the `Restore` role is not answered under any key, and a re-keyed guest cannot be parked
  again. A second `Rekey`, or a replay of the first, finds a live guest.
* **Only before any workload.** `Park` is refused after a workload has run; `Rekey` re-checks. `Exec`
  needs the `Control` role, which a parked guest does not answer, so nothing can be attached between
  restore and re-key.
* **The old key is refused.** While parked, only `Restore` is answered. After the re-key, a handshake
  that began under K0 and finishes later is refused too (the key is re-read at `Auth`). Tested for every
  role.
* **K1 never exists in the snapshot**, the config drive of a restored guest, or the kernel command line;
  the host generates it per restore and the guest's own randomness is not involved.
* **Nothing is authenticated under a shared key for long.** `Park` closes the template's connections.

What these protect, and what they do not:

* **What the parked key is worth.** K0 is in `snap.mem` and in `meta.json`, and in every restored guest's
  memory until the re-key. It lets a party that can open the guest's vsock (only the host) re-key a
  **parked** guest once. It is worth nothing against a live guest. The files are `0400` for the VMM user
  and `0600`; they are as sensitive as the gateway's own state.
* **Randomness and time.** Guests restored from one snapshot start with the same kernel RNG state and a
  stale clock unless the guest kernel reseeds on resume (VMGenID, where the guest kernel and the Firecracker release support it: not checked here). The image
  must be checked for it. The session key does not depend on
  it (the host chooses K1); the handshake nonces the agent draws and anything a workload derives from
  `/dev/urandom` in the first moments do.
* **Memory sharing.** Restores map one memory file privately; the pages are copy-on-write per VM. This is
  how the `File` backend is documented to behave, not something observed here.

### Pool members, by restore only

`ComputerManager::with_pool` on this backend creates members with `create_pooled`. A member's
`claim_check` asks the guest for `Status`: alive, display up, **no workload ever**. (The host cannot
look at the guest's display, but nothing except the agent can reach it, and the agent starts nothing by
itself.) A claim then binds a new id, a new audit trail and fresh tokens exactly as for the other tiers.
A member that fails its check is destroyed. If the VMM cannot load the snapshot (a file is gone, the
binary changed) the template is deleted and the next pooled request rebuilds it, once; a failed re-key is
reported and does not delete anything.

### Verified, and against what

| claim | evidence |
|---|---|
| the request bodies (`/snapshot/load`, `/snapshot/create`, `PATCH /vm`) are accepted by v1.17.0 | **real binary**: 23 probes plus the driver's own restore request, compared with the fake by status and kind of refusal (`real_binaries.rs`); the real server reads the state file and refuses a non-snapshot ("Load snapshot error", bitcode) |
| a load after any boot-specific resource is refused; a failed load ends the process | **real binary**, three failing loads |
| the real server's `snapshot_load` field list includes `clock_realtime` and `huge_pages` (shown in its unknown-field error) | **real binary** for the list only; a successful load with those fields was not sent (the probe configured a boot resource first), so their behaviour is unverified. The fake accepts both |
| pause, create and resume of a **running** guest | **not verifiable here** (needs KVM). The fake refuses a pause of a paused guest and a resume of a running one, and a create of an unpaused guest, so the driver cannot come to rely on an answer nobody checked |
| park / re-key / old-key-refused | real agent, real Xvfb, raw clients (`tests/rekey.rs`, 9 tests); ten hand-made mutations of the agent: nine caught, one is redundant by design (the phase check inside the re-key repeats the role gate) |
| template, restore, pool of restored members, failure paths leaving nothing | real agent and Xvfb behind the fake VMM (`tests/restore.rs`, 12 tests). The fake's "memory" is the guest configuration and a `parked` flag; it restarts the agent in the parked state, which stands in for restored memory |
| the guest's kernel, devices, vmgenid, restore time | **not run** |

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
6. Memory ballooning, a console, metrics and a logger sink are deliberately absent (the read-back
   refuses a logger/balloon/metadata service). Snapshot restore exists but has never restored a real
   guest, and its time is not measured (see "Snapshot restore").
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
