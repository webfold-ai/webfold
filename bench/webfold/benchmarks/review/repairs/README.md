# Frozen-input repair evidence

This archive records the 2026-09-30 repair wave separately from the pinned
baseline. It retains complete converter outputs, diagnostics, source/binary
identities and finite fault-control receipts. It does not replace the earlier
[54-fixture review](../corpus/README.md) or
[live-page acquisition and screenshot review](../live-pages/README.md).

## Fixture capture

The [final capture](corpus-verified/manifest.json) covers all 54 public fixtures from
Rust `html-extractor` at `0a2b7432a20e356c2254f17e1b0acb2e79d88917`.
Both arms pass all 211 original assertions across the 52 asserted fixtures;
two fixtures remain unscored by that oracle. The unchanged development
[structural checkpoints](corpus-verified-checkpoints.json) report:

| Declared checkpoint result | Webfold | Rust html-extractor |
|---|---:|---:|
| Checks passed | 785/785 | 738/785 |
| Fixtures passing every check | 54/54 | 40/54 |

These are **tested** source/output checks authored during AI development review.
They are not independent human gold. Byline policy accounts for ten comparator
fixture differences; four homepage omissions account for the rest. They do not
measure whole-output precision, unseen-page accuracy or the hosted service.

## Saved static and browser replay

The [replay manifest](live-replay-verified/manifest.json) retains all 1,000 original static
acquisition outcomes and 48 before/after browser DOM snapshots. Of its 1,048
records, 694 contain conversion inputs: 646 saved static HTML responses and
48 browser snapshots. Both real converters complete 1,388 calls with zero
failed invocations. Acquisition failures remain in the original denominator;
there is no refetch or replacement of failed URLs.

Webfold changes 215 static outputs. Successful empty outputs fall from 58 to 53;
IDs 158, 208, 258, 511 and 849 become nonempty, and no static output becomes
newly empty. These are **tested** execution and byte-change counts. Nonempty
output does not establish correctness. ID 849 contains a parked-domain auction
response, so its nonempty result does not recover the historical article. Historical dataset snippets remain
partial, dated references. Screenshots are retained snapshots with recorded DOM
alignment uncertainty, not golden labels.

## Focused contracts and limits

The JSON control receipts cover extraction containment, code whitespace and
figure captions; HTML base and path resolution; arithmetic/reporting; CSV record
boundaries, empty cells and escaped cell newlines; exact cache source/format
identity and payload limits; no-default library builds; and FlareSolverr default
listener and truthful navigation reporting. Injected faults fail their focused
gates and restored source passes. Build-guard controls are compile-domain
evidence rather than runtime assertions.

The fixes preserve the declared extraction policy and leave document fidelity,
nested-table semantics/cost, broader browser compatibility, authentication,
session and network obligations explicit. Zero axiom dependencies in audited
Lean model roots do not prove the complete Rust implementation. The planned
independent 1,200-page dataset has collected zero pages under that protocol.
Historical fixture timing receipts predate this repair source. No overall accuracy,
service comparison or fresh 54-fixture latency result follows from this archive. Both full aggregate commands pass with CPU affinity 8 and
`RUST_TEST_THREADS=1`. The [verification receipt](verification.json) retains 465
default tests, 170 fallback library tests plus nine fallback integrations,
regeneration and the 105-declaration zero-axiom audit. The complete inherited
mutation suite passes, including [38 repair faults](aggregate-controls.json),
with byte-identical source restoration. The earlier unpinned serial run failed
the existing 500 ms debug stress limit at 548 ms. Scheduling conditions and that
failed receipt remain explicit; the time limit was unchanged.

## Scoped performance repair

The [matched receipt](performance/webfold-frame-matched.json) records five
alternating baseline/candidate rounds on `leviathan`, Intel Core i9-14900KF,
affinity CPU 8. Each process performs three 1 MB and six 5 MB repetitive-table
conversions. The median of the five round retry medians for the 5,000,054-byte
input fell from 568.824 to 457.788 ms in debug and 56.834 to 50.254 ms in release.
The 2,037,085-byte Markdown result is unchanged. These numbers are **measured**
for this synthetic table workload; affinity was not exclusive and observed host
load is retained. [Supplementary process CPU accounting](performance/cpu-observations.json)
reports wall, user and system time for whole measurement processes, including
input construction, rather than pretending those totals are conversion latency.

A necessary-prefix filter avoids full base-tag tokenisation when none can occur.
Possible matches still enter the existing lexical parser. ASCII signature
folding retains an independent reference check, all ASCII base-name case variants
are tested, and three [finite faults](performance/webfold-frame-controls.json)
fail their gates with exact source restoration. The unchanged 5 MB stress time
limits pass in debug and release. There is no whole-web or fixture-latency claim.

The [provenance gate](provenance.json) binds both new captures to retained
`adapter.gz` and `sources.zip`, and also retains the previous capture's exact
archives. Hash integrity does not establish authenticity or reproducible builds.

## Verify the retained evidence

From the repository root, the recorded full-barrier commands are:

```sh
RUST_TEST_THREADS=1 taskset -c 8 ./tools/webfold/check.sh
RUST_TEST_THREADS=1 taskset -c 8 ./tools/webfold/controls.sh

# Inspect the archived extraction evidence independently of rerunning tests:
python3 tools/corpus_review/capture.py --verify-source benchmarks/review/repairs/corpus-verified/manifest.json
python3 tools/corpus_review/check_review.py --capture benchmarks/review/repairs/corpus-verified/manifest.json --contracts benchmarks/review/corpus/contracts-v2.json --require-webfold-pass
python3 tools/corpus_review/replay_repairs.py --verify benchmarks/review/repairs/live-replay-verified/manifest.json
python3 tools/corpus_review/check_repair_provenance.py --controls
```

The source check binds the fixture capture to current extraction source. The
replay check verifies retained inputs, outputs, diagnostics and counts. Neither
command converts a limited development contract into a global accuracy score.
