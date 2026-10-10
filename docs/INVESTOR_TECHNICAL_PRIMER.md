# Webfold technical brief

Webfold converts HTML and documents into Markdown and provides acquisition,
crawl and selected browser-automation interfaces. The main HTML path emits
blocks directly from a byte scanner. Cross-page signature counts let callers
remove recurring blocks without rebuilding a DOM for each rendering pass.

## Results that can be quoted

**Measured:** Webfold and Firecrawl's Rust `html-extractor` each satisfy all
211 substring/presence assertions on 52 asserted public fixtures; two additional
fixtures are timed without quality assertions. Webfold's hot lower median of
fixture medians has a median of 4.601 µs across five runs, versus 17.829 µs
for the comparator. The [README](../README.md) gives the configuration and
the [measurement manifest](../benchmarks/review/h2h/manifest.json) retains raw
samples and source hashes.

The comparison is between conversion functions on saved HTML. It measures
neither the Firecrawl service nor network/browser throughput. The corpus was
used during development. The [review](ADVERSARIAL-REVIEW.md) includes failing
inputs outside its assertions; “100% extraction accuracy” would misstate the result.

**Formal:** Lean checks finite extracted kernels and a bounded-state flow model
with zero transitive axiom dependencies over the audited declarations. The
shared template kernels implement modular frequency addition and threshold
classification. The [proof boundary](../proof/README.md) states exactly which
runtime obligations remain open.

**Implemented:** An in-process DOM/JavaScript engine and CDP subset support
selected workflows. Screenshot rendering uses Webfold's renderer. Full
Chromium behavior, arbitrary JavaScript compatibility, TLS fingerprint parity,
and general challenge-solving success are not established.

## Engineering and commercial boundaries

- Recurrence detects repeated blocks; it does not prove that the text is boilerplate.
- A 64-bit signature can collide. The inequality guard model does not establish injectivity.
- Native and proxy fetching require deployment-level egress controls; the IPv4
  model is not a proof of runtime SSRF prevention. See [Security](../SECURITY.md).
- The crate has dependencies. Browser-free HTML conversion does not mean a
  dependency-free build or fixed process memory.
- Licensing is [FSL 1.1 with an Apache 2.0 Future License](../LICENSE), as stated
  in the repository license. Earlier MIT/dual-license descriptions were wrong.
- Hosting cost, energy use, gross margin and production capacity need deployment
  measurements. Conversion microbenchmarks do not supply those figures.

The [paper draft](../paper/webfold.md) develops the mechanisms, formal results
and experimental method. Historical peer runs remain in the
[competitive evidence](../benchmarks/competitive/RESULTS.md) under their own contracts.
