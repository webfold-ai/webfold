#!/usr/bin/env bash
# The exact route used to bring up the proof toolchain on the sandbox (record of what ran; the
# sandbox network allowlist reaches github.com release downloads, release.lean-lang.org,
# static.rust-lang.org and the Mathlib cache host, but not the elan release page, so Lean is
# unpacked from the release tarball instead of installed with elan). Everything lives under
# /home/user/proof-tools, never in the repository.
#
#   1. Lean 4.31.0:   lean-4.31.0-linux.tar.zst from the lean4 GitHub release, unpacked with Python
#                     `zstandard` (no zstd binary) to $T/lean-4.31.0.
#   2. Aeneas:        the pinned release archive (sha256 in TOOLCHAIN.pins) unpacked to
#                     $T/aeneas-release: aeneas, charon, charon-driver, backends/lean (prebuilt).
#   3. Rust:          rustup toolchain install nightly-2026-08-18 --profile minimal
#                     -c rustc-dev -c llvm-tools -c rust-src    (charon-driver needs rustc-dev;
#                     the release's rust-toolchain file also lists extra targets and miri, which are
#                     not needed and can be removed with `rustup target remove`).
#   4. Mathlib:       `lake update` in proof/bigint resolves the Lake packages into $T/bigint-lake
#                     (linked as proof/bigint/.lake) and runs `lake exe cache get` for the pinned
#                     Mathlib rev; modules the cache does not cover are compiled by `lake build`.
set -euo pipefail
T="${T:-/home/user/proof-tools}"
mkdir -p "$T/dl" "$T/bigint-lake/packages"
cd "$T/dl"
curl -fsSL -o aeneas-linux-x86_64.tar.gz "$(. "$(dirname "$0")/TOOLCHAIN.pins"; echo "$AENEAS_ARCHIVE_URL")"
echo "$(. "$(dirname "$0")/TOOLCHAIN.pins"; echo "$AENEAS_ARCHIVE_SHA256")  aeneas-linux-x86_64.tar.gz" | sha256sum -c -
mkdir -p "$T/aeneas-release" && tar -xzf aeneas-linux-x86_64.tar.gz -C "$T/aeneas-release"
curl -fsSL -o lean-4.31.0-linux.tar.zst https://github.com/leanprover/lean4/releases/download/v4.31.0/lean-4.31.0-linux.tar.zst
python3 -I - <<'PY'
import os, tarfile, zstandard
T = os.environ.get("T", "/home/user/proof-tools")
with open(f"{T}/dl/lean-4.31.0-linux.tar.zst", "rb") as f, zstandard.ZstdDecompressor().stream_reader(f) as r:
    tarfile.open(fileobj=r, mode="r|").extractall(f"{T}/lean-unpack")
os.rename(f"{T}/lean-unpack/lean-4.31.0-linux", f"{T}/lean-4.31.0")
PY
rustup toolchain install nightly-2026-08-18 --profile minimal -c rustc-dev -c llvm-tools -c rust-src
# Mathlib at the pinned rev (shallow), so Lake does not clone the full history:
cd "$T/bigint-lake/packages" && mkdir -p mathlib && cd mathlib && git init -q \
  && git remote add origin https://github.com/leanprover-community/mathlib4.git \
  && git fetch -q --depth 1 origin "$(. "$(dirname "$0")/TOOLCHAIN.pins"; echo "$MATHLIB_REV")" && git checkout -q FETCH_HEAD
cd "$(dirname "$0")"
ln -sfn "$T/aeneas-release/backends/lean" aeneas-backend
ln -sfn "$T/bigint-lake" .lake
PATH="$T/lean-4.31.0/bin:$PATH" lake update
PATH="$T/lean-4.31.0/bin:$PATH" lake build
