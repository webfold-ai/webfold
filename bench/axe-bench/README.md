# The axe-core bench

Compares **webfold's own axe-core port** (Rust, no browser, no Node — the rules in
`src/lighthouse/axe/` of the webfold repository) against **axe-core 4.14.0** (the npm package,
in a real Chromium) on the same pages, **rule by rule**.

## Why this bench exists

Lighthouse's accessibility category reads **66** of axe-core 4.14.0's **105** rules: one audit per
axe rule id. The Lighthouse comparison (48 fixtures, 411 accessibility pairs) can therefore say
nothing about the other 39 — they produce no Lighthouse audit, so they cannot appear in any
number. This bench is the evidence for all 105: one page built to break each rule, run through
both tools, and the two verdicts compared.

## What it measures

For each of the 105 rules:

- the fixture that breaks the rule (`fixtures/<rule-id>/`) and the page that satisfies it
  (`fixtures/<rule-id>-pass/`),
- axe-core's verdict on the breaking page and the number of nodes it reported,
- webfold's verdict on the same page and the number of nodes it reported,
- how the two verdicts compare: **agreed**, **incomplete by design** (webfold cannot compute the
  fact the rule needs and says so instead of passing — the port's honesty rule), or
  **disagreed**.

The report also holds the whole matrix: every rule on every page, 105 × 210 pairs.

## Files

| File | Purpose |
|---|---|
| `gen_fixtures.py` | Writes `fixtures/`: one page per rule, built to break that rule, plus the page that satisfies it, plus `fixtures/ground_truth.json`. Deterministic. |
| `axe_runner.js` | The axe-core side: axe-core 4.14.0 in a Chromium, one page load per page. |
| `fixture_server.py` | Serves the fixture directory on 127.0.0.1 over plain HTTP (the sibling benchmark's server, without TLS). |
| `adapters.py` | Finds the webfold runner and the browser, builds both command lines, and reduces each tool's output to one verdict per rule. |
| `analysis.py` | All scoring and the report. Pure functions of the results dict. |
| `run_bench.py` | Runs everything, writes `results/<UTC date>/results.json.gz`, then `report.md`. |
| `test_bench.py` | Unit tests: fixture determinism and coverage, the adapters, the scoring, the report. |
| `axe-test.sh` | The bench's own gate: the unit tests, and (with `--run`) the bench itself. |
| `negative-controls.sh` | The two mutations that must turn the measurement red, and the check that they do. |
| `webfold-build.txt` | The build of the webfold runner the committed results measured. |
| `results/<UTC date>/results.json.gz` | Every run: the two verdicts per rule per page, the timings, the metadata. |
| `results/<UTC date>/report.md` | Rendered from `results.json.gz` alone. |

`fixtures/`, `.tools/` and `results/*/raw/` are generated and are not committed.

## Running

```sh
# one-time: axe-core 4.14.0 and the browser driver (npm, under .tools/).
# `puppeteer` brings a Chrome with it; with `puppeteer-core` the machine needs a Chromium.
npm install --prefix .tools axe-core@4.14.0 puppeteer@24.16.0

# the webfold runner: the port's own runner, built on the build box
#   cargo build --release --example axe_dump -p webfold \
#       --no-default-features --features native,osint,secrets,bundled-fonts
cp <the built axe_dump> .tools/bin/axe_dump

python3 -m unittest -v            # the unit tests
python3 run_bench.py --out results/$(date -u +%F)
python3 run_bench.py --rules 'image-alt,button-name' --out /tmp/x   # a subset
```

Options: `--out DIR`, `--rules a,b`, `--skip-axe`, `--skip-webfold`, `--timeout S`.

The runner finds the browser in `AXE_BENCH_CHROME`, `/usr/bin/chromium`, `/usr/bin/google-chrome`
or the one the npm driver brought with it; and the webfold runner in `WEBFOLD_AXE_BIN`,
`.tools/bin/axe_dump` or the box's release build.

The driver version is not verdict-sensitive: running the axe side of the whole matrix under
`puppeteer@23.11.1` (Chrome 131.0.6778.204) and under `puppeteer@24.16.0` (Chrome 139.0.7258.66)
changed **0 of the 22050** rule × page verdicts (measured 2026-11-27). `adapters.py` pins 24.16.0;
the acceptance run below used 23.11.1, and the report names the Chrome it ran in.

## The acceptance run, 2026-11-26 (the axe P7 fixes merged)

`run-rerun.sh` (at the repo root) is that run: the same 105 rules × 210 pages at the merged
head, on the build box.
Result, in `results/2026-11-26/`:

| | 2026-11-24 (pre-P7) | 2026-11-26 (merged head) |
|---|---|---|
| each rule's own breaking page | 96 agree, 2 incomplete by design, **7 disagree** | 103 agree, 2 incomplete by design, **0 disagree** |
| each rule's passing page | 102 agree, 1 incomplete, 2 disagree | 104 agree, 1 incomplete, 0 disagree |
| the whole matrix, 22050 pairs | 21970 agree, 9 incomplete, 71 differ | 22007 agree, 14 incomplete, 29 differ, 0 uncomparable |

The seven that moved are exactly the seven the P7 plan named — `css-orientation-lock`,
`duplicate-id-aria`, `form-field-multiple-labels`, `image-redundant-alt`, `no-autoplay-audio`,
`presentation-role-conflict`, `table-fake-caption` — and no rule's own page changed the other way.
The false passes on *other* rules' pages closed too (`aria-allowed-role` on the
`aria-deprecated-role` page, `landmark-one-main` on `aria-hidden-body`, `target-size` on
`nested-interactive`, `color-contrast` on three pages): 42 pairs gone, and the 5 pairs that
appeared are all webfold saying `Incomplete` where axe decided — the honesty path, not a pass.

Two things the runner must be, and one it still is not:

- **Built with `bundled-fonts`.** Without the feature `render::FontBook::bundled()` is `None` and
  the layout measures text with the legacy bitmap metrics, so the boxes a rule reads are boxes no
  real run produces. Measured 2026-11-27 with the same tree: a runner built without it reported
  `scrollable-region-focusable` **pass** where axe says violation (a false pass) and `skip-link`
  **not-applicable** where axe says violation; with the feature on, both agree. The line in
  `run-rerun.sh` now says so, and it fails the run if the build fails instead of measuring
  whatever binary was already there.
- **The same tree it names.** `webfold-build.txt` carries the branch, commit, feature set and
  driver, and the report prints it beside the runner's sha256.
- **One pair still misses a violation.** On the `table-fake-caption` fixture axe reports
  `td-has-header` and webfold reports not-applicable: `is_large_data_table`
  (`src/lighthouse/axe/structure/tables.rs:578`) asks `is_data_table` (`:130`), which needs a `th`,
  a `thead`, a `caption` or a `summary` — this table has none, so the rule does not apply, while
  axe's `data-table-large-matches` reaches the same table through `isDataTable`'s full chain. P7
  added that chain as `is_data_table_by_axe` for `table-fake-caption` only, deliberately, so this
  pair is pre-existing and unchanged; it is the next table task, and this bench is where it will
  show.

## The negative controls

`negative-controls.sh` runs the two mutations that must turn the measurement red, and checks
that the report says so:

| Control | The mutation | What must change |
|---|---|---|
| NC-A | the `image-alt` fixture's image gets an alt, so the page satisfies the rule | the report lists the fixture under "the fixtures that did not break their rule", and the rule's own row says axe-core passed it |
| NC-B | the webfold side is a stub that passes every rule | the rule is counted as a disagreement, and the report names the kind of difference |

```sh
bash axe-bench/negative-controls.sh
```

Both fire.

## The fixtures

The pages are synthetic: a small template (`<!DOCTYPE html>`, `lang`, a title, a `<main>` with an
`<h1>`) with one planted condition each. They are a statement about this bench, not a claim about
real sites.

Every fixture was checked against axe-core 4.14.0 itself: each one breaks the rule it was built
for. Twelve of the 105 rules cannot be broken in the way one would expect, because axe-core
4.14.0 never fails them — it reports them as "needs review" (`incomplete`) instead:

| Rule | Why axe-core never fails it |
|---|---|
| `aria-braille-equivalent` | the rule is marked "review on fail" |
| `bypass` | the rule is marked "review on fail" |
| `duplicate-id-aria` | the rule is marked "review on fail" |
| `form-field-multiple-labels` | the check has no failure message at all |
| `frame-title-unique` | the rule is marked "review on fail" |
| `hidden-content` | the check returns "needs review" for hidden content |
| `identical-links-same-purpose` | the rule is marked "review on fail" |
| `no-autoplay-audio` | the rule is marked "review on fail" |
| `p-as-heading` | the check returns "needs review" when the paragraph above looks the same |
| `server-side-image-map` | the check never decides |
| `th-has-data-cells` | the check returns "needs review" |
| `audio-caption`, `video-caption` | the check returns "needs review" when there is no track |

`frame-focusable-content` is the other case: axe-core does not test same-origin frames in this
harness, so the rule does not apply to the page at all.

The ground truth records which of the three axe-core verdicts each fixture is expected to produce
(`violation`, `incomplete`, `not-applicable`), and the report says which fixtures did not break
their rule.

## Limits

- The pages are synthetic, one planted condition each. Real pages combine conditions.
- The two tools do not see the same page: axe-core runs in Chromium and webfold runs on webfold's
  own engine, so a rule that reads layout (colour contrast, target size) is measured against two
  layout engines.
- webfold's runner is the product's own pipeline — the one the Lighthouse route runs — so it
  crawls the fixture server, probes it and renders the page, and it fetches the page itself more
  than once. axe-core fetches each fixture page exactly once. The report gives both numbers,
  measured at the fixture server.
- axe-core reports some rules as `incomplete` and never as a violation. For those the fixture's
  expected verdict is `incomplete`, and the table says so.
- Every rule is passed to axe-core explicitly, so the three rules axe-core ships disabled
  (`aria-roledescription`, `duplicate-id`, `duplicate-id-active`, `color-contrast-enhanced`,
  `landmark-complementary-is-top-level`, `meta-refresh-no-exceptions`, `target-size`,
  `audio-caption`, `identical-links-same-purpose`) run here too.
- The webfold runner is the port's own runner, built from the port's branch; the bench measures
  that build, and the report names its path, profile and sha256.
