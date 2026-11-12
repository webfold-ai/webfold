//! Extraction root for Charon/Aeneas.
//!
//! A development-only translation unit, not a crate of the webfold workspace. It includes the REAL
//! `src/cdp/pw/bigint.rs` by `#[path]`, so the extracted limb kernels are the code that runs.
//! The kernels are free functions over `&[u32]` / `Vec<u32>`, so no wrapper is needed: `regen.sh`
//! passes them to Charon as `--start-from crate::bigint::<kernel>` roots. Nothing here restates a
//! formula.
//!
//! Regenerate with `proof/bigint/regen.sh`.

#[path = "../../src/cdp/pw/bigint.rs"]
#[allow(dead_code)]
pub mod bigint;
