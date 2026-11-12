# BigInt limb-kernel proofs (Charon -> Aeneas -> Lean 4)

Status and the exact re-check commands are in `../BIGINT-PROOF-STATUS.md`.

Pipeline: `src/cdp/pw/bigint.rs` is `#[path]`-included by `../extract_bigint/lib.rs`; `regen.sh`
runs `charon cargo --preset aeneas --start-from crate::bigint::<kernel> ...`, then
`aeneas -backend lean`, writes `BigIntGen.lean`, and `--check` fails on drift. Tools: the pinned
Aeneas release `nightly-2026.09.09-505b6ca` (digests in `TOOLCHAIN.pins`), Lean 4.31.0, Mathlib
`fabf563a`. `setup.sh` records how the toolchain was installed.

Toolchain note: the pinned archive digest equals apeiron's `AENEAS_ARCHIVE_SHA256`, but apeiron's
`patches/PINS` pins source-built binaries carrying two tool patches; this directory uses the
unmodified release binaries (apeiron's Lean model patch, which adds `Vec` capacity etc., is not
needed: the kernels use only `Vec::{new,push}`, `vec![0; n]`, indexing and `&[u32]`).
