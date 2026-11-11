# webfold-exad: working agreement

Scaffold crate for the exa-d-class derived-state engine. Lives under the
`webfold` workspace at `webfold-exad/`. Empty of engine logic by owner
decision — the crate exists only to fix the layout, the policy, and the
mechanical enforcement before any adapter code lands.

Cross-reference: Part 3b §10.2 of the WEBFOLD-SEARCH architecture doc
records the owner decisions this file codifies.

---

## 1 · Purpose & Scope

### 1.1 What this crate is

`webfold-exad` is the future home of the declarative derived-state engine
described in the WEBFOLD-SEARCH architecture doc (Part 3b §8, §9). Today it
ships only:

* the crate skeleton (`Cargo.toml`, `src/lib.rs`),
* one trivial public item (`scaffold_marker`) with a unit test,
* the standing-rule policy (this file, mirrored as a string constant in
  `src/lib.rs::AGENTS_POLICY` so the gate can assert it), and
* a mechanical guard test (`tests/guard_no_banned_deps.rs`) that fails the
  gate on a `serde_json` or `reqwest` import.

When the engine code starts to land, it extends this crate in reviewable
diffs against the same `[dependencies]` table, the same `src/` tree, and
the same guard.

### 1.2 What this crate is NOT

* Not a fork of CocoIndex, not a wrapper around the CocoIndex SDK, and not
  an opinion on the CocoIndex adoption decision. That decision is the
  separate spike `cocoindex-exa-d-engine-spike` and is still open as of
  2026-10-06.
* Not a Lance / LanceDB / `lancedb` adapter. Lance is the columnar format
  for the data plane (architecture doc §3) but is not in this scaffold's
  dependency tree. The iotalake S3 gateway, not Lance, is the data plane
  the engine talks to.
* Not a place for serde_json or reqwest. See §2 below.

### 1.3 Layering

The crate has no layer of its own today. When adapter code lands, it must
sit at the same level as `webfold`'s `L3` (application protocols &
crawling) — it consumes `webfold`'s `L0..L2` outputs and writes to iotaDB
via the existing Ptyktos/transport network stack. The mechanical guard in
§3 enforces the boundary at the dependency level.

---

## 2 · Standing owner rules (the policy)

These are owner rules, not engineering preferences. They come from Part 3b
§10.2 of the WEBFOLD-SEARCH architecture doc and from the architecture
doc's resolved-contradictions register (§11.10, "Rust-only (R3) versus
CocoIndex … only the Rust crates may enter the product path").

1. **No `serde_json` in this crate's adapter code.** The Ptyktos substrate
   replaces `serde_json` with `hashtrinity` for in-process JSON. Adding
   `serde_json` here would re-introduce a second SourceId for a codec the
   workspace already owns. CocoIndex's connector code uses `serde_json`
   internally, but that is upstream and does not enter our adapter code.

   **Adoption carve-out (owner decision, recorded):** if the owner later
   adopts CocoIndex, its own `serde_json` dependency would enter the
   tree transitively. That is an explicit owner decision recorded in
   Part 3b §10.2 (decision 2) — not something this crate may do silently.
   Until that owner decision is taken, the guard in §3 keeps the crate
   free of `serde_json` at both the Cargo.toml and `use` level.

2. **No `reqwest` in this crate's adapter code.** Ptyktos/transport
   replaces `reqwest` as the HTTP client. Same shape as the `serde_json`
   rule: the ban applies to *our* code; CocoIndex's SDK may use `reqwest`
   internally if the owner later adopts it, and that is a separate
   owner decision (Part 3b §10.2, decision 3).

3. **Rust only.** No Python in the product path. This is a Ptyktos
   substrate crate; the workspace's R3 rule applies (architecture doc
   §11.10). If a future adapter needs an FFI bridge, the bridge lives in
   its own crate with its own `AGENTS.md` and its own guard, not here.

