# webfold-core

The extraction algebra and all five included fragments live in this package's
`proof/` directory so Cargo and Git vendoring retain the complete source closure.
The repository-root `proof/extract_algebra.rs` and `proof/extract_algebra_parts`
paths are symlinks to that same source; extraction and mutation controls therefore
continue to operate on the implementation used by the runtime. The existing
WASM unit-test fixture likewise lives under this package's `tests/fixtures/`;
its repository-root path remains a symlink for existing consumers.

The focused package regression asks Cargo for the actual package member list,
copies the complete algebra include closure into an isolated directory, and
compiles it as a library without a surrounding repository proof directory:

```sh
cargo test --release --locked --offline -p webfold-core --test package_payload -- --test-threads=1
cargo test --release --locked --offline -p webfold-core --lib html_extract::algebra::tests -- --test-threads=1
```

The package regression complements the consuming application's real vendor build;
it does not replace that build or the proof regeneration and negative controls.
