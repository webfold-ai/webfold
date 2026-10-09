# Complete-output corpus review

**Tested · 2026-09-30.** All 54 public development fixtures from Firecrawl's
Rust `html-extractor` at `0a2b7432a20e356c2254f17e1b0acb2e79d88917` were
captured through both real converters. The baseline and repaired captures
each retain 108 complete Markdown outputs, HTML, metadata, upstream expectations,
diagnostics, exit status, full diffs and SHA-256/byte receipts.

This evaluates HTML conversion. It does not evaluate the hosted Firecrawl
service, network acquisition, unseen-page accuracy or a human-labelled test set.
The comparator configuration uses the fixture URL and disables metadata.

The repository check and complete mutation suite both exited 0 after the final
repair. The check ran 411 workspace Rust tests and audited 105 Lean declarations
with empty axiom dependencies. These formal results retain their existing model
scope; they do not prove the table parser. [verification.json](verification.json)
binds the retained logs and artifacts. All source restoration hashes were checked.

## Results and attribution

| Declared checkpoint result | Baseline Webfold | Repaired Webfold | html-extractor |
|---|---:|---:|---:|
| Original presence/absence assertions | 211/211 | 211/211 | 211/211 |
| Version 2 source checkpoints | 778/785 | 785/785 | 738/785 |
| Fixtures satisfying every checkpoint | 47/54 | 54/54 | 40/54 |
| Explicitly empty fixtures | 1 | 1 | 1 |

The original oracle scores 52 fixtures; two have no assertions. Version 2 checks
all 54, including empty output. It checks case-sensitive prose sequence,
heading sequence/levels, resolved links, literal code, quotes and source rows
within one Markdown table. These finite checkpoints are AI-authored development
contracts. Their denominator is not a universal quality score.

Baseline Webfold fails six table checks and one code-whitespace check. The
comparator's fourteen failing fixtures comprise four homepage omissions and ten
byline-retention policy differences. Byline retention is this review's declared
policy; omitting a byline does not establish a universal extraction defect.
The repaired Webfold outputs have been checked automatically, not independently
human-adjudicated. No new speed result accompanies these repairs; earlier timing
receipts describe their recorded source versions.

The exploratory token multiset measure yields exact token retention on Webfold's
53 nonempty fixtures and detects missing words on fourteen comparator fixtures.
It removes fence info, list ordinals and link destinations, then counts Unicode
word runs after case folding. It cannot score punctuation or order. The empty
fixture has no text accuracy; the implementation's empty/empty F1 convention is
one. The gate additionally requires explicit empty output and structural checks.

## Review sequence and checker limits

[source-review.json](source-review.json) records an AI review of all 54 HTML files
before the reviewer read converter outputs or upstream expectations.
[output-review.json](output-review.json) records all 108 anonymous outputs,
including byte-identical pairs. [review-mapping.json](review-mapping.json)
discloses the alternating A/B mapping after that review. Input and output hashes
were independently matched to the saved baseline. Anonymous review found 33
equivalent pairs, ten policy-dependent pairs, six A-preferred and five B-preferred
pairs. These are AI judgements, not accuracy labels or independent human gold.
Anonymous labels constrain this review's presentation; agent history/tool access
was not sealed, and shared project context can correlate judgements. This is not
a formally blinded experiment.

[contracts.json](contracts.json) preserves the source-first version 1. It passes
779/785 baseline Webfold checkpoints and misses the extra code blank line.
Subsequent adversarial probes found acceptance of reordered headings and a table
split across separate Markdown groups. [contracts-v2.json](contracts-v2.json)
adds heading order, table grouping and literal code whitespace. The only code
normalisation adds the required terminal LF when nonempty source lacks one;
existing leading/trailing blank lines and indentation remain literal.
These improvements and the token measure were made after inspecting outputs.

The checker uses a small fixture-specific HTML/Markdown projection. It is not an
HTML5 parser or a general semantic Markdown scorer. It does not establish global
heading/prose interleaving, arbitrary nested markup, correct language detection,
span geometry, captions, image fidelity or semantic boilerplate classification.
Future dataset labels and a general structural scorer still require separate work.

