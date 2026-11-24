# cli-examples

Runs every `$ ...` example in webfold's `bench/docs/cli-examples.md` and reports which still run. Rust port of `bench/feature-smoke/run_cli_examples.py`.

```
cargo run --release -p webfold-cli-examples -- --webfold-repo /path/to/webfold --bin /path/to/webfold/target/release/webfold [--json out.json]
```

Each command (with `\` continuations) runs from the webfold crate root through `bash -o pipefail -c` with `webfold` (and `webfold-mcp`, if next to it) on `PATH`, a 60 s timeout, and passes when the whole pipeline exits 0. Examples the doc marks as needing the network, or that name `example.com`, are run and reported as `live` so a network failure is not read as a bug. Exit status is 0 when every offline example passes.

**Limit.** Only the exit status and the first output line (in `--json`) are recorded; the output is not compared with the doc's captured output, so an example that exits 0 with the wrong output passes.

**Known open defect, still reported.** The first example (line 17, `webfold scrape https://example.com --json | jq ...`) is classed `live` because it names example.com. It fails with exit 5 (`jq: parse error`): `scrape --json` prints Markdown, not JSON. The harness reports it as a failing live example; it is not hidden or special-cased.

Parity with the Python original (2026-11-04, webfold at `/home/user/webfold/target/release/webfold`): the markdown tables are byte-identical and the `--json` rows are equal as data (14 examples). Result: offline 11/11 pass; live-network 2/3 pass.
