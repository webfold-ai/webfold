#!/bin/sh
# Builds the micro-VM guest image into OUT_DIR: vmlinux, rootfs.ext4, computer-guest-agent and
# SHA256SUMS. Nothing it writes is committed. See README.md for what is and is not verified.
#
#   build.sh OUT_DIR
#
# Environment:
#   KERNEL_VMLINUX   path to a prebuilt uncompressed vmlinux (checked against kernel.config via
#                    KERNEL_DOTCONFIG), or
#   KERNEL_SRC       a Linux source tree to build (6.1 LTS or newer) using KERNEL_BASE_CONFIG
#                    (Firecracker's microvm-kernel-ci-x86_64 config) plus kernel.config.
#   SOURCE_DATE_EPOCH  fixed timestamp for the file system (default: the last commit's time).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
out=${1:?usage: build.sh OUT_DIR}
mkdir -p "$out"
out=$(cd "$out" && pwd)
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct 2>/dev/null || echo 0)}

echo "== guest agent (static, musl)"
rustup target add x86_64-unknown-linux-musl >/dev/null 2>&1 || true
(cd "$root" && RUSTFLAGS="--remap-path-prefix=$root=/src" CARGO_PROFILE_RELEASE_STRIP=true \
  cargo build --release --locked -p computer-microvm --no-default-features \
    --bin computer-guest-agent --target x86_64-unknown-linux-musl \
    --target-dir "${CARGO_TARGET_DIR:-$root/target}")
agent="${CARGO_TARGET_DIR:-$root/target}/x86_64-unknown-linux-musl/release/computer-guest-agent"
install -m755 "$agent" "$out/computer-guest-agent"
file "$out/computer-guest-agent" 2>/dev/null | grep -q 'statically linked\|static-pie' || { echo "the agent is not static"; exit 1; }

echo "== root file system (ext4, via Nix)"
if command -v nix-build >/dev/null 2>&1; then
  nix-build "$here/guest.nix" --argstr agent "$out/computer-guest-agent" -o "$out/rootfs-link"
  cp -L "$out/rootfs-link"/*.img "$out/rootfs.ext4" 2>/dev/null || cp -L "$out/rootfs-link" "$out/rootfs.ext4"
  chmod 0644 "$out/rootfs.ext4"
else
  echo "nix-build not found: build rootfs.ext4 by hand from the layout in README.md" >&2
  exit 1
fi

echo "== kernel"
if [ -n "${KERNEL_VMLINUX:-}" ]; then
  [ -n "${KERNEL_DOTCONFIG:-}" ] && "$here/check-kernel-config.sh" "$KERNEL_DOTCONFIG"
  install -m644 "$KERNEL_VMLINUX" "$out/vmlinux"
elif [ -n "${KERNEL_SRC:-}" ]; then
  base=${KERNEL_BASE_CONFIG:?KERNEL_BASE_CONFIG is required with KERNEL_SRC}
  (cd "$KERNEL_SRC" && cp "$base" .config && grep -v '^#' "$here/kernel.config" | grep '=y' >> .config \
    && make olddefconfig >/dev/null && "$here/check-kernel-config.sh" .config \
    && make -j"$(nproc)" vmlinux && install -m644 vmlinux "$out/vmlinux")
else
  echo "set KERNEL_VMLINUX or KERNEL_SRC" >&2
  exit 1
fi

(cd "$out" && sha256sum vmlinux rootfs.ext4 computer-guest-agent > SHA256SUMS)
echo "done:"; cat "$out/SHA256SUMS"
