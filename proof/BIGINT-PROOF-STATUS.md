# BigInt limb-kernel proofs: status

What this is: Lean 4 proofs about the **real** Rust in `src/cdp/pw/bigint.rs`, obtained by
extraction (Charon, then Aeneas `-backend lean`), not about a hand-written model. The crate
`proof/extract_bigint/` `#[path]`-includes `bigint.rs`; `proof/bigint/regen.sh` extracts and
`regen.sh --check` fails on drift between the Rust and the committed `proof/bigint/BigIntGen.lean`.

"PROVED" below means: the theorem checks in Lean 4.31.0 with no `sorry`, no `axiom` declared by this
package, and `proof/bigint/audit.py` finds only the three Lean core axioms
(`propext`, `Classical.choice`, `Quot.sound`) under it. The Aeneas library adds no axiom of its own
here (the audit walks every constant of the extraction and the proofs; the count is in `proof/bigint/AXIOMS.txt`). Anything else is marked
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
| Knuth D3 `qhat_estimate` | for a divisor of `n >= 2` limbs with top limb `>= 2^31` and a window `W < V * 2^32`: `W / V <= qhat <= W / V + 1`, `qhat < 2^32` (Knuth Theorem B + the two-limb test loop) | PROVED | `BigIntQhat` `qhat_estimate_spec` |
| `divrem_loop` (Knuth D2-D7 loop) | normalised `v` (`n >= 2` limbs, top limb `>= 2^31`), `val u < val v * 2^(32 (m+1))`: returns `(q, u')` with `val u = val q * val v + val u'`, `val u' < val v`; each iteration from `qhat_estimate_spec`, `mul_sub_spec`, `add_back_spec` | PROVED | `BigIntDivrem` `divrem_loop_spec` |
| `divrem_knuth`, `divrem_ge`, `divrem_one` (normalise, loop, un-normalise) | for trimmed `a >= b > 0`: `val a = val q * val b + val r`, `r < val b`, both trimmed | PROVED | `BigIntDivMag` `divrem_knuth_spec`, `divrem_ge_spec`, `divrem_one_spec` |
| `divrem_mag` (Knuth D whole) | `0 < val b`: `val a = val q * val b + val r`, `val r < val b`, `q`, `r` trimmed | PROVED (needs `a.len + b.len <= 2^30`) | `BigIntDivMag` `divrem_mag_spec` |
| `divrem_signed_parts` (`div`/`rem`) | truncating `sval q = Int.tdiv`, `sval r = Int.tmod` of the denoted integers, normalised | PROVED (needs `0 < val b`, `a.len + b.len <= 2^30`) | `BigIntDivMag` `divrem_signed_parts_spec` (the hypothesis-form `BigIntSign` `divrem_signed_parts_of_divrem_mag` is kept as a lemma) |
| `cmp_signed_parts` | on normalised pairs (zero is not negative) the returned `Ordering` is the order of `sval a` and `sval b` over Z | PROVED | `BigIntSignCmp` `cmp_signed_parts_spec` |
| `digit_value`, `digit_char` | `digit_value b radix` is the value of `0-9a-zA-Z` when below `radix`, else `None` (spec `digr` is independent of the Rust); `digit_char d` (`d < 36`) is `'0'+d` / `'a'+d-10` | PROVED | `BigIntParse` `digit_value_spec`, `digit_char_spec` |
| `digits_valid`, `zero_prefix` | `digits_valid` is true exactly when every byte is a digit below `radix`; `zero_prefix` is a prefix of `'0'` bytes followed by a non-`'0'` byte or the end | PROVED | `BigIntParse` `digits_valid_spec`, `zero_prefix_spec` |
| `chunk_for` | for `2 <= radix`: `(p, k)` with `p = radix^k`, `p <= 2^32-1 < p * radix` (largest power fitting a limb) | PROVED | `BigIntParse` `chunk_for_spec` |
| `group_value` | for `radix^take <= 2^32-1`, `pos + take <= len`: `Some (v, c)` with the digits valid, `v` their base-`radix` value and `c = radix^take`; `None` exactly when a digit is invalid | PROVED | `BigIntParseMag` `group_value_spec` (loop: `BigIntParse` `group_value_loop_spec`) |
| `parse_mag` | for `2 <= radix`, `0 < k`, `radix^k <= 2^32-1`, `cap_bits + 32 < 2^32`: `Ok m` gives all digits valid, `val m = ` the digit-string value, `m.len * 32 <= cap_bits`; `Syntax` gives a non-digit byte; `TooLarge` gives a valid prefix (the cap test itself is the Rust `len * 32 > cap_bits`, not re-characterised by value) | PROVED | `BigIntParseMag` `parse_mag_spec` |
| `to_groups`, `push_group_digits`, `groups_digits_le` | little-endian base-`chunk` groups of a magnitude (each `< chunk`, value preserved); the `k` low lowercase digits of a group, zero padded; all groups' digits concatenated | PROVED (needs `mag.len <= 2^20` limbs) | `BigIntFormat` `to_groups_spec`, `push_group_digits_spec`, `groups_digits_le_spec` |
| `format_digits` | for `2 <= radix <= 36`, `mag.len <= 2^20`: lowercase digit characters, `valB radix out = val mag`, no leading `'0'`, and zero gives the empty string | PROVED | `BigIntFormat` `format_digits_spec` |
| `BigInt::parse`, `parse_js_literal` (sign, radix check, whitespace trim, prefixes, the `log2` early `TooLarge` bound, the final `bit_length` check), `to_string_radix`/`format_radix` (zero, sign, the power-of-two radix path via `take64`, `String` conversion) | | NOT PROVED: the wrappers are not extracted (they use `&str`, `char`/`f64` and `String`); only the kernels above are | |
| bitwise `&` `\|` `^`, `~`, two's complement (`twos`, `from_twos`, `bitwise`), `as_int_n`/`as_uint_n`, `pow`, `BigInt`-level `shl`/`shr` (sign, `lost_bits`, `take64`), `to_f64`/`from_f64`/`cmp_f64`, the `MAX_BITS` size checks (`bounded`, `bit_length`, `low_ones`) | | NOT PROVED, NOT EXTRACTED: see "Why bitwise, pow and f64 are not proved" below | |