4. **No new repos.** This crate lives under the existing `webfold-ai/webfold`
   repo. Any new repo would have to clear the R7 rule
   ("no forks without a named line forcing one") and the architecture
   doc's §11 resolution that new repos need a documented purpose — neither
   applies to this scaffold.

These four rules are also mirrored, in a compressed form, in the
`AGENTS_POLICY` constant in `src/lib.rs`. The mechanical guard in §3
verifies that the human-readable text here and the constant stay in sync.

---

## 3 · Mechanical enforcement

The policy in §2 is enforced inside this crate's own test suite. No
external tool is required to run the gate; the test runs as part of
`cargo test -p webfold-exad`.

### 3.1 What the guard does

`tests/guard_no_banned_deps.rs` reads this crate's `Cargo.toml` and walks
this crate's `src/` tree. It fails if any of the following appear:

* a `serde_json` or `reqwest` entry under the `[dependencies]`,
  `[dev-dependencies]`, or `[build-dependencies]` table of this crate's
  `Cargo.toml`;
* a `use serde_json` or `use reqwest` declaration under this crate's
  `src/` (the guard walks the tree, including nested modules, so a
  `mod foo { use serde_json; }` inside `src/foo.rs` is also caught).

The guard runs as a regular `#[test]` and is run by
`cargo test -p webfold-exad`. It is the only test that has to run for the
gate to be meaningful; the smoke tests in `src/lib.rs` keep the trivial
public item honest.

### 3.2 Verifying the guard

```bash
cargo test -p webfold-exad --test guard_no_banned_deps
```

The test prints the path of the offending file or table on failure, with
a message naming the ban. A positive run (no violations) exits 0 and
prints nothing.

### 3.3 Why a self-test, not cargo-deny or clippy disallowed-types

Both `cargo-deny` and clippy's `disallowed-types` were considered and
rejected for this scaffold:

* `cargo-deny`'s `bans` table is a workspace-level rule. Adding a
  crate-level `bans` entry that fires on this crate's own dependencies
  but not on the rest of the workspace is not how `cargo-deny` is
  designed to be used, and the cost of getting the configuration wrong
  is a green gate that should be red.
* clippy's `disallowed-types` lint lives in a `clippy.toml` file and is
  workspace-wide by default. A crate-scoped clippy rule is not
  ergonomically supported.

A crate-local test that reads its own `Cargo.toml` and walks its own
`src/` is small, dependency-free, and gives a clear failure message. If
the repo later adopts a `disallowed-types` configuration, this guard
can be retired in favour of the workspace lint; the policy in §2 stays.

### 3.4 Negative control

A green-then-red-then-green verification of the guard is part of the
scaffold's DoD (Operately task `exad-spike-scaffold-webfold-exad-DcgfH3cOS6viIN8rNOOxjN`).
The control is run on the build box (`~/.claude/bin/box-run`):

1. Add `serde_json = "1"` to this crate's `[dependencies]` and run
   `cargo test -p webfold-exad --test guard_no_banned_deps` — must be RED.
2. Restore the table and add `use serde_json;` at the top of `src/lib.rs`,
   then re-run the test — must be RED.
3. Restore `src/lib.rs` and add `reqwest = "0.12"` to `[dependencies]`,
   then re-run the test — must be RED.
4. Restore the table — must be GREEN.

The three failing outputs are pasted into the PR description as the
negative-control evidence.

---

## 4 · Definition of Done for this scaffold

* `cargo check -p webfold-exad` exits 0.
* `cargo clippy -p webfold-exad --all-targets -- -D warnings` exits 0.
* `cargo test -p webfold-exad` exits 0 (smoke tests + the guard).
* The negative control in §3.4 has been run on the build box and the
  red→green transitions are recorded in the PR description.
* This `AGENTS.md` is checked in, and `src/lib.rs::AGENTS_POLICY` matches
  the text in §2.

The crate is then ready for the first real adapter commit, which will
extend the same surface under the same guard.
