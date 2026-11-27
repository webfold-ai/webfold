# axe-core rule-by-rule benchmark

Generated from `results.json.gz` by `run_bench.py`. Nothing in this file is edited by hand.

## 1. What was measured

- Rules compared: **105** (axe-core 4.14.0's own rule list, the one webfold's port implements)
- Pages: **210** — one page per rule built to break that rule, and one that satisfies it
- axe-core: 4.14.0 under `axe-bench/.tools/` (npm), in /home/ctown-admin/.cache/puppeteer/chrome/linux-139.0.7258.66/chrome-linux64/chrome
- webfold: the port's own runner (`/home/ctown-admin/factory/wfb-axe-bench/axe-bench/.tools/bin/axe_dump`, sha256 1cc174da09b48e67…) — cargo build --release --example axe_dump -p webfold --no-default-features --features native,osint,secrets,bundled-fonts webfold 0.2.0, branch yokoszn/axe-100, commit 4c8e9c10 (the axe port's tree) built on the build box (ctown-admin@10.0.63.10), 2026-11-24
- Transport: plain HTTP on 127.0.0.1. axe-core fetched each fixture page once (measured at the fixture server: 213 page requests over 210 pages). webfold's runner is the product's own pipeline — the one the Lighthouse route runs — so it fetched the page 11140 times over 210 pages and asked the server for 16419 paths in all (its crawl, its probes, its render)
- Run at: 2026-11-24T23:31:57+00:00

The fixtures are synthetic: a small template with one planted condition each. They are a statement about this bench, not a claim about real sites.

## 2. The counts

| Outcome | Rules |
|---|---|
| Agreed | 96 |
| Incomplete by design (webfold cannot compute the fact, and says so) | 2 |
| Disagreed | 7 |
| **Total** | **105** |

Every rule's own page breaks the rule: 105 of 105 fixtures broke their rule in axe-core, 0 did not.

On the pages that *satisfy* each rule (the second page of every rule): 102 agreed, 1 incomplete by design, 2 disagreed.

Over the whole matrix — every rule on every page, 22050 pairs — 21970 agreed, 9 were incomplete by design, 71 disagreed and 0 could not be compared.

What the differing pairs cost a reader — a wrong verdict is worse than no verdict:

| Kind | Pairs | What it is |
|---|---|---|
| **webfold reported a defect axe-core does not** | **5** | a false positive: a page called broken that is not |
| **webfold called clean what axe-core fails or leaves for review** | **12** | a false negative: the direction an audit must never get wrong |
| webfold declined to decide (`Incomplete`, with the reason) | 9 | the honesty path: no claim either way |
| label only (`pass` against `not-applicable`) | 54 | both say the page does not break the rule |
| one tool did not report the rule | 0 | not comparable |

## 3. The per-rule table

