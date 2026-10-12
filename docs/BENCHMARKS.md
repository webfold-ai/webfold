# Benchmarks and evidence

Benchmark, review and dataset evidence no longer lives in this repository. It moved to
[webfold-ai/webfold-bench](https://github.com/webfold-ai/webfold-bench) under `bench/webfold/`.

- `bench/webfold/benchmarks/`: competitive runs, review corpus, captures, ledgers, dataset manifests.
- `bench/webfold/bench/`: dev-search fixtures and results, dogfood runs.

Other bench repositories:

- superdocuments-bench: https://github.com/Ptyktos/superdocuments-bench
- sangdb-bench: https://github.com/Ptyktos/sangdb-bench
- hashtrinity-bench: https://github.com/Ptyktos/hashtrinity-bench
- memorybench: https://github.com/Ptyktos/memorybench
- spbench: https://github.com/Ptyktos/spbench

Tests and gates that read these paths need them linked back into the repository root. Run

```sh
./tools/webfold/link_bench.sh
```

It checks out webfold-bench at the pinned revision into `.webfold-bench/` and links
`bench/webfold/benchmarks` and `bench/webfold/bench` to `benchmarks/` and `bench/`. CI runs it
before any step that reads them. Override the source with `WEBFOLD_BENCH_REPO`, `WEBFOLD_BENCH_REV`
or `WEBFOLD_BENCH_DIR`.
