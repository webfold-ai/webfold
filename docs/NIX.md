# Building webfold with Nix (tas-nix-build)

`flake.nix` builds the Rust parts of this repository on the Tasmanian Cloud build layer
(`Tasmanian-Cloud/hosting-runtime`, `nix/`; design `docs/tas-nix-build.md` there): the four product binaries, an SBOM,
reproducible OCI images and the six gates, with every dependency pinned by rev and narHash.

**Out of scope here:** `computesdk-webfold/` and `compat/` (TypeScript), `proof/` and `webfold-dag/proof` (Lean 4,
`lake`), `tools/` (Python and the separate `tools/corpus_review` crate), and the development binaries `bench` and
`dev-search-bench`. AGENTS.md's own harness (`tools/webfold/check.sh`, `controls.sh`) is unchanged and still the
acceptance gate; Nix does not replace it.

## Commands

```sh
nix build .#webfold .#webfold-mcp .#flaresolverr .#webfold-scanner
nix build .#webfold-sbom                         # CycloneDX 1.5 (webfold, webfold-exad)
nix build .#webfold-oci-layout .#webfold-mcp-oci-layout   # manifest digest = index.json
nix build .#checks.x86_64-linux.webfold-fmt      # one gate: fmt clippy test doc deny audit
nix flake check                                  # all six
nix run .#repro-check -- .#webfold               # build twice, compare byte for byte
```

Only git-tracked files are visible to Nix: `git add` new files first. Builders need `sandbox = true`,
`sandbox-fallback = false`, Nix >= 2.34.5. Cold build of the dependency set: about 25 minutes on 4 CPUs.

## What was changed to make it build, and why

No source file, `Cargo.toml` or `Cargo.lock` was edited. `flake.nix`, `flake.lock` and this file were added.

- The git sources of `Cargo.lock` are flake inputs pinned by rev and narHash (`hashtrinity`, `relayfold`, `ruler`,
  `superdocuments`, `transcode`, `transport`, and `apeiron`, which is the `apeiron` branch of Ptyktos/hashtrinity
  because Ptyktos/apeiron is gone). The lock names hashtrinity at two revs, so the second is keyed `"<url>#<rev>"`
  in `gitInputs` (needs hosting-runtime#73). `rustChannel = "1.99.0"` (no
  `rust-toolchain.toml`; CI uses `stable`). `cleanSource = false`: the tests read `fixtures/`, `tests/**`, `assets/`
  at run time. Policy `deny.toml` is the repository's own (valid TOML; its `[sources.allow-org]` covers the inputs).
- Three pipelines are composed because of tas-nix defect 06 (a `--workspace` in `cargoExtraArgs` breaks the doc
  gate): binaries/SBOM/images/clippy/fmt/deny/audit with `--locked --workspace` (AGENTS.md section 6), `doc` with
  the defaults, `test` with `--lib --bins` plus the integration tests that can be built (F1).
- One `TEMPORARY` input wrapper in `flake.nix`, for tas-nix defect 02 (below): the same tree at the same rev with
  one path made loadable. (The defect-07 wrapper is gone: superdocuments@3eaa826 has no path dependency.)
- `crateNativeBuildInputs = [ curl ]`: `src/headless.rs` shells out to `curl`; its test blocks forever on a loopback
  listener when `curl` is missing. The two OCI images carry `curl` and the CA bundle for the same reason.
- `testSkip` (28 tests, reasons at the call site): no Chromium (22 in `tests/browser_acquisition_review.rs`), no
  trust store / internet (`ssl_chain`), no IPv6 loopback (4 in `tests/cli_acquisition_review.rs`), a 100 ms
  wall-clock assertion (`real_world_stress`). They stay in the repository's own harness.
- The images' licence label is `FSL-1.1-ALv2` (the library's default is AGPL).

## Results (2026-10-23, x86_64-linux, Nix 2.34.6; refreshed on top of webfold#108)

