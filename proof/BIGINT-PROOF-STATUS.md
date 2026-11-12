# BigInt limb-kernel proofs: status

What this is: Lean 4 proofs about the **real** Rust in `src/cdp/pw/bigint.rs`, obtained by
extraction (Charon, then Aeneas `-backend lean`), not about a hand-written model. The crate
`proof/extract_bigint/` `#[path]`-includes `bigint.rs`; `proof/bigint/regen.sh` extracts and
`regen.sh --check` fails on drift between the Rust and the committed `proof/bigint/BigIntGen.lean`.

"PROVED" below means: the theorem checks in Lean 4.31.0 with no `sorry`, no `axiom` declared by this
package, and `proof/bigint/audit.py` finds only the three Lean core axioms
(`propext`, `Classical.choice`, `Quot.sound`) under it. The Aeneas library adds no axiom of its own
here (the audit walks all 1,174 constants of the extraction and the proofs). Anything else is marked
CONDITIONAL, STATED, NOT PROVED or NOT ATTEMPTED.

## Denotation

`val a = sum_i a[i] * 2^(32 i)` (`BigIntVal.lean`, little-endian `u32` limbs); `sval neg mag` is the
integer `±val mag`; `Trimmed a` = no trailing zero limb. Kernel theorems are in the Aeneas
`f x ⦃ r => ... ⦄` style on the extracted `bigint.*` definitions.

## Status by kernel

| kernel (Rust) | theorem in words | status | file / theorem |
|---|---|---|---|
| `trimmed_len`, `trim` | `trim v` is a prefix of `v` with `val` preserved and no trailing zero limb | PROVED | `BigIntBasic` `trimmed_len_spec`, `trim_spec` |
| `cmp_mag` | returns `lt`/`eq`/`gt` exactly when `val a <`/`=`/`>` `val b` (ignores trailing zeros) | PROVED | `BigIntBasic` `cmp_mag_spec` |
| `add_mag` | terminates, `val r = val a + val b`, trimmed, `r.len <= max+1` | PROVED (needs `a.len, b.len < Usize.max`) | `BigIntAddSub` `add_mag_spec` |
| `sub_mag` | given `val b <= val a`: `val r + val b = val a`, trimmed, `r.len <= a.len` | PROVED | `BigIntAddSub` `sub_mag_spec` |
| `mul_school` (+ `mul_row`) | `val r = val a * val b`, trimmed | PROVED (needs `a.len + b.len < Usize.max`) | `BigIntMul` `mul_school_spec` |
| `mul_small_add` | `val r = val a * m + add` for single limbs `m`, `add` | PROVED | `BigIntMul` `mul_small_add_spec` |
| `shift_limbs` | `val r = 2^(32 k) * val z` | PROVED | `BigIntMul` `shift_limbs_spec` |
| `shl_limbs`, `shl_mag` | bit shift `s < 32`: `val r = val x * 2^s`; with limb shift `val r = val x * 2^(32 limbs + bits)` | PROVED | `BigIntShift` `shl_limbs_spec`, `shl_mag_spec` |
| `shr_limbs`, `shr_mag` | `val r = val x / 2^(32 limbs + bits)` (floor) | PROVED | `BigIntShift` `shr_limbs_spec`, `shr_mag_spec` |
| `divrem_small` | `d != 0`: `val a = val q * d + r`, `r < d`, `q` trimmed | PROVED | `BigIntDivSmall` `divrem_small_spec` |
| `mul_mag` (Karatsuba above 32 limbs) | `val r = val a * val b`, trimmed, by strong induction on total length; and `mul_mag` and `mul_school` return the same limb list | PROVED (needs `a.len + b.len <= 2^30`) | `BigIntKaratsuba` `mul_mag_spec`, `karatsuba_eq_schoolbook` |
| `norm_parts`, `add_signed_parts` | sign-magnitude add: `sval r = sval a + sval b` over Z, normalised (zero not negative) | PROVED | `BigIntSign` |
| `mul_signed_parts` | `sval r = sval a * sval b` over Z | PROVED | `BigIntSign` `mul_signed_parts_spec` |
| Knuth D4 `mul_sub` | `u[j..=j+n] -= qhat*v`: `val u' + 2^(32 j) qhat val v = val u + 2^(32 (j+n+1)) borrow`, limbs outside the window unchanged | PROVED (additive spec, `qhat < 2^32`) | `BigIntKnuth` `mul_sub_spec` |
| Knuth D6 `add_back` | `u[j..=j+n] += v`: `val u' + 2^(32 (j+n+1)) f = val u + 2^(32 j) val v`, `f <= 1`, outside unchanged | PROVED | `BigIntKnuth` `add_back_spec` |
| `divrem_signed_parts` (`div`/`rem`) | truncating `sval q = Int.tdiv`, `sval r = Int.tmod` of the denoted integers | CONDITIONAL: proved *from* the `divrem_mag` spec as a hypothesis | `BigIntSign` `divrem_signed_parts_of_divrem_mag` |
| Knuth D3 `qhat_estimate` | estimate is `q` or `q+1`, below `2^32` (Knuth Theorem B + two-limb test) | STATED, NOT PROVED | `BigIntObligations` `qhat_estimate_spec` |
| `divrem_mag` (Knuth D whole) | `val a = val q * val b + val r`, `r < val b`, both trimmed | STATED, NOT PROVED | `BigIntObligations` `divrem_mag_spec` |
| bitwise `&` `\|` `^`, `~`, two's complement (`twos`, `from_twos`, `bitwise`), `as_int_n`/`as_uint_n`, `pow`, `BigInt`-level `shl`/`shr` (sign, `lost_bits`), `parse`/`format`, `to_f64`/`from_f64`, the `MAX_BITS` size checks | | NOT ATTEMPTED (not extracted; tested by the unit tests and the 42,141-vector oracle only) | |

