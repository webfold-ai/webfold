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

Gates that read these paths expect a checkout of webfold-bench with `bench/webfold/` linked back to `benchmarks/` and `bench/`.
