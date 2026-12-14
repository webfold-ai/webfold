# Benchmarks and evidence

The benchmark harnesses, their fixtures, their raw results and the reviews that grade them live in
this repository under [`bench/`](../bench/README.md). There is no separate benchmark repository:
the former `webfold-bench` tree was absorbed here, so a checkout of this repository is enough to
read the evidence and, for the harnesses that build cleanly, to rerun it.

Where to look:

- [`benchmarks/README.md`](../benchmarks/README.md): every number the README states, with its
  command, fixtures, machine, date and committed raw output.
- [`bench/README.md`](../bench/README.md): what the bench tree is, how third-party data is pinned
  in [`bench/SOURCES.toml`](../bench/SOURCES.toml) and fetched with `bench-fetch`, and its layout.
- [`bench/docs/BENCHMARK-CATALOG.md`](../bench/docs/BENCHMARK-CATALOG.md): what every benchmark,
  test and comparison does, shows and leaves out, with the source file beside every number.
- [`bench/docs/verification-2026-11-03/README.md`](../bench/docs/verification-2026-11-03/README.md):
  the repeatability pass - which harnesses rerun from a clean checkout and which do not, and why.
- [`bench/results/`](../bench/results/): dated result JSON with provenance files.
- [`bench/seo-audit-bench/results/`](../bench/seo-audit-bench/results/): the SEO audit runs against
  SEOmator and squirrelscan.
- [`docs/bench-results/`](bench-results/) and [`proof/verification.json`](../proof/verification.json):
  the older in-repo records kept where they were.

Some harnesses still pin an old webfold revision that resolves a dependency from a private host, or
take `path =` dependencies on sibling checkouts. The list of those, with the fix each needs, is in
[`benchmarks/README.md`](../benchmarks/README.md#not-reproducible-from-a-clean-checkout-today).
