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
