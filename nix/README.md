# nix/: reproducible Crane builds for webfold

This reuses the `tas-nix-build` layer from Tasmanian-Cloud/hosting-runtime (`nix/`, Crane flake).
`lib/toolchain.nix`, `lib/pipeline.nix` (minus its unused `slice` function), `scripts/repro-check.sh` and `scripts/pin-input.sh` are vendored,
each with its source commit (c6bda8e) in the header. Change behaviour in hosting-runtime and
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

## Private dependencies

All seven git sources in `Cargo.lock` (wirefold, apeiron, transcode, superdocuments (also the calamine member), ruler,
relayfold, iotadb (kleis)) are private repositories. transport is a git dependency (webfold-ai/transport), not a vendored copy. `flake.nix` declares each as an input pinned by `rev=`
equal to the revision in `Cargo.lock`, and `lib/pipeline.nix` refuses to evaluate if one is missing or at a
different rev. Build-time vendoring therefore never touches the network or a credential.

To lock them, on a machine with read access (see `scripts/pin-input.sh` for the exact, credential-free
procedure; it checks the checkout's rev and lets Nix verify the narHash):

```sh
for i in wirefold apeiron transcode superdocuments ruler relayfold iotadb; do
  nix/scripts/pin-input.sh "$i" ~/src/"$i"   # a checkout at the rev named in flake.nix
done
```

When a rev in `Cargo.toml`/`Cargo.lock` changes, change the matching `rev=` in `flake.nix` and re-pin.

## Status: not yet built

This layer was written in a session that has no read access to those seven repositories, so
`flake.lock` is absent and **nothing here has been evaluated end to end, built, or gated**. What was checked:
the flake and the vendored library parse, and the inputs, revs and binary names were taken from `Cargo.lock`
and `Cargo.toml`. Expect the first real run to find things (this is what the same layer found in AT-SPI2-cua:
fmt drift, unreviewed advisories, broken doc links). Known to look at first:

- `build.rs` shells out to `git`; in the sandbox there is no `.git`, so the build metadata falls back to its
  "unknown" path (check that `webfold doctor` output is acceptable for a release build).
- The `test` gate runs the whole suite in the sandbox without network; tests that need it will fail and must be
  gated by feature or marked, not skipped silently.
- `deny.toml`'s `[bans]`/`[sources]` have not been run against the Nix vendor layout.
