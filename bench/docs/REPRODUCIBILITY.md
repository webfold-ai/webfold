# Reproducibility map: what builds from a clean checkout

Written 2026-11-11 from the manifests in this repo, `webfold`, `superdocuments`, `wirefold` and
`difffold`, and the GitHub repository list for the `webfold-ai`, `Ptyktos` and `Tasmanian-Cloud` orgs.
Evidence labels: **CHECKED** (read in a manifest or run in this session), **REPORTED** (in a doc,
not re-run here). Nothing below was built end to end: the private dependencies need credentials a
clean checkout does not have.

Companion records: [`catalog/bench-harnesses.md`](catalog/bench-harnesses.md) (which harness needs what) and
[`verification-2026-11-03/README.md`](verification-2026-11-03/README.md) (what did run and reproduce, with
credentials, on 2026-11-03).

## 1. Who can read which repository

| Visibility | Repositories (CHECKED, GitHub list 2026-11-11) |
|---|---|
| **Public** | `webfold-ai/superdocuments`, `difffold`, `apeiron` (a fork), `transcode`, `ruler`, `termfold`, `framefold`, `arxiv-search`, `youtube-transcript-mcp`; `Ptyktos/pii-redactor`, `sdirstat`, `wimse`, `json-render` |
| **Private** | `webfold-ai/webfold`, `wirefold`, `webfold`, `webfold-fleet`, `glossa`, `corpusforge`, `telos`, `memoryfold` (archived), `webfold-saas-api`, `webfold-sdk`; `Ptyktos/hashtrinity`, `modelfold`, `iotadb`, `caretaker`, `faultbox`, `spbench`, `ai-gateway`, `transport`, `guardfold` |

Consequence: a clean checkout can build `superdocuments`' own tests only if it can also read `wirefold`
(private), so even the public crate is not buildable by an outsider today. `superdocuments` README names its
git dependencies: `wirefold`, `apeiron`, `framefold`, `transcode`, and `hashtrinity` per its CHANGELOG.

## 2. What the webfold engine needs now

CHECKED in `bench/webfold/Cargo.toml` (2026-11-10): `apeiron` (public), `wirefold` (private), `superdocuments`
(public), `transcode` (public) and a vendored `third_party/transport`. Commit `deps: remove hashtrinity from the
dependency graph; use wirefold + apeiron` (2026-11-09) removed the private `hashtrinity` and
`gitlab.tas.twn.network` source from the engine's lock file (`Cargo.lock` has zero `gitlab.tas.twn` entries).
The only private link left for the engine is therefore `wirefold`.

## 3. What is still stale in this repo and its neighbours

| Item | State | Fix |
|---|---|---|
| `bench/{document-h2h,structured-h2h,serp-vs-openserp,document-throughput,document-cache-h2h,document-vs-incumbents,ocr-vs-incumbents}/Cargo.toml` | Pin webfold at `391c3e2` through the old `github.com/Ptyktos/webfold` URL and patch `hashtrinity` from `gitlab.tas.twn.network` (CHECKED). That revision predates the 2026-11-09 dependency change | Re-pin to a current webfold revision, delete the `hashtrinity` patch, re-run, and record new result files. Not done here: it needs access to the private repos to verify |
| `ocr-vs-incumbents` | Uses `path =` dependencies on a developer home directory (REPORTED, `catalog/bench-harnesses.md`) | Replace with git pins |
| `Dockerfile.source` | BuildKit secret mount for GitHub and GitLab credentials; untested end to end | Drop the GitLab half; keep one GitHub token for `wirefold` |
| `bench/webfold/apeiron-resonance-build` | Points at the old `gitlab.tas.twn.network` apeiron. Repointed to public `webfold-ai/apeiron@d0eda32` it **does not compile**: that revision has no `Set` at the crate root (CHECKED, `cargo check`). The 2026-09-20 measurement in `bench/webfold/apeiron-measure.log` is historical | Port the seam to the current apeiron map API or retire it |
| CI on webfold and superdocuments | Fails at dependency resolution (`Repository not found`), per the internal November 2026 roadmap, item 2.0 (REPORTED, not published) | Owner decision: grant the CI runner read access to the private dependencies, or publish `wirefold` |
| `tas-media-proxy` bench | Needs the private `tasmanian-cloud` runtime build (REPORTED) | Keep as a deployment-side record; it is not part of the engine's evidence |

## 4. What a buyer or reviewer can reproduce today

With credentials for the private repositories, the 2026-11-03 verification run reproduced: 1,464 library tests,
the full webfold suite at 2,374 passed / 1 failed after fixes, Lexbench 1,928 of 1,928 (three full runs),
`net-chaos` 28 of 28, WCXB test F1 0.861 re-scored with the benchmark's own evaluator, and the `engine-h2h` ordering
across four engines. Without credentials: only `difffold` (public, self-contained: `cargo test --locked`),
and the Python lanes that drive a prebuilt binary.

## 5. Decisions this needs from the owner

1. Publish `wirefold` (Apache-2.0 already), or give CI a read-only credential for it. Either removes the last
   private dependency of the engine.
2. Make `webfold` and `webfold` public, or state in the README that evidence is reproducible under NDA only.
3. Who re-pins and re-runs the seven harness crates (section 3), since each re-run changes a published number.
