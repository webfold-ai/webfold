import Lake
open Lake DSL

package workersLifecycle where
  leanOptions := #[⟨`autoImplicit, false⟩, ⟨`warningAsError, true⟩]

-- Same production extraction and Constructive carrier as the parent proof package;
-- this finite slice needs no Aeneas/mathlib library dependencies at build time.
@[default_target]
lean_lib WorkersLifecycle where
  srcDir := ".."
  roots := #[`Constructive, `WorkersMath, `WorkersProofs, `WorkersAudit]