| Item | Result |
|---|---|
| binaries `webfold`, `webfold-mcp`, `flaresolverr`, `webfold-scanner` | build |
| `webfold-sbom`, OCI layouts for `webfold` and `webfold-mcp` | build |
| `repro-check` | REPRODUCIBLE for `.#webfold`, `.#webfold-sbom`, `.#webfold-mcp-oci-layout` (`nix run .#repro-check`; the other binaries and `webfold-oci-layout` were not rebuilt twice) |
| gate `fmt` | **pass** |
| gate `test` | **fail on 6 tests**, none skipped: F2 (2), F3, F4 and `ee_boundary::the_osint_face_is_not_in_the_core` (`src/osint` from #99; the EE boundary is no longer maintained). F5 is fixed. Run before #108's webfold-ee/webfold-view members were added |
| gate `clippy` | **fail: does not compile** the test targets that need `benchmarks/review` (F1, e.g. `tests/redoc_acquisition_review.rs`); so no lint verdict |
| gate `doc` | **pass** (before #108's new members) |
| gate `deny` | **pass**: advisories, bans, licences and sources (transcode is MIT and apeiron Apache-2.0 at the pinned revs) |
| gate `audit` | **pass** (the per-crate "couldn't check if the package is yanked" lines are the sandbox having no index; the gate ignores `yanked` on purpose) |

No gate was weakened and no product file was edited.

### Findings in the repository (not caused by the build layer)

- **F1** `benchmarks/review/` is git-ignored and materialised by `tools/webfold/check.sh` from
  `benchmarks/review-bundle/`, but the bundle is not in the repository (`git ls-files benchmarks` is empty).
  19 of the 77 integration tests `include_str!` files from it and do not compile in a clean clone, so
  `cargo test --workspace --locked` and `cargo clippy --all-targets` fail there. The Nix test gate leaves the 19
  out (a `grep` in the build shell); restore the bundle (or make the tests tolerant) and delete that.
- **F2** `crawl_index::tests::crawls_full_gearhaven_fixture_offline` and `..search_ranks_best_match_first_on_gearhaven_fixture`
  read `bench/dev-search-bench/fixtures/gearhaven/`, which is not in the repository (fetched 0 pages, expected 6).
- **F3** `tests/cdp_lifecycle.rs navigation_emits_chrome_ordered_lifecycle_with_one_loader_id`: the emitted order is
  `frameStartedLoading, lifecycle:init, executionContextsCleared, frameNavigated, executionContextCreated,
  lifecycle:commit, domContentEventFired, ..., lifecycle:networkIdle` and the test rejects it.
- **F4** `tests/fetch_metadata_review.rs proxy_metadata_uses_same_curl_transfer_without_corrupting_body`: the status
  is 201, the test expects 200 (curl from nixpkgs; not investigated whether this is curl-version dependent).
- **F5** `tests/render_determinism.rs golden_hashes_match`: the golden hash of the rendered text differs from
  `fixtures/render/golden.txt` (the failure message says to regenerate if intended).

## What was run

`webfold md` on a three-block fixture page and on `fixtures/firecrawl_maxun_t3_dynamic.html` (navigation and footer
dropped, headings and list kept; JSON mode too); `webfold-mcp` over stdio (`initialize`, `tools/list`: answers with
the `fetch` tool schema); `flaresolverr` on 127.0.0.1:8191 (`request.get` for a page served by a throwaway
`python3 -m http.server` on loopback: `{"status":"ok", ... "status":200 ...}`; an unknown `cmd` answers an error);
`webfold-scanner --help` answers `unknown subcommand` (it has no help). The raw-socket scan path needs
`CAP_NET_RAW` and was not run. Inputs and outputs are reproducible with the commands above and a fixture of your own.

## Known limits (tas-nix defects found while doing this; patches are in the lead's report)

- 02: a git dependency whose crate reaches outside its own directory cannot be vendored (hashtrinity's
  `hashtrinity_derive`); `hashtrinity-vendorable` hands the lib the same tree with the file inside the crate.
- 06: `--workspace` in `cargoExtraArgs` breaks the doc gate (hence the three pipelines).
- 07 (no longer hit): `superdocuments@786e8bd` declared a developer-machine path dependency that Crane's vendoring
  could not load; superdocuments@3eaa826 takes apeiron from git, so the wrapper was removed.
- 08 (fixed in hosting-runtime#73, same key as #72): `gitInputs` took one input per URL, so a lock naming one repository at two
  revs (hashtrinity `main` and its `apeiron` branch) could not be vendored.
- `relayfold` and `ruler` have no `rev` in `Cargo.toml` (they track the default branch; `Cargo.lock` records
  `39538da` and `bb42d5e`). `39538da` is not an ancestor of relayfold's default branch in the local checkout; whether
  `bb42d5e` is on ruler's was not checked (shallow clone). The library wants default-branch revs: pin both in
  `Cargo.toml` when re-locking.

## Pinning and re-pinning the build layer

`inputs.tas-nix.url` names `hosting-runtime` rev `b55ee121bef91ab494841349173268819e052543` (head of branch
`claude/tas-nix-git-inputs-per-rev`, hosting-runtime#73, stacked on #71). **Neither is merged**; after the squash merge the rev may become
unreachable and every consumer must move to the merge commit:

1. Edit `rev=` in `flake.nix`.
2. Re-lock `tas-nix` from a trusted checkout at the new rev
   (`FLAKE_DIR=. <hosting-runtime>/nix/scripts/pin-input.sh tas-nix <checkout>`; it refuses a checkout at another
   rev or with local changes) and review the `flake.lock` diff like a `Cargo.lock` diff.
3. `nix flake check`. If the new tas-nix carries the fixes for defects 02/06/07, delete the wrappers and the
   extra pipelines.

Git dependencies move the same way: the rev in `Cargo.toml`/`Cargo.lock` and in `flake.nix` together (the library
refuses a flake input at another rev than the lock). Private repositories cannot be fetched by a builder: lock them
from a checkout at the pinned rev; builders substitute the tree from the signed cache by narHash.
