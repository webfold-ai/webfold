# exad: scaffold `webfold-exad` crate + mechanical guard

Lays down the `webfold-exad` library crate as a scaffold for the exa-d-class
derived-state engine. Empty of engine logic by owner decision: only the
crate skeleton, one trivial public item with a test, the standing-rule
policy in `webfold-exad/AGENTS.md`, and a self-contained mechanical guard
that fails the gate on a `serde_json` or `reqwest` import.

Operately-Task: **exad-spike-scaffold-webfold-exad-DcgfH3cOS6viIN8rNOOxjN**
Cross-refs: doc `BJERzHCTElqktM2fjIjw9A` (WEBFOLD-SEARCH architecture), doc
`DQNFcB79B2aZhu45ODmUJ` (CocoIndex Part 3b) §10.2.

## Arc Block

```
SCOPE:      new crate webfold-exad/ (Cargo.toml, src/lib.rs, AGENTS.md,
            tests/guard_no_banned_deps.rs) + root Cargo.toml [workspace]
            declaration. No engine logic, no new dependencies.
REGISTER:   standing-rule policy from Part 3b §10.2 (serde_json ban in our
            adapter code, reqwest ban, Rust-only, no new repos).
            Lance/LanceDB/lancedb are excluded (architecture doc §3:
            "iotalake is the storage; Lance is the format" — but the
            iotalake S3 gateway is the data plane this crate will talk
            to, and the CocoIndex adoption is still an open decision, so
            the scaffold must be dep-free).
REFERENCE:  Operately docs BJERzHCTElqktM2fjIjw9A §3 + DQNFcB79B2aZhu45ODmUJ
            §10.2 (read via projects-tas get_document).
GATE:       cargo check -p webfold-exad                              rc=0
            cargo clippy -p webfold-exad --all-targets -- -D warnings rc=0
            cargo test -p webfold-exad                               rc=0
            scripts/negative-control-exad.sh (4-step red->green)     rc=0
GRADE:      tested (cargo check/clippy/test) + measured (real red/green
            outputs from the build box, see below).
```

## Definition of Done (per the Operately task)

- [x] New crate `webfold-exad` added to the workspace (root `Cargo.toml`
      gains a `[workspace]` section with `members = [".", "webfold-exad"]`).
- [x] `cargo check -p webfold-exad` clean.
- [x] `cargo clippy -p webfold-exad --all-targets -- -D warnings` clean.
- [x] `webfold-exad/AGENTS.md` records the standing-rule policy.
- [x] Mechanical guard (`tests/guard_no_banned_deps.rs`) covers both
      `serde_json` and `reqwest` at the Cargo.toml *and* `use` layers.
- [x] Negative control red→green evidence below (4 steps, all on the build
      box via `~/.claude/bin/box-run`).

## Files

| File | Purpose |
|---|---|
| `Cargo.toml` | Workspace declaration, `members = [".", "webfold-exad"]`. |
| `webfold-exad/Cargo.toml` | Empty `[dependencies]` (dependency-free by owner decision). |
| `webfold-exad/src/lib.rs` | `scaffold_marker()` trivial public item + `AGENTS_POLICY` const + 2 unit tests. |
| `webfold-exad/AGENTS.md` | The standing-rule policy in human-readable form, with a §3 that explains the guard and §4 that is this scaffold's DoD. |
| `webfold-exad/tests/guard_no_banned_deps.rs` | The mechanical guard: 2 `#[test]`s, no external tools. |
| `scripts/negative-control-exad.sh` | 4-step red→green reproducer; safe (restores files at the end). |

## Gate evidence (build box, `~/.claude/bin/box-run`)

All three commands exit 0 against the new crate:

```
$ cargo check -p webfold-exad
    Checking webfold-exad v0.0.0 (.../exad-scaffold/webfold-exad)
    Finished `dev` profile [unoptimized] target(s) in 13.11s

$ cargo clippy -p webfold-exad --all-targets -- -D warnings
    Checking webfold-exad v0.0.0 (.../exad-scaffold/webfold-exad)
    Finished `dev` profile [unoptimized] target(s) in 15.71s
[clippy-rc]=0

$ cargo test -p webfold-exad
    Finished `test` profile [unoptimized] target(s) in 26.27s
     Running unittests src/lib.rs
running 2 tests
test tests::policy_constant_mentions_both_bans ... ok
test tests::scaffold_marker_is_non_empty_and_names_the_crate ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

     Running tests/guard_no_banned_deps.rs
running 2 tests
test cargo_toml_does_not_depend_on_banned_crates ... ok
test src_does_not_use_banned_crates ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
[test-rc]=0
```