The sources themselves are synthetic: fifteen article fixtures reuse two prose
pools, six forum fixtures repeat the same replies, and five documentation fixtures
assign a Rust language class to non-Rust code. Article title/body mismatches and
absent figure/image coverage further limit external validity. Originals and their
language labels are preserved. No new held-out pages have been collected here.

## Repairs and falsification

Tables are emitted as one `Block`, so the whole table is now the signature and
template-counting unit. An all-`th` first row supplies headers. Mixed/headerless
rows remain data beneath synthetic empty headers. Empty positions and source
links are retained. Rectangular slots, including generated headers/separators,
must fit `2 * source_cells + maximum_width` under checked arithmetic. Otherwise
rows are emitted without rectangular padding or a generated separator.

Fourteen table tests cover headers, row keys, ragged/empty cells, padding fallback,
inline content, escaped pipes, cell blocks, nested tables, malformed closures,
hidden slots, spans, template filtering and heading/list markers within cells.
The initial twelve failed on the baseline; all fourteen pass after repair. The
aggregate suite caught lost heading markers in a legacy layout table, leading
to the two additional heading/list regressions. Code-fence tests preserve empty content, required LF,
leading/trailing blank lines, indentation and spaces. The code suite went from
32/34 to 34/34 after repair.

[table-controls.json](table-controls.json) records nine compiled table faults
and two code-whitespace faults, each rejected by a named assertion with exit 101,
then clean restoration with exit 0. [adapter-controls.json](adapter-controls.json)
records full-output truncation and diagnostic-removal faults on the actual adapter.
The checkpoint controls reject thirteen structure/prose faults and three token
faults. Capture self-tests reject seventeen artifact/identity faults and exercise
input arguments, nonzero exits, timeouts and compressed binary binding.

Residuals remain on the new table path: nested flattening can copy text at every
depth; loose/caption text moves
before rows; backticks, decoded HTML and URL punctuation need a semantic markup
gate; malformed mixed inline nesting can close out of order. Nested grids flatten,
spans are not expanded, and multiline code within cells loses code-block geometry.
No linear-time, fixed-memory, complete table-fidelity or new formal theorem claim
is made for this code.

## Reproduction and archive verification

`baseline/manifest.json` and `final/manifest.json` contain relative artifact
paths. Both retain the exact adapter executable as `adapter.bin.gz`.
`baseline-webfold-sources.zip` and `final-webfold-sources.zip` retain respectively
82 and 83 source/build files with per-file hashes, including the dirty source
state; HEAD alone cannot recreate either build. Captured command records contain
historical absolute paths. Snapshot verification does not need those paths.
Hashes establish consistency, not authorship/authenticity or proof that a recorded
command ran. The reviewed source/binary and observation boundary remain explicit.

```sh
python3 tools/corpus_review/capture.py --verify benchmarks/review/corpus/baseline/manifest.json
python3 tools/corpus_review/capture.py --verify-source benchmarks/review/corpus/final/manifest.json
python3 tools/corpus_review/check_review.py --capture benchmarks/review/corpus/final/manifest.json --contracts benchmarks/review/corpus/contracts-v2.json --require-webfold-pass
python3 tools/corpus_review/capture.py --self-test
python3 tools/corpus_review/check_review.py --controls
python3 tools/corpus_review/table_controls.py
```

`--verify-source` also compares current Webfold source/build hashes. `--verify-current`
additionally checks the original upstream checkout and executable paths. The
standard repository check invokes the portable source-bound final gate.

To recapture, restore the pinned upstream checkout at
`/tmp/webfold-review-html-extractor`; the adapter manifest currently contains that
local patch. Restore the locked dependencies, then:

```sh
cargo test --offline --locked --manifest-path tools/corpus_review/Cargo.toml
cargo build --release --offline --locked --manifest-path tools/corpus_review/Cargo.toml
python3 tools/corpus_review/capture.py --adapter tools/corpus_review/target/release/webfold-corpus-review --out /tmp/webfold-new-capture
python3 tools/corpus_review/check_review.py --capture /tmp/webfold-new-capture/manifest.json --contracts benchmarks/review/corpus/contracts-v2.json --require-webfold-pass
```

An alternate Cargo target directory changes the executable path. Capture options
must point at the actual built executable. Source archives retain the manifests
and locks; the local upstream patch path is a build prerequisite, not a relocatable
dependency claim.
