# axe-core: what the last rules need

**Date:** 2026-11-25. **Branch:** `yokoszn/axe-100` (PR webfold-ai/webfold#208).
**Bench:** webfold-ai/webfold-bench#48, `axe-bench/results/2026-11-24/report.md`.
**Operately:** `axe-p7-the-seven-rules-Dgq5DzjFMjEPvnc1npGZrL` (project
`axe-core-in-rust-105-of-C3rwf6y3aNl2Pw7u49Pjyy`).

## Where the port stands

**105 of 105 rules implemented**, machine-checked: the committed rule list is generated from
axe-core 4.14.0's own `lib/rules/<id>.json` by `scripts/axe_rule_list.py`, and the test in
`src/lighthouse/axe/mod.rs` fails naming any rule the port does not register.
`scripts/seo_coverage.py --require-full` prints
`axe-core rules: 105/105 implemented; 66 with a Lighthouse audit, 39 axe-only` and exits 0.

The port is **not** yet in full agreement with axe-core. The bench compares every rule on every
page — 105 rules × 210 pages = **22,050 pairs**:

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