### What is missing for Knuth D, exactly

`divrem_mag` is not proved. The loops that touch the dividend window (`mul_sub`, `add_back`) are
proved. Missing, in order of difficulty:

1. `qhat_estimate_spec`: the pure `Nat` facts (i) `q <= qhat0`, (ii) `qhat0 <= q + 2` when the divisor's top limb
   is `>= 2^31` (Theorem B), (iii) the invariant `qhat*v1 + rhat = X` and `q <= qhat` of the D3 test loop
   (`qhat >= B` or `qhat*v2 > rhat*B + u[j+n-2]` implies `q < qhat`), (iv) exit with `qhat <= q + 1` (condition false, or
   one decrement before the `rhat >= B` break) and `qhat < 2^32`. On paper this is short; it is not in Lean yet.
2. The `divrem_loop` invariant (`val u0 = val q * V + val u`, `val (u.drop (j+1)) < V`, quotient digits above `j` only)
   and the conversion from the proved whole-vector additive `mul_sub_spec`/`add_back_spec` to window arithmetic
   (limbs outside the window are unchanged, hence the window's top overflow bit is forced to equal the borrow).
3. The wrapper: normalisation (`shl_limbs_spec`, `V` top limb `>= 2^31` from `leading_zeros`), the
   `a < b` and one-limb-divisor early exits (`cmp_mag_spec`, `divrem_small_spec` are proved), and the final
   `shr_limbs_spec` of the remainder.

## Axioms

`audit.py` result (`proof/bigint/AXIOMS.txt`): every audited constant depends only on a subset of
`{propext, Classical.choice, Quot.sound}`. No `sorryAx`, no `Lean.ofReduceBool`/`native_decide`, no
`axiom` or `opaque` in the extraction (`regen.sh` greps the generated file), no boundary axioms. The
audit fails closed on any other axiom, on a `sorry` token in a proof file, and on a headline theorem
that is missing. `BigIntObligations.lean` (the two unproved statements) is outside the audited build.

## Assumptions and trust boundary

* Charon/Aeneas translation and the Aeneas Lean library are trusted (not proved), as in apeiron.
  The extraction is of `u32`/`u64`/`usize` Rust arithmetic with Aeneas' overflow checks: the proofs
  discharge every overflow and index-bound obligation, so the debug (checked) and release (wrapping)
  semantics agree on the extracted kernels.
* Size hypotheses (`Vec::push` fails at `Usize::MAX` limbs in the model): inputs have fewer than
  `Usize.max` limbs; `mul_mag` assumes `a.len + b.len <= 2^30` limbs (the `BigInt` cap is `2^15`
  limbs). They are theorem hypotheses, listed in the table.
* `divrem_small` with `d = 0` returns `(trim a, 0)` defensively; only `d != 0` is specified.
* The `BigInt` methods (`add`, `sub`, `mul`, `div`, `rem`) are the proved kernels plus the
  `MAX_BITS` guard (`bounded` / `bit_length`, `Err(TooLarge)`), which is not extracted or proved.
* Toolchain pin: the Aeneas release archive digest equals apeiron's `AENEAS_ARCHIVE_SHA256`
  (`d5ba53b1...`), but apeiron's `patches/PINS` pins source-built binaries carrying two tool patches
  (`charon-repeat-optional-trait`, `aeneas-array-repeat`); this package uses the **unmodified release
  binaries** (digests in `proof/bigint/TOOLCHAIN.pins`, checked by `regen.sh`). The patches are not needed:
  the kernels use only `Vec::{new,push}`, `vec![0; n]`, indexing and slices.

## Rust changes (tests stay green)

The kernels were rewritten as small pure functions over `&[u32]` / `Vec<u32>` with `while` index
loops: `trimmed_len`, `trim`, `limb`, `zeros`, `concat`, `limbs_range`, `cmp_mag`, `add_mag(_raw)`,
`sub_mag(_raw)`, `mul_row`, `mul_school`, `mul_small_add`, `shift_limbs`, `mul_mag`, `shl_limbs`,
`shl_mag`, `shr_limbs`, `shr_mag`, `divrem_small`, `qhat_estimate`, `mul_sub`, `add_back`,
`divrem_loop`, `divrem_mag`, `min_usize`, `max_usize`, `norm_parts`, `add_signed_parts`,
`mul_signed_parts`, `divrem_signed_parts`; the `BigInt` methods call them. Behaviour-preserving
edits made for provability: bit-or / shift-by-32 replaced by `+` / `*` / `%` where the bit ranges are
disjoint (`shl_limbs`, `shr_limbs`, `divrem_small`, D3/D4), the signed borrow arithmetic of D4 in
unsigned form, `add_into` replaced by `shift_limbs` + `add_mag` in Karatsuba, the `x == 0` row skip of
schoolbook multiplication dropped (a performance shortcut), `Vec::pop`-based `trim` replaced by a
copying `trim`. `cargo test --locked --lib bigint`: 35 passed (27 original `bigint::tests` tests,
6 new kernel tests, 2 other modules' tests matching the filter); the oracle test checks
**42,141 vectors** from Python big integers (the count is printed by the test and is not skipped).

## Mutation controls

`python3 proof/bigint/controls.py` applies deliberate bugs to a *copy* of the Rust and reports, per
mutant, whether the Rust tests fail and whether the re-extracted Lean proofs fail to build. Baseline
(no mutation) must pass both, and a planted `sorry` must make `audit.py` fail. Result of the last run:
see `proof/bigint/CONTROLS-RESULT.md` (reproduced below).

CONTROLS_PLACEHOLDER

## Commands to re-check

```sh
# toolchain (see proof/bigint/setup.sh and TOOLCHAIN.pins); Lean on PATH via LEAN_HOME
proof/bigint/regen.sh --extract-only     # Charon + Aeneas, fail if BigIntGen.lean is stale
proof/bigint/regen.sh --check            # + lake build of every proof module + obligations check + axiom audit
python3 proof/bigint/audit.py            # axiom audit alone (needs a built package)
python3 proof/bigint/controls.py         # mutation controls (about 1 hour)
CARGO_TARGET_DIR=... cargo test --locked --lib bigint   # 35 tests incl. the 42,141-vector oracle
```