| Rule | axe-core | webfold | Outcome | webfold's reason |
|---|---|---|---|---|
| `accesskeys` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `area-alt` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-allowed-attr` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-allowed-role` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-braille-equivalent` | incomplete (1 nodes) | incomplete (1 nodes) | agree | aria-braillelabel is set but the element has no accessible text, so the braille label has no non-braille equivalent. |
| `aria-command-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-conditional-attr` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-deprecated-role` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-dialog-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-hidden-body` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-hidden-focus` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-input-field-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-meter-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-progressbar-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-prohibited-attr` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-required-attr` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-required-children` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-required-parent` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-roledescription` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-roles` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-tab-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-text` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-toggle-field-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-tooltip-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-treeitem-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-valid-attr` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `aria-valid-attr-value` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `audio-caption` | incomplete (1 nodes) | incomplete (1 nodes) | agree | The audio has no captions track; the captions may come from another source, so this needs a review. |
| `autocomplete-valid` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `avoid-inline-spacing` | violation (1 nodes) | incomplete (1 nodes) | incomplete-by-design | The line height is set in the style attribute with `!important` below 1.5, and whether the text runs over more than one line cannot be decided, so the spacin… |
| `blink` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `button-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `bypass` | incomplete (1 nodes) | incomplete (1 nodes) | agree | The page has no internal skip link, heading or main landmark that lets keyboard users bypass repeated blocks. |
| `color-contrast` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `color-contrast-enhanced` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `css-orientation-lock` | violation (1 nodes) | pass (0 nodes) | disagree |  |
| `definition-list` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `dlitem` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `document-title` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `duplicate-id` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `duplicate-id-active` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `duplicate-id-aria` | incomplete (1 nodes) | violation (2 nodes) | disagree |  |
| `empty-heading` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `empty-table-header` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `focus-order-semantics` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `form-field-multiple-labels` | incomplete (1 nodes) | violation (1 nodes) | disagree |  |
| `frame-focusable-content` | not-applicable (0 nodes) | incomplete (1 nodes) | incomplete-by-design | The frame's document could not be fetched, so its focusable content is unknown. |
| `frame-tested` | incomplete (1 nodes) | incomplete (1 nodes) | agree | The frame's document was not audited, so the frame still has to be tested. |
| `frame-title` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `frame-title-unique` | incomplete (2 nodes) | incomplete (1 nodes) | agree | The frame title "same" is used by 2 frames; every frame needs a title of its own. |
| `heading-order` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `hidden-content` | incomplete (1 nodes) | incomplete (1 nodes) | agree | There is hidden content on the page that was not analyzed; it has to be shown before it can be audited. |
| `html-has-lang` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `html-lang-valid` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `html-xml-lang-mismatch` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `identical-links-same-purpose` | incomplete (1 nodes) | incomplete (2 nodes) | agree | This link has the same name as 1 other link(s) but a different address; check whether they serve the same purpose. |
| `image-alt` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `image-redundant-alt` | violation (1 nodes) | not-applicable (0 nodes) | disagree |  |
| `input-button-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `input-image-alt` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `label` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `label-content-name-mismatch` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `label-title-only` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `landmark-banner-is-top-level` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `landmark-complementary-is-top-level` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `landmark-contentinfo-is-top-level` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `landmark-main-is-top-level` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `landmark-no-duplicate-banner` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `landmark-no-duplicate-contentinfo` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `landmark-no-duplicate-main` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `landmark-one-main` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `landmark-unique` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `link-in-text-block` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `link-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `list` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `listitem` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `marquee` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `meta-refresh` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `meta-refresh-no-exceptions` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `meta-viewport` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `meta-viewport-large` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `nested-interactive` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `no-autoplay-audio` | incomplete (1 nodes) | violation (1 nodes) | disagree |  |
| `object-alt` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `p-as-heading` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `page-has-heading-one` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `presentation-role-conflict` | violation (1 nodes) | not-applicable (0 nodes) | disagree |  |
| `region` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `role-img-alt` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `scope-attr-valid` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `scrollable-region-focusable` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `select-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `server-side-image-map` | incomplete (1 nodes) | incomplete (1 nodes) | agree | The image is a server-side image map: a server-side image map must not be used. |
| `skip-link` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `summary-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `svg-img-alt` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `tabindex` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `table-duplicate-name` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `table-fake-caption` | violation (1 nodes) | not-applicable (0 nodes) | disagree |  |
| `target-size` | violation (2 nodes) | violation (2 nodes) | agree |  |
| `td-has-header` | violation (1 nodes) | violation (9 nodes) | agree |  |
| `td-headers-attr` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `th-has-data-cells` | incomplete (1 nodes) | incomplete (1 nodes) | agree | The header cell has no data cell that it applies to. |
| `valid-lang` | violation (1 nodes) | violation (1 nodes) | agree |  |
| `video-caption` | incomplete (1 nodes) | incomplete (1 nodes) | agree | The video has no captions track; add a track with kind="captions". |

## 4. The rules webfold could not decide

These are the rules where webfold returned `Incomplete` and said why. The honesty rule is the port's: a rule that needs a fact webfold cannot compute does not pass by default.

- **`avoid-inline-spacing`** — line-height set to important in a style attribute. The line height is set in the style attribute with `!important` below 1.5, and whether the text runs over more than one line cannot be decided, so the spacing cannot be judged.
- **`frame-focusable-content`** — a frame with focusable content and tabindex=-1 (axe-core does not test the frame in this harness, so the rule does not apply to the page). The frame's document could not be fetched, so its focusable content is unknown.

## 5. The disagreements

| Rule | axe-core | webfold | The difference | The fixture plants |
|---|---|---|---|---|
| `css-orientation-lock` | violation | pass | webfold did not detect what axe-core detected | a media query that rotates the content in portrait |
| `duplicate-id-aria` | incomplete | violation | webfold is stricter: axe-core marks the rule for review | an aria-labelledby pointing at a repeated id |
| `form-field-multiple-labels` | incomplete | violation | webfold is stricter: axe-core marks the rule for review | two labels for one field |
| `image-redundant-alt` | violation | not-applicable | webfold's rule did not select the node axe-core selected | the alt text repeats the text next to the image |
| `no-autoplay-audio` | incomplete | violation | webfold is stricter: axe-core marks the rule for review | an audio element that plays itself with no way to stop it |
| `presentation-role-conflict` | violation | not-applicable | webfold's rule did not select the node axe-core selected | a presentational element that is still in the tab order |
| `table-fake-caption` | violation | not-applicable | webfold's rule did not select the node axe-core selected | a first row used as a caption |

Grouped by what the difference is:

- **webfold did not detect what axe-core detected** — `css-orientation-lock`
- **webfold is stricter: axe-core marks the rule for review** — `duplicate-id-aria`, `form-field-multiple-labels`, `no-autoplay-audio`
- **webfold's rule did not select the node axe-core selected** — `image-redundant-alt`, `presentation-role-conflict`, `table-fake-caption`

The same, on the pages that satisfy each rule:

| Rule | axe-core | webfold | The difference |
|---|---|---|---|
| `image-redundant-alt` | pass | not-applicable | webfold's rule did not apply to the page |
| `presentation-role-conflict` | pass | not-applicable | webfold's rule did not apply to the page |

## 6. Every disagreement on every page

| Page | Rule | axe-core | webfold | The difference |
|---|---|---|---|---|
| `area-alt` | `identical-links-same-purpose` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `area-alt-pass` | `identical-links-same-purpose` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `aria-command-name` | `identical-links-same-purpose` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `aria-deprecated-role` | `aria-allowed-role` | violation | pass | webfold did not detect what axe-core detected |
| `aria-hidden-body` | `color-contrast` | pass | not-applicable | webfold's rule did not apply to the page |
| `aria-hidden-body` | `color-contrast-enhanced` | pass | not-applicable | webfold's rule did not apply to the page |
| `aria-hidden-body` | `landmark-one-main` | violation | pass | webfold did not detect what axe-core detected |
| `aria-hidden-body` | `region` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `aria-roles` | `aria-allowed-role` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `css-orientation-lock` | `css-orientation-lock` | violation | pass | webfold did not detect what axe-core detected |
| `duplicate-id` | `duplicate-id-aria` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `duplicate-id-active` | `duplicate-id-aria` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `duplicate-id-active-pass` | `duplicate-id-aria` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `duplicate-id-aria` | `duplicate-id-aria` | incomplete | violation | webfold is stricter: axe-core marks the rule for review |
| `duplicate-id-pass` | `duplicate-id-aria` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `form-field-multiple-labels` | `form-field-multiple-labels` | incomplete | violation | webfold is stricter: axe-core marks the rule for review |
| `form-field-multiple-labels` | `target-size` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `form-field-multiple-labels-pass` | `target-size` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `hidden-content` | `avoid-inline-spacing` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `identical-links-same-purpose` | `link-in-text-block` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `identical-links-same-purpose-pass` | `link-in-text-block` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `image-alt` | `image-redundant-alt` | pass | not-applicable | webfold's rule did not apply to the page |
| `image-alt-pass` | `image-redundant-alt` | pass | not-applicable | webfold's rule did not apply to the page |
| `image-redundant-alt` | `image-redundant-alt` | violation | not-applicable | webfold's rule did not select the node axe-core selected |
| `image-redundant-alt-pass` | `image-redundant-alt` | pass | not-applicable | webfold's rule did not apply to the page |
| `input-image-alt` | `target-size` | pass | not-applicable | webfold's rule did not apply to the page |
| `input-image-alt-pass` | `target-size` | pass | not-applicable | webfold's rule did not apply to the page |
| `label-pass` | `target-size` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `label-title-only` | `duplicate-id-aria` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `label-title-only-pass` | `target-size` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `link-name` | `identical-links-same-purpose` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `link-name` | `target-size` | pass | not-applicable | webfold's rule did not apply to the page |
| `link-name-pass` | `link-in-text-block` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `link-name-pass` | `target-size` | pass | not-applicable | webfold's rule did not apply to the page |
| `nested-interactive` | `link-in-text-block` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `nested-interactive` | `target-size` | violation | pass | webfold did not detect what axe-core detected |
| `nested-interactive-pass` | `link-in-text-block` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `no-autoplay-audio` | `hidden-content` | incomplete | pass | webfold passed what axe-core left for review |
| `no-autoplay-audio` | `no-autoplay-audio` | incomplete | violation | webfold is stricter: axe-core marks the rule for review |
| `object-alt-pass` | `aria-prohibited-attr` | pass | violation | the two verdicts differ |
| `presentation-role-conflict` | `image-alt` | pass | not-applicable | webfold's rule did not apply to the page |
| `presentation-role-conflict` | `image-redundant-alt` | pass | not-applicable | webfold's rule did not apply to the page |
| `presentation-role-conflict` | `nested-interactive` | pass | not-applicable | webfold's rule did not apply to the page |
| `presentation-role-conflict` | `presentation-role-conflict` | violation | not-applicable | webfold's rule did not select the node axe-core selected |
| `presentation-role-conflict-pass` | `image-alt` | pass | not-applicable | webfold's rule did not apply to the page |
| `presentation-role-conflict-pass` | `image-redundant-alt` | pass | not-applicable | webfold's rule did not apply to the page |
| `presentation-role-conflict-pass` | `presentation-role-conflict` | pass | not-applicable | webfold's rule did not apply to the page |
| `role-img-alt` | `svg-img-alt` | not-applicable | violation | the two verdicts differ |
| `role-img-alt-pass` | `svg-img-alt` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `select-name-pass` | `target-size` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `server-side-image-map` | `image-redundant-alt` | pass | not-applicable | webfold's rule did not apply to the page |
| `server-side-image-map-pass` | `image-redundant-alt` | pass | not-applicable | webfold's rule did not apply to the page |
| `skip-link` | `avoid-inline-spacing` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `skip-link` | `link-in-text-block` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `skip-link` | `target-size` | pass | not-applicable | webfold's rule did not apply to the page |
| `skip-link-pass` | `avoid-inline-spacing` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `skip-link-pass` | `duplicate-id-aria` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `skip-link-pass` | `link-in-text-block` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `skip-link-pass` | `target-size` | pass | not-applicable | webfold's rule did not apply to the page |
| `summary-name` | `color-contrast` | incomplete | pass | webfold passed what axe-core left for review |
| `summary-name` | `nested-interactive` | pass | not-applicable | webfold's rule did not apply to the page |
| `summary-name` | `target-size` | pass | not-applicable | webfold's rule did not apply to the page |
| `summary-name-pass` | `color-contrast` | incomplete | pass | webfold passed what axe-core left for review |
| `summary-name-pass` | `nested-interactive` | pass | not-applicable | webfold's rule did not apply to the page |
| `summary-name-pass` | `target-size` | pass | not-applicable | webfold's rule did not apply to the page |
| `table-fake-caption` | `table-fake-caption` | violation | not-applicable | webfold's rule did not select the node axe-core selected |
| `table-fake-caption` | `td-has-header` | violation | not-applicable | webfold's rule did not select the node axe-core selected |
| `table-fake-caption` | `th-has-data-cells` | pass | not-applicable | webfold's rule did not apply to the page |
| `target-size-pass` | `color-contrast` | incomplete | pass | webfold passed what axe-core left for review |
| `td-headers-attr` | `duplicate-id-aria` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |
| `td-headers-attr-pass` | `duplicate-id-aria` | not-applicable | pass | webfold's rule ran where axe-core had nothing to select |

## 7. The fixtures that did not break their rule

None: every fixture broke the rule it was built for.

## 8. The limits

- The pages are synthetic, one planted condition each. Real pages combine conditions.
- The two tools do not see the same page: axe-core runs in Chromium and webfold runs on webfold's own engine, so a rule that reads layout (colour contrast, target size) is measured against two layout engines.
- webfold's runner is the product's own pipeline — the one the Lighthouse route runs — so it crawls the fixture server, probes it and renders the page, and it fetches the page itself more than once. axe-core fetches each fixture page exactly once. The request counts above are measured at the fixture server.
- axe-core reports some rules as `incomplete` ("needs review") and never as a violation. For those the fixture's expected verdict is `incomplete`, and the table says so.
- A rule axe-core does not run at all cannot be compared; every rule is passed to axe-core explicitly, so the three rules axe-core ships disabled run here too.