## Why bitwise, `pow`, f64 and the `MAX_BITS` guards are not proved

They were assessed, not proved. Facts, not excuses:

* `bitwise` takes an `impl Fn(u32, u32) -> u32` and `twos` / `from_twos` use `Vec::resize` and
  `iter_mut`; extracting them means first restating them as slice kernels with `while` loops and one
  kernel per operator, like the other kernels in this package. That edit changes `bigint.rs`, so it
  needs the Charon extraction to be re-run.
* `to_f64`, `from_f64`, `cmp_f64` use `f64` bit manipulation (`to_bits`, `powi`, rounding to nearest
  even); the pinned Aeneas Lean library has no float type at all (a search of the release finds none).
* The size guards (`bounded`, `bit_length`, `low_ones`, the `(bl - 1).saturating_mul(e)` test in
  `pow`) are `u64`/`usize` arithmetic on `BigInt` fields that sit outside the extracted kernels.
* The proofs of two's-complement identities (`sval (a & b) = Int.land (sval a) (sval b)`) need a
  limb-wise bit theory that this package does not have yet (it is a new multi-hundred-line development,
  not a restatement of an existing lemma).
* In the machine that produced this revision the pinned Charon toolchain (`nightly-2026-08-18`) was
  not installed and could not be installed (about 700 MB on a disk with less than 1 GB free), so no
  new Rust could be re-extracted here: `regen.sh --check` (extraction drift) was **not re-run** for this
  revision. `BigIntGen.lean` was produced by the last full `regen.sh` run (commit `0ae6d5e`, the same
  commit that last touched `bigint.rs`); a source-line cross-check of all 48 top-level extracted
  definitions against `bigint.rs` found no mismatch. This is evidence, not the drift check.

For these operations the guarantee remains the unit tests and the 42,141-vector Python-integer oracle,
and the JS parity set (`exprs-bigint.json`).

## Verification of this revision

| check | result |
|---|---|
| `lake build` (all 18 roots, Lean 4.31.0) | passed, 1722 jobs, after rebasing on `origin/main` |
| `python3 proof/bigint/audit.py` | PASS: only `propext`, `Classical.choice`, `Quot.sound`; no `sorryAx`; 2,184 constants |
| `sorry` / `native_decide` / `axiom` in `proof/bigint/*.lean` (apart from `BigIntGen.lean`) | none |
| `cargo test --release --lib bigint` (before the rebase; `bigint.rs` is unchanged by it) | 35 passed, 0 failed (incl. the 42,141-vector oracle) |
| JS parity `exprs-bigint.json`, webfold release binary vs Chrome | 388/388 (Chrome 388/388) |
| `regen.sh --check` (Charon drift check) | NOT RUN: pinned `nightly-2026-08-18` not installed here; line cross-check only (see above) |
| mutation controls | Part 1 earlier real run, Part 2 Lean-level for this revision (see above) |
| `cargo`/`check.sh` on current `main` | NOT RUN: `main` now pins the private `kleis` dependency, which cannot be fetched here |

## Axioms

`audit.py` result (`proof/bigint/AXIOMS.txt`): every audited constant depends only on a subset of
`{propext, Classical.choice, Quot.sound}`. No `sorryAx`, no `Lean.ofReduceBool`/`native_decide`, no
`axiom` or `opaque` in the extraction (`regen.sh` greps the generated file), no boundary axioms. The
audit fails closed on any other axiom, on a `sorry` token in a proof file, and on a headline theorem
that is missing. Every `BigInt*.lean` module is in the audited build; there is no file of unproved statements any more.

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

The file has two parts. Part 1 (Rust mutants, real Charon re-extraction, including the five Knuth D
mutants, all caught by the proofs) was produced on a machine that had the pinned toolchain and was not
re-run for this revision. Part 2 (six mutants of the parse/format kernels) was run for this revision in
`--lean-level` mode: the bug is applied to the Rust copy (tests really run) and by hand to the
generated `BigIntGen.lean` copy (the Lean build really runs), because Charon could not run here. All six
fail the Lean build and the Rust tests.

## Commands to re-check

```sh
# toolchain (see proof/bigint/setup.sh and TOOLCHAIN.pins); Lean on PATH via LEAN_HOME
proof/bigint/regen.sh --extract-only     # Charon + Aeneas, fail if BigIntGen.lean is stale
proof/bigint/regen.sh --check            # + lake build of every proof module + obligations check + axiom audit
python3 proof/bigint/audit.py            # axiom audit alone (needs a built package)
python3 proof/bigint/controls.py         # mutation controls, Rust mutants re-extracted (about 1 hour)
python3 proof/bigint/controls.py --lean-level   # parse/format mutants without Charon (about 1 hour)
CARGO_TARGET_DIR=... cargo test --locked --lib bigint   # 35 tests incl. the 42,141-vector oracle (main now needs the private `kleis` dependency)
```