## Negative control (4 steps, red→green)

The guard has two `#[test]`s so each step exercises exactly one of them.
The reproducer lives at `scripts/negative-control-exad.sh` and is
idempotent (restores `Cargo.toml` and `src/lib.rs` at the end).

### RED 1 — add `serde_json = "1.0"` to `Cargo.toml [dependencies]`

```
running 2 tests
test cargo_toml_does_not_depend_on_banned_crates ... FAILED
test src_does_not_use_banned_crates ... ok

---- cargo_toml_does_not_depend_on_banned_crates stdout ----
thread 'cargo_toml_does_not_depend_on_banned_crates' (3473981) panicked at webfold-exad/tests/guard_no_banned_deps.rs:169:5:
webfold-exad/AGENTS.md §2 bans ["serde_json", "reqwest"] from this crate's Cargo.toml dependencies; found violation(s) ["serde_json"] in /home/ctown-admin/factory/exad-scaffold/webfold-exad/Cargo.toml (declared deps: ["serde_json"])

test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
```

### RED 2 — keep `serde_json` in deps (so the lib compiles) + add `use serde_json as _serde_json_for_neg_control;` to `src/lib.rs`

The first guard test is still red (deps); the second guard test now also
fires (use):

```
running 2 tests
test cargo_toml_does_not_depend_on_banned_crates ... FAILED
test src_does_not_use_banned_crates ... FAILED

---- cargo_toml_does_not_depend_on_banned_crates stdout ----
thread 'cargo_toml_does_not_depend_on_banned_crates' (3474019) panicked at webfold-exad/tests/guard_no_banned_deps.rs:169:5:
webfold-exad/AGENTS.md §2 bans ["serde_json", "reqwest"] from this crate's Cargo.toml dependencies; found violation(s) ["serde_json"] in /home/ctown-admin/factory/exad-scaffold/webfold-exad/Cargo.toml (declared deps: ["serde_json"])

---- src_does_not_use_banned_crates stdout ----
thread 'src_does_not_use_banned_crates' (3474020) panicked at webfold-exad/tests/guard_no_banned_deps.rs:204:5:
webfold-exad/AGENTS.md §2 bans `use serde_json` and `use reqwest` from this crate's src/; found violation(s) [("/home/ctown-admin/factory/exad-scaffold/webfold-exad/src/lib.rs", "serde_json")] (scanned 1 file(s) under /home/ctown-admin/factory/exad-scaffold/webfold-exad/src)

test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out
```

### RED 3 — restore `src/lib.rs`, add `reqwest = { version = "0.12", default-features = false }` to `Cargo.toml [dependencies]`

```
running 2 tests
test cargo_toml_does_not_depend_on_banned_crates ... FAILED
test src_does_not_use_banned_crates ... ok

---- cargo_toml_does_not_depend_on_banned_crates stdout ----
thread 'cargo_toml_does_not_depend_on_banned_crates' (3474058) panicked at webfold-exad/tests/guard_no_banned_deps.rs:169:5:
webfold-exad/AGENTS.md §2 bans ["serde_json", "reqwest"] from this crate's Cargo.toml dependencies; found violation(s) ["reqwest"] in /home/ctown-admin/factory/exad-scaffold/webfold-exad/Cargo.toml (declared deps: ["reqwest"])

test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
```

### GREEN — restore both files (script confirms `on-disk files match originals`)

```
running 2 tests
test cargo_toml_does_not_depend_on_banned_crates ... ok
test src_does_not_use_banned_crates ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

## could-NOT-test list

- **Whole workspace build** — out of scope by build-box rules (limited
  disk; the rule is "build only `-p webfold-exad`"). The root `webfold`
  crate is unchanged apart from the workspace declaration, which
  `cargo metadata --no-deps` confirms lists both members cleanly.
- **`cargo deny check`** — the deny.toml at the repo root is unchanged by
  this PR; running it requires fetching the full webfold dependency tree,
  which is explicitly excluded by the build-box rules.
- **CI on the merge commit** — will be exercised by `Ptyktos/webfold`'s
  own CI, not from this box.
- **CocoIndex adoption** — the architecture doc §3 leaves this as an open
  decision (separate spike `cocoindex-exa-d-engine-spike`); the scaffold
  is explicitly dep-free and the policy in `AGENTS.md` §2 carves out the
  future owner decision so it cannot happen silently.
