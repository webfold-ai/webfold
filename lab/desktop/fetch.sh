#!/usr/bin/env bash
# Downloads what lab.lock pins, verifies it, extracts the little that is used, and deletes the .deb.
#
#   kernel  -> $LAB_WORK/kernels/<major.minor.patch-abi>/vmlinuz (+ version, package)
#   kmods   -> $LAB_WORK/kmods/<major.minor.patch-abi>/*.ko  (only the virtio drivers, decompressed)
#   tool    -> $LAB_WORK/bin/busybox
#   python  -> $LAB_WORK/python/usr/{bin/python3.12,lib/python3.12/...}  (interpreter + the few modules used)
#
# A file whose size or hash differs from the lock is deleted and the script stops. Nothing is
# installed on the system; nothing needs root.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=lib.sh
. "$here/lib.sh"
need curl curl; need dpkg-deb dpkg; need sha256sum coreutils; need tar tar

DL=$LAB_WORK/dl
mkdir -p "$DL" "$LAB_WORK/kernels" "$LAB_WORK/bin"

verify() { # file size sha256 sha512
  local f=$1 size=$2 s256=$3 s512=$4
  [ "$(stat -c %s "$f")" = "$size" ] || return 1
  [ "$(sha256sum "$f" | cut -d' ' -f1)" = "$s256" ] || return 1
  [ "$(sha512sum "$f" | cut -d' ' -f1)" = "$s512" ] || return 1
}

while IFS=$'\t' read -r kind pkg ver url size s256 s512; do
  case "${kind:-}" in ''|'#'*) continue;; esac
  # Debian version -> directory name: strip epoch and the Ubuntu build suffix of the kernel packages.
  short=$(printf '%s' "$pkg" | sed -E 's/^linux-(image-unsigned|modules)-//; s/-generic$//')
  case "$kind" in
    kernel) dest=$LAB_WORK/kernels/$short; marker=$dest/vmlinuz ;;
    kmods) dest=$LAB_WORK/kmods/$short; marker=$dest/.have ;;
    tool) dest=$LAB_WORK/bin; marker=$dest/busybox ;;
    python) dest=$LAB_WORK/python; marker=$dest/.have-$pkg ;;
    *) die "unknown kind $kind" ;;
  esac
  if [ -e "$marker" ] && [ -e "$dest/.lock-$s256" ]; then
    say "have $pkg"; continue
  fi
  deb=$DL/$(basename "$url" | sed 's/%7e/~/; s/%3a/:/')
  say "downloading $pkg $ver ($((size / 1048576)) MiB)"
  curl -fsSL --retry 3 -o "$deb" "$url"
  verify "$deb" "$size" "$s256" "$s512" || { rm -f "$deb"; die "hash mismatch for $pkg: the download is not what lab.lock pins"; }
  mkdir -p "$dest"
  case "$kind" in
    kernel)
      dpkg-deb --fsys-tarfile "$deb" | tar -x -O --wildcards './boot/vmlinuz-*' >"$dest/vmlinuz"
      printf '%s\n' "$ver" >"$dest/version"; printf '%s\n' "$pkg" >"$dest/package"
      ;;
    kmods)
      tmp=$DL/kmods-$short; rm -rf "$tmp"; mkdir -p "$tmp"
      dpkg-deb --fsys-tarfile "$deb" | tar -x -C "$tmp" --wildcards \
        './lib/modules/*/kernel/drivers/virtio/*' './lib/modules/*/kernel/drivers/block/virtio_blk*' \
        './lib/modules/*/kernel/drivers/char/virtio_console*' './lib/modules/*/kernel/drivers/net/virtio_net*' \
        './lib/modules/*/kernel/drivers/net/net_failover*' './lib/modules/*/kernel/net/core/failover*' 2>/dev/null || true
      while IFS= read -r ko; do
        b=$(basename "$ko"); b=${b%.zst}; b=${b%.xz}
        case "$ko" in *.zst) zstd -dcq "$ko" >"$dest/$b" ;; *.xz) xz -dc "$ko" >"$dest/$b" ;; *) cp "$ko" "$dest/$b" ;; esac
      done < <(find "$tmp" -type f -name '*.ko*')
      rm -rf "$tmp"
      ls "$dest"/*.ko >/dev/null 2>&1 || die "no virtio modules found in $pkg"
      : >"$marker"
      ;;
    python)
      # The interpreter and its startup library from the *-minimal packages; from the stdlib package
      # only the C module the probes import that is not built in (termios; fcntl is built in).
      case "$pkg" in
        libpython3.12-stdlib)
          dpkg-deb --fsys-tarfile "$deb" | tar -x -C "$dest" --wildcards './usr/lib/python3.12/lib-dynload/termios*' ;;
        *) dpkg-deb --fsys-tarfile "$deb" | tar -x -C "$dest" --exclude='./usr/share/*' ;;
      esac
      : >"$marker"
      ;;
    tool)
      dpkg-deb --fsys-tarfile "$deb" | tar -x -O './usr/bin/busybox' >"$dest/busybox" 2>/dev/null \
        || dpkg-deb --fsys-tarfile "$deb" | tar -x -O './bin/busybox' >"$dest/busybox"
      chmod 0755 "$dest/busybox"
      ;;
  esac
  : >"$dest/.lock-$s256"
  rm -f "$deb"
done <"$here/lab.lock"
say "downloads verified and extracted under $LAB_WORK"
