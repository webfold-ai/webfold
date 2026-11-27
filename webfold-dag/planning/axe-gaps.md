# axe-core in full: 105 of 105

**Date:** 2026-11-24. **Branch:** `yokoszn/axe-100` (base `origin/claude/charming-bell-llvlqb`, PR
webfold-ai/webfold#191 — the SEO/Lighthouse work this builds on).
**Operately:** `axe-core-100-in-rust-…` (see the task list at the end).
**Who implements:** pi agents. Claude plans, dispatches and reviews.

## What is missing, measured

axe-core is **MPL-2.0**. The version the incumbent runs is fixed by the benchmark: Lighthouse
13.6.0 depends on **axe-core 4.14.0**, and axe-core 4.14.0 ships **105 rules**.

| | rules |
|---|---|
| axe-core 4.14.0 (the incumbent's version) | **105** |
| ported in `src/lighthouse/axe/` | 66 |
| **missing** | **39** |

The 66 that exist are exactly the axe rules Lighthouse's accessibility category reads
(`core/audits/accessibility/*.js`, one audit per axe rule id): **66 of 66, zero missing**. The
other 39 axe rules produce no Lighthouse audit, so **no comparison number has ever seen them** —
which is why the 99.0% / 98.8% / 77.0% figures say nothing about them.

Two more facts the port has to be told:

1. **The port is one version behind.** The impacts and tags were taken from axe-core **4.11.0**.
   Five of the 66 ported rules have different tags in 4.14.0 (`aria-hidden-body`,
   `aria-hidden-focus`, `label-content-name-mismatch`, `target-size`, `valid-lang` — the RGAA
   references moved from `RGAA-7.1.1`/`RGAA-8.7.1` to `RGAA-10.8.1`/`RGAA-8.8.1`, and
   `label-content-name-mismatch` lost its `experimental` tag). They must be corrected, because
   the incumbent is what the port is measured against.
2. **axe-core 4.14.0 added one rule** since 4.11.0: `aria-tab-name`.

## The rule set to port, and who owns it

One owner per file, the rule the port already states: `aria.rs` (ARIA rules), `names.rs` (names
and labels), `structure.rs` (lists, tables, headings, landmarks, language, document), `visual.rs`
(colour, target size, meta tags, media).

| group | file | rules | count |
|---|---|---|---|
| **aria** | `src/lighthouse/axe/aria.rs` + `aria/` | `aria-braille-equivalent`, `aria-roledescription`, `aria-tab-name` | 3 |
| **names** | `src/lighthouse/axe/names.rs` + `names/` | `label-title-only`, `nested-interactive`, `role-img-alt`, `summary-name` | 4 |
| **structure** | `src/lighthouse/axe/structure.rs` + `structure/` | `duplicate-id`, `duplicate-id-active`, `empty-table-header`, `focus-order-semantics`, `frame-focusable-content`, `frame-tested`, `frame-title-unique`, `hidden-content`, `landmark-banner-is-top-level`, `landmark-complementary-is-top-level`, `landmark-contentinfo-is-top-level`, `landmark-main-is-top-level`, `landmark-no-duplicate-banner`, `landmark-no-duplicate-contentinfo`, `landmark-no-duplicate-main`, `landmark-unique`, `meta-refresh-no-exceptions`, `meta-viewport-large`, `page-has-heading-one`, `p-as-heading`, `region`, `scope-attr-valid`, `scrollable-region-focusable` | 23 |
| **visual** | `src/lighthouse/axe/visual.rs` + `visual/` | `area-alt`, `audio-caption`, `avoid-inline-spacing`, `blink`, `color-contrast-enhanced`, `css-orientation-lock`, `marquee`, `no-autoplay-audio`, `server-side-image-map` | 9 |

Plus **P0**, before the groups: the five stale tag sets above.

## The rule of the port, stated once

axe-core's own source is at `/home/ctown/.cache/axe-core-src/axe-core-4.14.0` (the tag `v4.14.0`).
For every rule:

- `lib/rules/<id>.json` gives the **id**, the **impact**, the **tags** and the **selector** — the
  metadata the port carries verbatim;
- `lib/rules/<id>.js` and `lib/checks/<check>.js` give the **semantics** — what the rule decides.

**Read them; do not copy them.** The port is written in Rust, over webfold's own document,
cascade, accessible-name computation and layout. No JavaScript is translated line by line and no
axe code is vendored — the repository's rule is "no vendored or copied third-party code", and the
axe-core licence (MPL-2.0) is not a licence to paste. This is a re-implementation from the
algorithms, exactly as the SeekStorm and Lantern ports were.

**The honesty rule stays, and it is enforced by a test, not by good intentions:** a rule that
needs a fact webfold cannot compute returns `Outcome::Incomplete` with the reason. It never passes
by default. Every rule that has such a case carries an **"undecided" test** — the page where the
fact is missing, asserted to be `Incomplete` and not `Pass`. The port already does this
(`color_contrast_undecided_over_a_background_image`, `target_size_undecided_without_layout`), and
every rule added here follows the same pattern. A rule whose facts are always computable says so
in its check's doc comment, and names the facts it reads.

**One owner.** The other session that wrote the first wave of this plan has paused its axe parts,
so this line has a single owner: the orchestrator, with pi agents implementing.

## What each rule must come with

1. **A `RuleDef` entry** in the group's `RULES`: `id`, `impact`, `tags` (from axe's JSON, in axe's
   order), `check`.
2. **A check function** in the group's submodule — one file per family, as the port already does
   (`aria/attrs.rs`, `aria/roles.rs`, `structure/tables.rs`, `visual/contrast.rs`, …).
3. **A `rule_cases!` entry** in the group's `tests.rs`: the failing HTML with its node count, the
   passing HTML, and the HTML with nothing to select. One test per rule, as the port already does.
4. **A negative control**: the test must go red when the check is broken. Say which line you
   changed.

## Acceptance, in order

1. **105 of 105.** The port implements every rule axe-core 4.14.0 ships. The count is checked by
   a test that reads axe's own rule list (the same list the bench uses) — not by a number typed
   into a comment.
2. **Every rule has a test** (105 rules, 105 `rule_cases!` entries) and every test has a stated
   negative control.
3. **The five stale tag sets are corrected** to axe-core 4.14.0's tags.
4. **The coverage table still holds**: `python3 scripts/seo_coverage.py --require-full` exits 0,
   and the axe part of it now covers 105 rules.
5. **The gate holds**: `cargo test -p webfold --lib --bins` — the same failures as `main` (24, in
   files this work does not touch: 22 in `browser_acquisition_review`, `saas_boundary`, and
   `search_platform`), and no new one. Clippy: the base's own errors, none new. The perimeter:
   every file under 1,500 lines, every directory at or under 12 `.rs` files.
6. **The bench is re-run** at the new head: Lighthouse 13.6.0 against the same 48 fixtures, and
   the accessibility category must still be at **100% agreement over 411 pairs with zero
   disagreements in either direction**. The new rules do not appear in Lighthouse's own audits, so
   they cannot change that number — which is precisely why they need a bench of their own:
   **the 39 rules must be measured against axe-core directly**, rule by rule, on pages built to
   break that rule. That comparison is part of this work (P6).

## The honest limit of the comparison

Lighthouse's accessibility category reads 66 axe rules. The other 39 are not in any Lighthouse
audit, so a Lighthouse comparison **cannot** show them to be right or wrong. The evidence for them
is a **direct axe-core comparison**: the same page run through axe-core 4.14.0 (the npm package,
under the bench's `.tools/`) and through webfold's port, rule by rule, on pages built to break that
rule. The measurement is: for each rule, the set of nodes webfold reports and the set axe reports,
compared. The acceptance is that they agree on the rule's verdict, and where webfold cannot
compute the fact, that it says `Incomplete` with a reason instead of passing.

## The parts, and who owns which files

| part | task | files owned | model |
|---|---|---|---|
| **P0** | the five stale tag sets | `src/lighthouse/axe/{aria,names,structure,visual}.rs` (the `tags` arrays only) | MiniMax-M2.7 |
| **P1** | the three ARIA rules | `src/lighthouse/axe/aria.rs`, `src/lighthouse/axe/aria/**` | MiniMax-M2.7 |
| **P2** | the four name rules | `src/lighthouse/axe/names.rs`, `src/lighthouse/axe/names/**` | MiniMax-M2.7 |
| **P3** | the 23 structure rules | `src/lighthouse/axe/structure.rs`, `src/lighthouse/axe/structure/**` | MiniMax-M3 |
| **P4** | the nine visual rules | `src/lighthouse/axe/visual.rs`, `src/lighthouse/axe/visual/**` | MiniMax-M2.7 |
| **P5** | the rule-count test and the coverage table | `src/lighthouse/axe/mod.rs`, `scripts/seo_coverage.py`, `docs/seo/incumbents/lighthouse-axe.md` | MiniMax-M2.7 |
| **P6** | the axe-core rule-by-rule bench | `webfold-bench` (a new `axe-bench/`), `scripts/` | MiniMax-M3 |

Order: **P0 → (P1, P2, P4 in parallel) → P3 → P5 → P6**. P3 is last of the rule groups because it
is the biggest and the others touch the same `mod.rs` wiring; P5 needs the rule set to be complete
before it can count it; P6 needs the rules to exist before it can measure them.

The parts that touch `src/lighthouse/axe/mod.rs` are sequenced, not parallel: `mod.rs` gets one
line per group.

## The rules every part works under

1. **No new crate**, no vendored third-party code, no copied axe source. `Cargo.toml` and
   `Cargo.lock` do not change.
2. **Only the files your part owns.** The four group files and their subdirectories are disjoint;
   `mod.rs` belongs to P5.
3. **A test per rule, with a negative control** — the mutation that turns it red, stated.
4. **Never a live axe-core call in a Rust test.** The axe comparison belongs to the bench (P6),
   which may use the npm package under `.tools/`.
5. **Perimeter**: every file under 1,500 lines, every directory at or under 12 `.rs` files
   (`src/lighthouse/axe/` has 5 at the top level; the subdirectories have room).
6. **The commit identity** is `Claude Sonnet 5.5 <noreply@anthropic.com>`, and **every commit
   message carries the Operately task id**.
7. **Never push.** The orchestrator pushes and opens the PR.
8. **A number without an evidence row does not exist.**

## The vehicle, after the first wave failed

The first dispatch ran the builds on the workstation, in the shared `cargo-slot` lane, whose scope
is capped at `MemoryMax=3500M`. webfold's dependency tree does not fit in one 3.5 GB rustc: the
kernel killed the build inside the scope, and the agent with it. Nothing was wrong with the plan;
the build was in the wrong place.

**The build goes on the build box** (`ctown-admin@10.0.63.10`: 71 GB of RAM, 8 cores, 116 GB free),
through the repository's own gate path:

```sh
~/.claude/bin/box-run /home/ctown/orca/workspaces/webfold-fresh/axe-100 -- bash axe-test.sh lighthouse::axe
```

`axe-test.sh` lives at the worktree root and runs the crate's tests on the box. The workstation
runs **one** agent at a time, and it runs **no cargo at all** — the agent edits, the box verifies.
That is the whole vehicle:

| | who | how many |
|---|---|---|
| the plan, the briefs, the review | Claude | one |
| the implementation | a pi agent (`minimax`, `MiniMax-M2.7` / `MiniMax-M3`) | **one at a time** |
| the build and the tests | the build box, through `box-run` | one at a time |

## How the orchestrator verifies

After each part: the part's own tests; the whole crate (the same 24 base failures, no more); clippy
on the touched files; the perimeter; the count of rules (105 at the end); and a **read of the diff**,
not a read of the agent's report.

# axe-core: what the last rules need

**Date:** 2026-11-25. **Branch:** `yokoszn/axe-100` (PR webfold-ai/webfold#208).
**Bench:** webfold-ai/webfold-bench#48, `axe-bench/results/2026-11-24/report.md`.
**Operately:** `axe-p7-the-seven-rules-Dgq5DzjFMjEPvnc1npGZrL` (project
`axe-core-in-rust-105-of-C3rwf6y3aNl2Pw7u49Pjyy`).

## Where the port stands

**State on 2026-11-27: the seven are closed.** The P7 fixes are in `origin/main` (`bcd26ac3` —
webfold#225 the bench, #226 the false passes and selectors, #227/#229 the render facts, iotadb#53),
and the bench has been re-run at that head twice: **webfold#231** (the acceptance run,
`bench/axe-bench/results/2026-11-26/`) and **webfold#232** (the last unexplained pair,
`results/2026-11-27/`).

| | 2026-11-24 (the run that drove P7) | 2026-11-26, merged head | 2026-11-27, + #232 |
|---|---|---|---|
| each rule's own breaking page: agree / incomplete / disagree | 96 / 2 / 7 | 103 / 2 / 0 | 103 / 2 / 0 |
| each rule's passing page | 102 / 1 / 2 | 104 / 1 / 0 | 104 / 1 / 0 |
| whole matrix, 22,050 pairs: agree / incomplete / differ | 21,970 / 9 / 71 | 22,007 / 14 / 29 | 22,008 / 14 / 28 |

§4's four items, measured rather than asserted:

1. **No false pass anywhere in the matrix — met.** No pair in 22,050 has webfold reporting `pass` or
   `not-applicable` where axe-core reports a violation or an incomplete.
2. **The seven own-page disagreements move to `agree` — met**, and no rule's own page moved the
   other way. The two `incomplete` are `avoid-inline-spacing` and `frame-focusable-content`, the
   honesty rule working as designed.
3. **The applicability classes shrink** — 28 pairs remain, all axe `not-applicable`/`pass` against
   webfold `pass`/`not-applicable`/`incomplete`, named per page in the report's §6. The 54
   selector/matches pairs of §3 are closed.
4. **The results are committed and the counts are generated from them**, never typed.

Two runner defects the acceptance run exposed are fixed in #231, both measured: the runner had been
built without `bundled-fonts` (legacy bitmap metrics instead of the product's fonts — that build
reported `scrollable-region-focusable` pass where axe says violation, 101/2/2 instead of 103/2/0),
and the run script did not stop when the build failed (a stale binary was measured).

Everything below is the 2026-11-24 measurement and the plan it produced. It is kept as the record
of what the work was for, not as the current state.

**105 of 105 rules implemented**, machine-checked: the committed rule list is generated from
axe-core 4.14.0's own `lib/rules/<id>.json` by `scripts/axe_rule_list.py`, and the test in
`src/lighthouse/axe/mod.rs` fails naming any rule the port does not register.
`scripts/seo_coverage.py --require-full` prints
`axe-core rules: 105/105 implemented; 66 with a Lighthouse audit, 39 axe-only` and exits 0.

At the 2026-11-24 head the port was **not** in full agreement with axe-core. The bench compares
every rule on every page — 105 rules × 210 pages = **22,050 pairs**:

| outcome | pairs | share |
|---|---|---|
| agree | 21,970 | 99.64% |
| disagree | 71 | 0.32% |
| webfold incomplete by design | 9 | 0.04% |

On **each rule's own breaking page** — the comparison that matters — **96 agree, 2 are incomplete
by design, 7 disagree.**

## 1. The disagreements that are wrong in the dangerous direction

These are the ones that must be fixed first: webfold says **`Pass`** where axe-core does **not**.
A false pass is the only outcome the port's honesty rule forbids outright.

| page | rule | axe-core | webfold | what it needs |
|---|---|---|---|---|
| `aria-deprecated-role` | `aria-allowed-role` | violation (1) | **pass** | axe only reports `aria-allowed-role` when the element's implicit role forbids the explicit one; the port's allowed-role table appears to accept the combination the fixture plants. It needs axe's per-role table (`lib/standards/aria-roles.js` → `allowedRoles`) checked against the **element's own implicit role**, not just ARIA validity. |
| `aria-hidden-body` | `landmark-one-main` | violation (1) | **pass** | the page has a landmark structure axe still judges; the port skipped it. It needs the rule to run when `<body aria-hidden="true">` hides the **content** (axe does not treat the whole body as removed from the tree for this rule). |
| `css-orientation-lock` | `css-orientation-lock` | violation (1) | **pass** | the fixture hides content behind an `orientation` media query. The port reads orientation as a **probe**; it needs the media query's **effect on the layout** — evaluate the query at both orientations and compare what is laid out. |
| `nested-interactive` | `target-size` | violation (2) | **pass** | axe measured two widgets on a page whose wrapper is interactive; the port did not apply the rule. It needs the target boxes of the **nested** widgets (the port's focusable-widget walk stops at the outer interactive element). |
| `no-autoplay-audio` | `hidden-content` | incomplete (1) | **pass** | axe could not decide and asked for review; the port passed. It needs the hidden-content rule to return `Incomplete` where the element's visibility cannot be decided — the same test the rule already has for its own page. |
| `summary-name`, `summary-name-pass`, `target-size-pass` | `color-contrast` | incomplete | **pass** (×3) | the text's background cannot be read (an image or a gradient); axe says review, the port passes. `color-contrast` already returns `Incomplete` for a background image on **its own** page — the path exists; it is not reached for these elements. It needs the same undecidable-background check on every text node, not only the page's primary one. |

**Acceptance for these:** no pair anywhere in the matrix has webfold `Pass` where axe has
`Violation` or `Incomplete`. That is a property of the whole matrix, and the bench can state it.

## 2. The seven disagreements on each rule's own page

These are correct-but-different. Three classes:

### 2a. webfold did not select the node axe selected (3)

| rule | axe | webfold | what it needs |
|---|---|---|---|
| `image-redundant-alt` | violation about the image's alt repeating adjacent text | not-applicable | axe's `selector` (`img[alt]:not([alt=""]):not([alt=""][role="presentation"])`) **plus** its `matches` predicate (the alt text appears in the text next to the image). The port's applicability does not include the "text next to the image" test. |
| `presentation-role-conflict` | violation on a presentational element still in the tab order | not-applicable | axe's `selector` `[role="presentation"], [role="none"]` with the `focusable-no-name`/tab-order match. The port's selector does not include it. |
| `table-fake-caption` | violation on a table whose first row is used as a caption | not-applicable | axe's `matches` looks at the **first row spanning all columns**, not at `<caption>`; the port's rule keys on the caption element. |

The fix for all three is the same shape: **port axe's `selector` + `matches` into the rule's
applicability** (each is a few lines of DOM predicate), not a different rule body.

### 2b. webfold is stricter where axe reviews (3)

| rule | axe | webfold | what it needs |
|---|---|---|---|
| `duplicate-id-aria` | incomplete | violation | axe marks a repeated id referenced by `aria-labelledby` for **review** (the accessible name may still be computable from the first match). The port reports a violation. To agree, the port must take axe's position: `Incomplete` with the reason (that the name resolution among duplicate ids is ambiguous) — not a hard violation. |
| `form-field-multiple-labels` | incomplete | violation | axe reviews when two labels name one field; the port reports the violation. Same change: `Incomplete` with the reason. |
| `no-autoplay-audio` | incomplete | violation | axe reviews when it cannot tell whether the audio autoplays controllably; the port reports a violation. Same change, or the fact axe is missing (the media duration) made computable. |

**This is a decision, not a bug**: axe is *more conservative* here, and its own scoring treats
`incomplete` as "needs a human". Matching axe means moving these three from `Violation` to
`Incomplete` **with the reason** — which is also the honesty rule's shape.

### 2c. incomplete by design, and staying that way (2)

| rule | page | axe | webfold | the fact webfold cannot compute |
|---|---|---|---|---|
| `avoid-inline-spacing` | own page | violation | `Incomplete` | whether the text **wraps to more than one line** (the line height is `!important` in a style attribute). Closing it needs a line-box count from the layout engine, which webfold's layout does not expose per element. |
| `frame-focusable-content` | own page | not-applicable | `Incomplete` | the **frame's document** — the audit does not fetch frames. Closing it needs the audit to fetch and lay out the frame's document (the same work `frame-tested` needs). |

These two are the honesty rule working. **Do not turn them into passes.** If either fact becomes
computable (a line-box count; a fetched frame document), the rule moves to a real verdict.

## 3. The cross-page differences (71 pairs)

Most of the 71 are not wrong verdicts — they are **applicability** differences, and they are worth
knowing because they make the matrix look worse than the engine is:

| class | pairs | meaning |
|---|---|---|
| axe `not-applicable`, webfold `pass` | 30 | the port's rule ran where axe selected nothing (our applicability is looser) |
| axe `pass`, webfold `not-applicable` | 24 | axe selected and passed where our rule did not apply (our applicability is tighter) |
| axe `incomplete`, webfold `violation` | 3 | the stricter class above |
| axe `violation`, webfold `pass` / `incomplete` / `not-applicable` | 4 + 1 + 4 | the dangerous class above |
| axe `not-applicable`, webfold `incomplete` | 7 | webfold says "cannot decide" where axe says "nothing to test" — the safe direction |
| axe `incomplete`, webfold `pass` | 4 | the dangerous class above |

The 54 pairs of the first two rows are the same root cause as §2a: **the port's applicability is
its own predicate, not axe's `selector` + `matches`.** Closing them means porting each rule's
selector and matches predicate, which is mechanical and is most of the remaining work.

## 4. What "done" means

1. **No false pass anywhere in the matrix.** Every pair where axe says `Violation` or `Incomplete`
   is `Violation`, `Incomplete` or `not-applicable` on our side — never `Pass`.
2. **The seven own-page disagreements move to `agree`**, except the two incomplete-by-design rules
   (and those only if the fact becomes computable).
3. **The applicability classes shrink**: the 54 selector/matches pairs go to zero as each rule's
   selector is ported.
4. The bench is re-run at the new head and its results committed; the counts in the report are
   generated from them, never typed.

## 5. Order of work

1. **The four false passes** (§1, the `aria-allowed-role`, `landmark-one-main`,
   `css-orientation-lock`, `target-size` pairs) — a false pass is the only forbidden outcome.
2. **The three `color-contrast` reviews and the `hidden-content` review** (§1) — the same class,
   already-implemented `Incomplete` path not reached.
3. **The three applicability rules** (§2a) — port axe's selector + matches.
4. **The three stricter rules** (§2b) — a decision: match axe's `Incomplete` with the reason.
5. **The 54 selector/matches pairs** — mechanical, one rule at a time, each verified by the bench.

Each step re-runs the bench and commits the new results. A rule that moves must not move any other
rule's verdict: the bench's per-rule table is the check.



---

## 1. The axe port — what is not done

The state: axe-core **4.14.0** (the version Lighthouse 13.6.0 runs) ships **105** rules.
`src/lighthouse/axe/` implements **66**, and those 66 are exactly the rules Lighthouse's
accessibility category reads — **66 of 66, zero missing**. The other **39** produce no Lighthouse
audit, so no Lighthouse number has ever seen them.

### 1.1 The 39 rules — not ported

| group | file (the owner) | rules | count |
|---|---|---|---|
| ARIA | `src/lighthouse/axe/aria.rs` + `aria/` | `aria-braille-equivalent`, `aria-roledescription`, `aria-tab-name` | 3 |
| names | `src/lighthouse/axe/names.rs` + `names/` | `label-title-only`, `nested-interactive`, `role-img-alt`, `summary-name` | 4 |
| structure | `src/lighthouse/axe/structure.rs` + `structure/` | `duplicate-id`, `duplicate-id-active`, `empty-table-header`, `focus-order-semantics`, `frame-focusable-content`, `frame-tested`, `frame-title-unique`, `hidden-content`, `landmark-banner-is-top-level`, `landmark-complementary-is-top-level`, `landmark-contentinfo-is-top-level`, `landmark-main-is-top-level`, `landmark-no-duplicate-banner`, `landmark-no-duplicate-contentinfo`, `landmark-no-duplicate-main`, `landmark-unique`, `meta-refresh-no-exceptions`, `meta-viewport-large`, `page-has-heading-one`, `p-as-heading`, `region`, `scope-attr-valid`, `scrollable-region-focusable` | 23 |
| visual / media | `src/lighthouse/axe/visual.rs` + `visual/` | `area-alt`, `audio-caption`, `avoid-inline-spacing`, `blink`, `color-contrast-enhanced`, `css-orientation-lock`, `marquee`, `no-autoplay-audio`, `server-side-image-map` | 9 |

**How to implement them properly**

- **The metadata is data, not a decision.** `id`, `impact` and `tags` come **verbatim** from
  axe-core's own `lib/rules/<id>.json` (the source is at
  `/home/ctown/.cache/axe-core-src/axe-core-4.14.0`, the tag `v4.14.0`). The **semantics** come
  from `lib/rules/<id>.js` and `lib/checks/<name>.js`. axe-core is MPL-2.0: read the source,
  **write the Rust yourself**. No upstream code enters the tree.
- **The check is a function over `AxeCx`** — `{ doc, sheet, rects, viewport }` — and nothing else.
  A rule that needs a fact outside that tuple returns `Outcome::Incomplete` with the reason
  (**L4**).
- **The verdict is a cell.** A rule that computes a numeric verdict (contrast ratio, target size,
  tab-order distance) should return the value **with its interval**: `Cell<f32>` on the hyperbolic
  face, exact + bound, and compare against the threshold through the bound (**L1**). A rule with a
  categorical verdict returns the categorical and is not a cell — that is the honest split.
- **The landmark family is one walk.** The nine `landmark-*` rules share one accessibility-tree
  walk; writing the walk nine times is the failure mode, not the fix.
- **The test is one `rule_cases!` entry per rule** — failing HTML with its node count, passing
  HTML, HTML with nothing to select — and a **negative control**: the mutation that turns it red.
- **The acceptance**: `cargo test -p webfold --lib` shows the port's rules green; the count is
  **105**; no file over 1,500 lines; no directory over 12 `.rs` files.

### 1.2 The tag skew — five rules are a version behind

The port took its impacts and tags from axe-core **4.11.0**; the incumbent runs **4.14.0**.
Five of the 66 differ: `aria-hidden-body` and `aria-hidden-focus` (`RGAA-7.1.1` → `RGAA-10.8.1`),
`label-content-name-mismatch` (lost `experimental`), `target-size` (gained `EN-301-549v4`,
`EN-9.2.5.8`), `valid-lang` (`RGAA-8.7.1` → `RGAA-8.8.1`).

**How**: replace the five `tags` arrays with axe-core 4.14.0's, verbatim, in axe's order. Nothing
else changes — the impacts are the same.

### 1.3 The rule-count test — does not exist

Nothing checks that the port implements what axe ships. **How**: a test that reads **axe's own rule
list** (the same 105 ids the bench uses) and asserts the port implements every one; on failure it
**names the missing rules**. Not a number in a comment: a number that can drift is not evidence
(**L5**).

### 1.4 The coverage table — counts the wrong set

`scripts/seo_coverage.py --require-full` maps 1,158 incumbent entries to "a rule webfold emits or an
audit webfold registers". For axe that is **Lighthouse's 66**. It says nothing about axe's other
39, and the document `docs/seo/incumbents/lighthouse-axe.md` does not separate the two sets.

**How**: the doc states two sets — *the rules Lighthouse audits* (66) and *the rules axe ships*
(105) — and the script checks both. The coverage table's claim becomes: "every axe rule is
implemented, and every Lighthouse audit that uses one is emitted".

### 1.5 The direct axe-core bench — does not exist

The 39 rules have **no evidence at all**: Lighthouse never audits them, so no comparison number
can show them right or wrong.

**How**: a bench that, for each of the 105 rules, runs a page built to break that rule through
**axe-core 4.14.0** (the npm package) and through the port, and compares the two verdicts
rule by rule — the same shape as the Lighthouse bench (`webfold-bench` PR #47): same fixtures,
same three runs, same comparison, committed results. The acceptance is that they agree on the
verdict, and that where the port cannot compute the fact it says `Incomplete` **instead of
passing** (**L4**). A page that trips axe and passes the port is a **false pass** and is the
worst outcome in this whole list.

### 1.6 The engine's own gaps — the facts the port cannot have

These are the known, named holes; each needs a decision, not a workaround:

| gap | consequence | the honest answer |
|---|---|---|
| forced reflows are not observed (the runtime does not route `getBoundingClientRect`/`getComputedStyle` through the prototype) | `forced-reflow-insight` errors (48 pairs) | `Incomplete`; or make the runtime route the call — a real change to `src/cdp/pw` |
| layout holds facts for the first elements of the document only | `image-aspect-ratio`, `image-delivery-insight`, `image-size-responsive`, `unsized-images` error on later images | `Incomplete`, or extend the layout's fact table |
| no subresource has a start time | `network-rtt`, `network-server-latency` are not gathered | `Incomplete`, or instrument the transport |
| parse time: 230 ms on a 1 MB script against Chrome's 10 ms | `total-blocking-time`, `bootup-time`, `interactive` are overstated | model lazy parsing, or carry the gap as a stated limit |
| four fixture pages take 7.5–24 s (the resource is fetched several times across collectors) | slow pages | share one response across collectors |
| `bootup-time` is `notApplicable` for webfold (42 pairs) | the pair is undecided, not agreed | it is a coverage row, and it says so |

---
