# webfold evidence (moved from webfold main)

Benchmark and review evidence that used to live in the webfold repository under
benchmarks/ and bench/. Layout is unchanged, so relative paths inside still resolve, with two exceptions. Raw review artifacts (the JSON receipts and captures the review READMEs link to) are byte-pinned in `benchmarks/review-bundle/` (zip parts plus a manifest of path and SHA-256) and become files only after `python3 tools/webfold/review_bundle.py --materialize benchmarks/review-bundle --root .` run from a checkout of [`webfold`](https://github.com/webfold-ai/webfold); `bench/scripts/check-links.py` counts those links separately (`BUNDLED`) after checking each path is pinned in the manifest. Links into webfold's own `tools/`, `bench/docs/` and `paper/` directories point at the webfold repository.

- benchmarks/: competitive runs, review corpus, live-page captures, repair ledgers, dataset manifests, review-bundle zip parts.
- bench/: dev-search benchmark fixtures and results, dogfood runs.
