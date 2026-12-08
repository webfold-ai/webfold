# Benchmarks and evidence

Benchmark, review and dataset evidence no longer lives in this repository. It moved to
[webfold-ai/webfold-bench](https://github.com/webfold-ai/webfold-bench) under `bench/webfold/`.

- `bench/webfold/benchmarks/`: competitive runs, review corpus, captures, ledgers, dataset manifests.
- `bench/webfold/bench/`: dev-search fixtures and results, dogfood runs.

Other bench repositories:

- superdocuments-bench: now in-tree at https://github.com/webfold-ai/superdocuments/tree/main/benches (standalone repo archived)
- iotadb-bench: https://github.com/webfold-ai/iotadb-bench
- hashtrinity-bench: now in-tree in apeiron, https://github.com/webfold-ai/apeiron/tree/main/src/map/hashtrinity (standalone repo archived)
- memorybench: https://github.com/webfold-ai/memorybench
- spbench: https://github.com/webfold-ai/spbench

Tests and gates that read these paths need them present at the repository root. Run

```sh
./tools/webfold/link_bench.sh
```

It checks out webfold-bench at the pinned revision into `.webfold-bench/` and copies
`bench/webfold/benchmarks` and `bench/webfold/bench` to `benchmarks/` and `bench/` (gitignored).
They are copies rather than symlinks because the review gates refuse symlinked paths. CI runs it
before any step that reads them. Override the source with `WEBFOLD_BENCH_REPO`, `WEBFOLD_BENCH_REV`
or `WEBFOLD_BENCH_DIR`.
