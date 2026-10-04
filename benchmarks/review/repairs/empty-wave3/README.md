# Original 58 empty-output cases

The fixed cohort starts with 58 successful empty conversions among 646 saved
static HTML inputs. The first repair leaves 53. This repair leaves **50**, with
eight nonempty results in total and no newly empty case. The
[tracker](original58.json) retains every original ID, input hash, complete
output hash, remaining-empty flag and source-review classification. Unavailable
content is not removed from the denominator. `--require-zero-empty` still fails.

| Recovered in this repair | Scoped content | Evidence |
|---|---|---|
| 11 | Captured login text, labels and links inside a multipart page wrapper | Three native and three fallback tests; one recognition fault |
| 16 | Published CMS version-1 article tree, ordered sections, links and images | Eleven native tests and one explicit fallback-unsupported test; twelve faults |
| 187 | Marked JSON page HTML privacy policy | Nine native tests and one explicit fallback-unsupported test; five faults |

These tests execute the real `to_blocks`/`render` path. Finite source faults must
compile and fail assertions with exit 101; restored source returns green.
Receipts distinguish focused controls from the aggregate rerun. The 11 case
does not recover the requested press release. Of the earlier five nonempty
recoveries, 849 is a parked-domain auction response rather than an old article.

The complete source review covers the prior 53 empties without overlap:
[lower 26](../empty-triage-sol.json) and [upper 27](../empty-triage-luna.json).
Classifications are anchor evidence from saved source, not pixel visibility or
independent gold. Remaining snapshots include client shells, challenge/login
gates, redirects, hidden/chrome-only material, other unsupported application
state and one zero-byte input (391). CMS/video/booking payloads require explicit
schemas; arbitrary metadata is not page-body recovery. The video description
schema in 455 remains unsupported, without a claim to recover its requested
comment thread.

CMS decoding admits a narrow published tree schema with input, child-depth,
visited-value and generated-HTML-length limits. Unsupported components and
visibility-bearing styles refuse the whole payload; no partial tree is
attached. Quoted strings and comments cannot supply page assignments, template
literals before the assignment are refused, and any `src` attribute or a
non-JavaScript script MIME type excludes the inline body. HTML children use the
existing scanner with hydration disabled. These limits do not bound the JSON
allocator, output buffers or process RSS. Existing Markdown escaping and full
parser/source-proof obligations remain in the main review ledger.

The initial [candidate](../empty-wave1/provenance.json) is preserved unchanged.
[Independent review](../empty-wave1/cms-readonly-review.json) exposed empty or
boolean script `src` attributes and nested template literals. Three separated
counterexample regressions fail on that candidate; the final source rejects
them and also checks JavaScript MIME authority. A second
[candidate review](../empty-wave2/cms-readonly-review.json) found classic-script
HTML line comments could supply a commented assignment. Two independent
regressions enforce conservative refusal of unquoted legacy comment markers;
an ordinary quoted-marker regression preserves the supported literal case. All original captures, fixture
assertions, source checkpoints, comparator pins and acquisition failures remain.

The [current replay](live-replay/manifest.json) includes all 1,000 static
outcomes and 48 prior browser DOM snapshots: 694 frozen inputs, 1,388 converter
calls and no failed invocation. The 354 non-success/unsupported static outcomes
remain visible. [Provenance](provenance.json) binds the exact saved source and
adapter archives. Archive integrity is not authenticity, reproducible-build
evidence or extraction accuracy. The new score is null.

Fresh browser acquisition is blocked by the runtime reporting no connected
browser. The [attempt manifest](../empty-wave1/browser/manifest.json) retains
all 53 previously empty IDs as unattempted, with zero navigation attempts. It
records neither page failures nor browser-rendered successes. The frozen
50-empty count is unchanged by this separate proposed acquisition track.

Aggregate command exits, source identities and the explicit unmet zero-empty
target are recorded in [verification.json](verification.json). Earlier speed
measurements predate this source; no new performance claim is made.
