# Building webfold with Nix

`flake.nix` builds the Rust parts of this repository with Crane: the four product binaries, an SBOM,
reproducible OCI images and the six gates, with every dependency pinned by rev and narHash. The Crane pipeline
itself comes from the pinned `tas-nix` flake input (a private repository). The desktop-lane crates have their own
flake in `deploy/nix/`.

**Out of scope here:** `bench/computesdk-webfold/` and `src/compat/` (TypeScript), `proof/` and `docs/dag/proof` (Lean 4,
`lake`), `tools/` (Python and the separate `tools/corpus_review` crate), and the development binaries `bench` and
`dev-search-bench`. AGENTS.md's own harness (`tools/webfold/check.sh`, `controls.sh`) is unchanged and still the
acceptance gate; Nix does not replace it.

## Commands

```sh
nix build .#webfold .#webfold-mcp .#flaresolverr .#webfold-scanner
nix build .#webfold-sbom                         # CycloneDX 1.5 (webfold)
nix build .#webfold-oci-layout .#webfold-mcp-oci-layout   # manifest digest = index.json
nix build .#checks.x86_64-linux.webfold-fmt      # one gate: fmt clippy test doc deny audit
nix flake check                                  # all six
nix run .#repro-check -- .#webfold               # build twice, compare byte for byte
```

Only git-tracked files are visible to Nix: `git add` new files first. Builders need `sandbox = true`,
`sandbox-fallback = false`, Nix >= 2.34.5. Cold build of the dependency set: about 25 minutes on 4 CPUs.

## What was changed to make it build, and why

No source file, `Cargo.toml` or `Cargo.lock` was edited. `flake.nix`, `flake.lock` and this file were added.

- The git sources of `Cargo.lock` are flake inputs pinned by rev and narHash (`wirefold`, `apeiron`, `relayfold`, `ruler`,
  `superdocuments`, `transcode` and `iotadb`; wirefold and apeiron are the webfold-ai repositories). `transport` is a
  git dependency (webfold-ai/transport), not a vendored copy. `rustChannel = "1.99.0"` (no
  `rust-toolchain.toml`; CI uses `stable`). `cleanSource = false`: the tests read `fixtures/`, `tests/**`, `assets/`
  at run time. Policy `deny.toml` is the repository's own (valid TOML; its `[sources.allow-org]` covers the inputs).
- Three pipelines are composed because a `--workspace` in `cargoExtraArgs` breaks the doc gate: binaries/SBOM/images/clippy/fmt/deny/audit with `--locked --workspace` (AGENTS.md section 6), `doc` with
  the defaults, `test` with `--locked --workspace` and the sandbox skips.
- No input wrapper is needed: every git dependency in the lock is vendorable as is.
- `crateNativeBuildInputs = [ curl ]`: `src/headless.rs` shells out to `curl`; its test blocks forever on a loopback
  listener when `curl` is missing. The two OCI images carry `curl` and the CA bundle for the same reason.
- `testSkip` (28 tests, reasons at the call site): no Chromium (22 in `tests/browser_acquisition_review.rs`), no
  trust store / internet (`ssl_chain`), no IPv6 loopback (4 in `tests/cli_acquisition_review.rs`), a 100 ms
  wall-clock assertion (`real_world_stress`). They stay in the repository's own harness.
- The images' licence label is `Apache-2.0` (the library's default is AGPL).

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

- **F1** (fixed) 19 integration tests `include_str!`/read files from the git-ignored `benchmarks/review/`, so they did
  not compile in a clean clone. The 40 files they read are checked in under `tests/fixtures/review/` (extracted from
  `benchmarks/review-bundle/` of webfold-bench and checked against its sha256s); manifests still record the original
  `benchmarks/review/...` capture paths.
- **F2** (fixed) the gearhaven crawl tests read `bench/dev-search-bench/fixtures/gearhaven/`, which was git-ignored and
  absent; the 32 KiB fixture is now tracked.
- **F3** (fixed) `tests/cdp_lifecycle.rs` expected `lifecycle:networkIdle` before `Page.frameStoppedLoading`; Chrome
  (and `src/cdp/lifecycle.rs`) report networkIdle last.
- **F4** (fixed) `tests/fetch_metadata_review.rs` asserted the proxy route's old synthetic 200; the route now reports the
  origin's status (201, and 404 for the failure case).
- **F5** `tests/render_determinism.rs golden_hashes_match`: the golden hash of the rendered text differs from
  `examples/fixtures/render/golden.txt` (the failure message says to regenerate if intended).

## What was run

`webfold md` on a three-block fixture page and on `examples/fixtures/firecrawl_maxun_t3_dynamic.html` (navigation and footer
dropped, headings and list kept; JSON mode too); `webfold-mcp` over stdio (`initialize`, `tools/list`: answers with
the `fetch` tool schema); `flaresolverr` on 127.0.0.1:8191 (`request.get` for a page served by a throwaway
`python3 -m http.server` on loopback: `{"status":"ok", ... "status":200 ...}`; an unknown `cmd` answers an error);
`webfold-scanner --help` answers `unknown subcommand` (it has no help). The raw-socket scan path needs
`CAP_NET_RAW` and was not run. Inputs and outputs are reproducible with the commands above and a fixture of your own.

## Known limits

- `relayfold` and `ruler` have no `rev` in `Cargo.toml` (they track the default branch; `Cargo.lock` records
  `39538da` and `bb42d5e`). `39538da` is not an ancestor of relayfold's default branch in the local checkout; whether
  `bb42d5e` is on ruler's was not checked (shallow clone). The library wants default-branch revs: pin both in
  `Cargo.toml` when re-locking.

## Re-pinning

`inputs.tas-nix.url` names the pipeline library by rev. To move it: edit `rev=` in `flake.nix`, re-lock `tas-nix` from a
trusted checkout at the new rev (the library's own `pin-input.sh`; it refuses a checkout at another rev or with local
changes), review the `flake.lock` diff like a `Cargo.lock` diff, and run `nix flake check`.

Git dependencies move the same way: the rev in `Cargo.toml`/`Cargo.lock` and in `flake.nix` together (the pipeline
refuses a flake input at another rev than the lock). Private repositories cannot be fetched by a builder: lock them
from a checkout at the pinned rev; builders substitute the tree from the signed cache by narHash.
