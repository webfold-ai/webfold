# Guest image recipe

What the micro-VM tier boots: an uncompressed `vmlinux`, a read-only ext4 root file system whose init
is the static guest agent, and nothing else. No binary is committed; `build.sh` produces all of it.

| file | what | built how |
|---|---|---|
| `vmlinux` | guest kernel, virtio-mmio + vsock + ext4, no modules, no loopback vsock | Linux 6.1 LTS or newer with Firecracker's microvm CI config plus `kernel.config`; `check-kernel-config.sh` verifies the result |
| `rootfs.ext4` | `/sbin/computer-guest-agent` (init), `Xvfb`, `xkbcomp`, busybox `sh`, a `computer` user (uid 1000) | `guest.nix` (Nix, `make-ext4-fs`), timestamps from `SOURCE_DATE_EPOCH` |
| `computer-guest-agent` | PID 1: mounts, reads the boot block, serves the protocol | `cargo build --release --locked -p computer-microvm --no-default-features --bin computer-guest-agent --target x86_64-unknown-linux-musl` |

```sh
KERNEL_SRC=~/linux-6.1.x KERNEL_BASE_CONFIG=~/microvm-kernel-ci-x86_64-6.1.config \
  src/crates/computer-microvm/image/build.sh out/
```

## Layout the agent expects

* `/sbin/computer-guest-agent`, started by the kernel (`init=` is on the fixed command line);
* `/usr/bin/Xvfb` and `xkbcomp` on its `PATH`, `/bin/sh` for workloads;
* `/etc/passwd` with the workload user (default uid/gid 1000, home `/home/computer`, which the agent
  mounts as a `noexec` tmpfs);
* mount points `/proc /sys /dev /dev/pts /dev/shm /run /tmp /home/computer` (the agent mounts them);
* the root file system is attached **read-only** as `/dev/vda`, the configuration block as `/dev/vdb`.

The workload programs a tenant may run are whatever the image contains. Adding one means adding it to
`guest.nix` and building a new image; there is no way to install software into a running Computer.

## Shared with the container tier

`rootfs.ext4` is also the content of a container root file system: unpack it (or build the same tree as
a directory) and use it as the `root.path` of an OCI bundle, which is exactly what the Kata driver does.
`hosting-runtime`'s `sandbox-oci` hardened bundle can therefore run the same tree under runc/youki for
the container tier and under a micro-VM for the untrusted tier, from one build.

## What was verified where this was written

* the agent builds as a 0.9 MB static-pie musl binary, and the musl build answers the protocol
  handshake and applies limits and `no_new_privs` (run on the build host, outside a VM);
* `check-kernel-config.sh` was exercised against synthetic configurations (it rejects a missing option
  and a forbidden one);
* `guest.nix` parses (`nix-instantiate --parse`); it was **not built** (no nixpkgs access);
* the kernel and the root file system were **not built**, and no guest was booted.
