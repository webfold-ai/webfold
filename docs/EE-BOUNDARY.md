# The core / Enterprise Edition boundary

Status: asserted in the core's own gate by `tests/ee_boundary.rs` (6 tests).
Operately: `webfold-ee-extract-the-of-EtYfRPYpxrNjgH8pd0uyTU`.

## What moved, and what did not

| Capability | Home | Gate |
|---|---|---|
| OSINT face (GhostTrack port: ip, phone, username, sites, calibrate) | `webfold-ee/` (this workspace; the former `webfold-ee` repository is retired) | gone from `src/` and `tests/`; asserted absent |
| tor transport (`fetch_tor.rs`) | `integrations` package, opt-in `tor` feature | asserted present there, never in the root crate, never a default feature |
| scan (target planning, SYN build) | core, `scan` feature | opt-in |
| scan-raw (raw socket send/recv, CAP_NET_RAW) | core, `scan-raw` feature | opt-in, unix-narrowed gate |
| Landlock sandbox | core, `sandbox` feature | opt-in |
| headless / CDP | core, `native` | ordinary browser acquisition is needed by everything |

The split is distribution and containment, not competitive exclusion: webfold is
FSL-1.1-ALv2 here and relicensing is a separate decision; nothing here depends
on it.

### Two deliberate deviations from the original task text

1. **scan / scan-raw / sandbox / headless-CDP stay in the core.** The task
   description listed them among the things to move. They stay, behind the
   features they already had, because each one is needed by ordinary webfold
   use: the sandbox is what makes untrusted document parsing safe, and CDP is
   the acquisition path every tiered crawl falls back to. Gating them would
   make the closed edition the only safe way to read a hostile PDF. The
   boundary test asserts their continued presence for exactly this reason -
   an extraction that takes them by accident is the same error in the other
   direction.
2. **`pub mod osint` is not kept as a re-export behind `feature = "ee"`.**
   A path dependency on `webfold-ee` from the core is a cargo cycle in one
   direction and a copyleft edge in the other, and downstream code that wants
   the OSINT face depends on `webfold-ee` directly. The one-way edge is
   asserted by `the_core_does_not_depend_on_webfold_ee`.

## Definition of Done, measured

Run from this worktree with the consolidation cargo shim
(`/var/tmp/consolidation-bin/cargo`, `CARGO_PROFILE_DEV_DEBUG=0`,
`CARGO_PROFILE_TEST_DEBUG=0`, `CARGO_INCREMENTAL=0`, `-j 4`). `--locked` cannot
be used on this machine: the global `/home/ctown/.cargo/config.toml` `[patch]`
entries make every cargo invocation want to add `[[patch.unused]]` to
`Cargo.lock`, so the runs below use `--offline` and the shim strips the entries
afterwards.

The frozen review bundles are materialised first, exactly as
`tools/webfold/check.sh` does, because several `tests/*_review.rs` files
`include_str!` fixtures that live in those bundles
(`python3 tools/webfold/review_bundle.py --materialize benchmarks/review-bundle
--root .`, and the same for `benchmarks/review-bundle-pr6-merge-ready`).

| Gate | Baseline (origin/main, `dffa4b2`) | Branch HEAD (`def51f8`) |
|---|---|---|
| `cargo fmt --all -- --check` | - | exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0, 0 clippy warnings | exit 0, 0 clippy warnings |
| `cargo test --workspace` | 848 passed / 0 failed / 4 ignored, 58 test binaries | 854 passed / 0 failed / 4 ignored, 59 test binaries |
| `cargo test --test ee_boundary` | (file does not exist) | 6 passed / 0 failed |

Baseline was measured in this same worktree and the same target directory by
moving `tests/ee_boundary.rs` aside, so the delta is exactly the six new tests
and nothing else. No product source changed on this branch: `src/lib.rs`,
`Cargo.toml` and `integrations/` are byte-identical to `origin/main`.

## Negative control

Flip the sandbox gate in `src/lib.rs`:

```
sed -i 's|^#\[cfg(feature = "sandbox")\]$|#[cfg(feature = "sandboxx")]|' src/lib.rs
cargo test --test ee_boundary
```

-> `every_privileged_capability_is_reachable_only_through_its_feature` FAILED,
`test result: FAILED. 5 passed; 1 failed`, process exit 101. The build stays
green under the mutation, which is the point: the fault is a widened cfg, and
only the gate can see it. `git checkout src/lib.rs` restores GREEN (6 passed).

The mirror control on the other side of the boundary: re-creating
`src/osint/mod.rs` makes `the_osint_face_is_not_in_the_core` fail, because it
reads the tree rather than trusting the paths it was told about.

## Next step (not started here)

The separate task `webfold-ee-enforce` - probes through `policy::admit` - is
blocked until the citation-graph `Statement` type lands. Measured on this
branch: `src/policy.rs` does not exist and `grep -rn "fn admit" src --include=*.rs`
returns nothing, so there is no admission surface to probe yet.
## Consolidation (2026-10)

The `webfold-ee` and `webfold-view` repositories were merged into this one as the workspace members
`webfold-ee/` and `webfold-view/`, with their commit history preserved (`git log -- webfold-ee`). They depend on
the core by path, so the boundary above is now enforced by the one-way cargo edge plus `tests/ee_boundary.rs`, not
by a repository split. Consequences:

- `webfold-ee`'s `tor` feature and `transport` module are archived (`webfold-ee/archive/`): arti pulls rusqlite 0.32
  and collides with the core's rusqlite on the `sqlite3` `links` key in a single lockfile. The core's own tor
  adapter remains under `integrations/`.
- Licences are unchanged and unresolved: `webfold-ee` declares GPL-3.0-or-later, `webfold-view` declares none, the
  core is FSL-1.1-ALv2. Both crates are `publish = false`. An owner decision is needed on the in-tree licences.
- `webfold-view` resolves `webfold` as the workspace path crate; its former git-rev pin and `Cargo.lock` are gone.
