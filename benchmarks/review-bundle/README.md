# Byte-pinned review evidence

The archive parts retain every local review artifact, including frozen inputs, complete outputs, source/binary snapshots, historical failed runs and acceptance receipts. `index.json` pins every part and the manifest; the manifest pins each original path and its exact bytes. Primary reports and plans are also committed at their ordinary paths.

The standard harness materializes this evidence automatically. To reconstruct it separately:

```sh
python3 tools/webfold/review_bundle.py --materialize benchmarks/review-bundle --root .
python3 tools/webfold/review_bundle.py --self-test
```

Missing/corrupt parts, path escapes, symlinks and changed existing files fail verification. Existing files are never replaced. Raw-artifact links in reports become available after materialization. Regenerating a bundle requires a new, empty output directory and a clean source/receipt freeze; preserve the preceding bundle until the new version verifies.

The locked review adapter uses Firecrawl html-extractor at `0a2b7432a20e356c2254f17e1b0acb2e79d88917`. Its local source patch requires that revision at `/tmp/webfold-review-html-extractor`; CI obtains it explicitly. Formal regeneration requires the pinned Charon/Aeneas tools documented in `proof/README.md`. Browser fixtures require Google Chrome at `/opt/google/chrome/chrome`.

Archiving an observation does not make it successful. The current reports retain both unmet zero targets and the model/runtime boundaries.
