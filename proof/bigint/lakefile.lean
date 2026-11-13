import Lake
open Lake DSL

package bigintProof where
  leanOptions := #[
    { name := `autoImplicit, value := false },
    { name := `linter.style.nameCheck, value := false }
  ]

-- Aeneas's Lean backend (pinned release `nightly-2026.09.09-505b6ca`), unmodified. `regen.sh`
-- points the `aeneas-backend` link at `$AENEAS_HOME/backends/lean`.
require aeneas from "aeneas-backend"

@[default_target]
lean_lib BigIntProofs where
  roots := #[`BigIntGen, `BigIntVal, `BigIntBasic, `BigIntAddSub, `BigIntMul, `BigIntShift, `BigIntDivSmall, `BigIntKaratsuba, `BigIntSign, `BigIntKnuth, `BigIntQhat, `BigIntDivrem, `BigIntDivMag, `BigIntParse, `BigIntParseMag, `BigIntFormat, `BigIntSignCmp]
