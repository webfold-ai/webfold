# Building Webfold with the public caretaker/Crane pipeline

**Source checkpoint, not a build receipt.** Operately
`edition-split-provider-3CXBtJ5JsiP8iAL8Abc4I`, Orca item101.
No Nix evaluation, fetch, build, Rust test or installation was run for this candidate.
Historical Nix measurements remain in Git history; they do not certify this tree.

## Inputs and source access

`flake.nix` uses the reusable **public caretaker** build library from `webfold-ai/caretaker` at
`123381fbb57b7053f811a7537c77bac72a9b6856` (the former `webfold-ai/caretaker` repository is retired), not private
`hosting-runtime`. `flake.lock` started as a copy of iotaDB `e43484fc8d61b5b208fc1081e2b70c3e4d39ab57`'s and its
`tas-nix` entry was then re-locked to that revision.
It pins caretaker, Crane, nixpkgs, rust-overlay and the advisory database; hashes
are inherited evidence, not freshly computed NAR hashes.

Cargo Git inputs are derived from **all Git SourceIDs in Cargo.lock**, using the
same URL/revision mapping as current iotaDB. This covers optional/workspace
sources too, including conduit and current transport, which the old manually
maintained map omitted. Each fetch uses its exact locked commit. The Cargo lock,
not another hand-maintained list, is the source of dependency revisions.

This does **not** make private source public. At inspection Webfold and iotaDB
remain private. Webfold's locked BM25 and Kleis source still requires iotaDB access.
Anonymous pin API results and the publication order are in
[PUBLIC-SOURCE-RELEASE.md](PUBLIC-SOURCE-RELEASE.md). A successful authenticated
build is not an anonymous fresh-clone receipt.

## Future commands — after coordinator resource admission

Run from a clean candidate checkout on the admitted serial builder:

```sh
nix build --no-update-lock-file .#webfold .#webfold-mcp .#webfold-api .#flaresolverr .#webfold-scanner
nix build --no-update-lock-file .#webfold-sbom
nix flake check --no-update-lock-file
nix run --no-update-lock-file .#repro-check -- .#webfold
nix develop --no-update-lock-file --command cargo test --locked -p webfold --test platform_auth_boundary --test saas_boundary
nix develop --no-update-lock-file --command cargo test --locked -p webfold --features platform-auth --test platform_auth_boundary
```

The standalone API is now explicitly a Nix package alongside the four existing
product binaries. The default root feature set excludes platform login/push;
`--workspace` still builds the `webfold-auth` workspace member. For a supported
reduced API build, use `native,secrets,osint` as in [SELF-HOSTING.md](SELF-HOSTING.md).
Local Kleis support does not require `platform-auth`.

Only tracked files enter Nix. Keep `sandbox = true`, `sandbox-fallback = false`
and `accept-flake-config = false`; no new cache/key/trust setting is introduced.
The existing house compiler remains Rust 1.99.0; `rust-toolchain.toml` independently
pins 1.97.0. There is no repository `devenv.nix`/`devenv.yaml` recipe to certify;
`nix develop` uses caretaker's pinned development shell. Do not substitute an
unrecorded global toolchain or invent a devenv receipt.

The existing test exclusions in `flake.nix` are unchanged, and remain unexecuted
obligations outside the sandbox. Keep the authoritative
`tools/webfold/check.sh` and `tools/webfold/controls.sh` gates; Nix does not replace
the corpus, mutation, Lean or live-browser checks. No licence/advisory exception
was added or weakened. Existing policy discrepancies need release-owner review.

## Updating inputs

Change caretaker's revision and regenerate/review `flake.lock` in the admitted
build lane; run the gates above. Do not invent NAR hashes. A Cargo dependency
revision update requires the corresponding Cargo lock update, but no second
manual Git input list. Re-run anonymous source-closure checks, SBOM/licence gates
and relevant consumer tests on the resulting exact candidate.
