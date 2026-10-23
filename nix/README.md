# nix/: reproducible Crane builds for webfold

This reuses the `tas-nix-build` layer from Tasmanian-Cloud/hosting-runtime (`nix/`, Crane flake).
`lib/toolchain.nix`, `scripts/repro-check.sh` and `scripts/pin-input.sh` are vendored **unchanged** from
hosting-runtime @ c6bda8e. `lib/pipeline.nix` is the one exception: it carries Tasmanian-Cloud/hosting-runtime#72
(`gitInputs` keyed by `"<url>#<rev>"`, needed because this lock has `Ptyktos/hashtrinity` at two revisions); its
header names that commit. Re-vendor it from `main` once #72 merges. Change behaviour in hosting-runtime and
re-vendor; do not fork it here. `rust-toolchain.toml` pins the compiler (1.97.0); the flake reads it, so
rustup and Nix cannot disagree. (CI's `dtolnay/rust-toolchain@stable` floats; moving it to the same pin is a
separate change.)

```sh
nix build ./nix#webfold ./nix#webfold-mcp ./nix#webfold-scanner     # also flaresolverr, bench, dev-search-bench
nix build ./nix#sbom                                                 # CycloneDX
nix build ./nix#checks.x86_64-linux.webfold-{fmt,clippy,test,doc,deny,audit}   # one derivation per gate
nix/scripts/repro-check.sh ./nix#webfold                             # rebuild twice, compare bytes
```

The audit gate ignores exactly the advisories in `deny.toml` (one reviewed list; `.cargo/audit.toml` is kept
identical to it by the repo's existing rule).

## Dependencies and the flake inputs

Every git source in `Cargo.lock` has a flake input at the same revision, and `lib/pipeline.nix` refuses to evaluate if
one is missing or at a different rev, so vendoring never touches the network or a credential. The sources are
`transport`, `transcode`, `superdocuments`, `ruler`, `relayfold`, `calamine-apeiron`, and `hashtrinity` twice:

- `hashtrinity` at 2c36b99 is the `hashtrinity` crate;
- `hashtrinity-apeiron` at 255ca30 is the `apeiron` crate. `Ptyktos/apeiron` is retired; the crate lives on
  hashtrinity's `apeiron` branch (Apache-2.0 at 255ca30, where the old pin carried a GPL-3.0 LICENSE), and
  `Cargo.toml` redirects the old source with a `[patch]`.

When a rev in `Cargo.toml`/`Cargo.lock` changes, change the matching `rev=` in `flake.nix`, check out that rev, and
re-lock the input from the checkout (`scripts/pin-input.sh <input> <checkout>`, or one `nix flake lock
--override-input ...` per changed input; then restore the real `url` in `flake.lock` and drop the local `ref`).
Nix verifies the narHash on every build, so a wrong checkout fails closed.

## Source

The flake source is every git-tracked file (18 MB) plus what `ci.yml` adds before it builds: `webfold-bench`'s
`benchmarks/` and `bench/` at the pin in `tools/webfold/link_bench.sh` (a locked input, same rev), and the review
evidence unpacked with `tools/webfold/review_bundle.py --materialize`. Keep the two `webfold-bench` revisions identical.

## Results (x86_64-linux)

All six gates pass in the sandbox, as do the six binaries and the SBOM; `repro-check.sh ./nix#webfold` rebuilds the
binary byte for byte. Running the gates found real things, fixed in this PR:

- **audit**: rustls 0.23.45 and rustls-webpki 0.103.15 (RUSTSEC-2026-0346/-0347/-0348/-0349/-0382) are bumped; the zip
  extraction advisories (-0367/-0368/-0369) are cleared by zip 9 everywhere, which needed fixes in
  superdocuments and calamine-apeiron (open PRs there); `unsafe-libyaml` (unmaintained, via `serde_yaml`) is ignored in
  `deny.toml` and `.cargo/audit.toml` with a reason.
- **deny**: apeiron's GPL-3.0 exception is gone (see above), and transcode was unlicensed (its pin now carries MIT
  metadata, Ptyktos/transcode#3).
- **vendoring**: `superdocuments` declared `apeiron` as `path = "/home/ctown/orca/apeiron"`, so `cargo metadata` failed
  on it and crane silently vendored nothing. Fixed in superdocuments (open PR).
- **doc**: 36 rustdoc errors (links to private items, unresolved links, bare URLs), comments only.
- **test**: `fixtures/render/golden.txt` was stale (written Oct 9; the Oct 12 and 14 kerning commits changed text
  rendering), so `golden_hashes_match` failed on `main`. Regenerated; the hash is identical in the sandbox and a plain
  `cargo run`.

## What the `test` gate does not run

29 tests are excluded by name in `flake.nix` (`sandboxSkips`), because the hermetic sandbox cannot run them. `ci.yml`
still runs every one; nothing is ignored or deleted in the source.

| group | tests | why the sandbox cannot run them |
|---|---|---|
| `chromeTests` | 22 (`browser_acquisition_review`) | spawn Chrome at the hard-coded default `/opt/google/chrome/chrome` |
| `ipv6Tests` | 4 (`cli_acquisition_review`) | bind `[::1]`; the sandbox has no IPv6 |
| `networkTests` | 1 (`ssl_chain`) | a real TLS handshake with example.com |
| `timingTests` | 2 (`a11y_realworld_smoke`, `real_world_stress`) | wall-clock limits of 20 s and 100 ms, missed 2-3x by this builder |

The Chrome tests would run in Nix if the default executable were overridable (for example `WEBFOLD_BROWSER`) and
Chromium were an input; that is a product change, so it is not done here.

## Notes

- `build.rs` shells out to `git`; in the sandbox there is no `.git`, so `webfold doctor` reports the build revision as
  unknown for Nix builds.
- `rust-toolchain.toml` pins 1.97.0 and overrides CI's floating `dtolnay/rust-toolchain@stable` for any `cargo` run in
  the repository.
