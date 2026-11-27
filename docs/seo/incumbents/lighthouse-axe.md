# Lighthouse accessibility audits and their axe-core rules

Source: `core/audits/accessibility/*.js` (extend `AxeAudit`, `core/audits/accessibility/axe-audit.js`), weights and tags from the comments in `core/config/default-config.js` (the `accessibility` category, lines ~507-588).

How the mapping works: `AxeAudit.audit()` looks up the axe result whose `id` equals `this.meta.id`, so the Lighthouse audit id is the axe rule id. Score is `Number(rule === undefined)` (pass when axe reports no violation), `notApplicable` when axe lists the rule as inapplicable, and for informative rules the `incomplete` list is also treated as failure (`core/audits/accessibility/axe-audit.js`).

WCAG success criteria: the source does not state SC numbers for these rules. It only gives the axe tag in a comment (for example `wcag2a`, `wcag2aa`, `wcag22aa`, `best-practice`, `wcag2aaa`, `experimental`). The column below copies that tag; the SC is "not stated".

## The two sets, and the difference between them

| set | rules | what it is | how it is shown right |
|---|---:|---|---|
| **Lighthouse's accessibility audits** | **66** | the axe rules Lighthouse's accessibility category audits — one audit per axe rule id, the table below | the Lighthouse comparison: Lighthouse 13.6.0 against webfold's port |
| **axe-core's rules** | **105** | every rule axe-core **4.14.0** ships (the version Lighthouse 13.6.0 depends on) | the direct axe-core comparison, rule by rule |

The 66 are a **subset** of the 105. **39 of axe-core's rules produce no Lighthouse audit at all**,
so no Lighthouse comparison number has ever seen them: a Lighthouse accessibility score says
nothing about them, in either direction. webfold's port (`src/lighthouse/axe/`) implements all
**105**, and the ids, impacts and tags are committed at `src/lighthouse/axe/rule_ids.json`,
generated from axe-core 4.14.0's own rule descriptors (`lib/rules/<file>.json` at the tag
`v4.14.0`) by `scripts/axe_rule_list.py`.

The two sets are never the same number. "66 of 66" is the Lighthouse comparison; "105 of 105"
is the port against axe-core. The 39 axe-only rules are listed at the end of this file.

Both comparisons have now been measured at the same head. The Lighthouse accessibility category —
these 66 audits — agrees on **412 of 412** decided pairs over 48 fixtures, three runs each
(`bench/lighthouse-bench/results/2026-11-27/report.md`); the direct axe-core comparison agrees on
**every one of the 105 rules' own pages**, with 0 disagreements and no pair in 22,050 where the
port reports pass or not-applicable while axe reports a violation or needs-review
(`bench/axe-bench/results/2026-11-27/report.md`). The second number is the stronger one: the
Lighthouse fixtures trip 10 of the 66 accessibility audits, so the category percentage cannot see
a rule they do not trip — the direct comparison is what covers the rest.

| Lighthouse audit id | axe rule | WCAG SC | axe tag / impact (from config comment) | category weight | scoreDisplayMode | source file |
|---|---|---|---|---|---|---|
| `accesskeys` | `accesskeys` | not stated | Serious, best-practice | 7 | binary | `core/audits/accessibility/accesskeys.js` |
| `aria-allowed-attr` | `aria-allowed-attr` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/aria-allowed-attr.js` |
| `aria-allowed-role` | `aria-allowed-role` | not stated | Minor, best-practice | 0 | informative | `core/audits/accessibility/aria-allowed-role.js` |
| `aria-command-name` | `aria-command-name` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/aria-command-name.js` |
| `aria-conditional-attr` | `aria-conditional-attr` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/aria-conditional-attr.js` |
| `aria-deprecated-role` | `aria-deprecated-role` | not stated | Minor, wcag2a | 1 | binary | `core/audits/accessibility/aria-deprecated-role.js` |
| `aria-dialog-name` | `aria-dialog-name` | not stated | Serious, best-practice | 7 | binary | `core/audits/accessibility/aria-dialog-name.js` |
| `aria-hidden-body` | `aria-hidden-body` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/aria-hidden-body.js` |
| `aria-hidden-focus` | `aria-hidden-focus` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/aria-hidden-focus.js` |
| `aria-input-field-name` | `aria-input-field-name` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/aria-input-field-name.js` |
| `aria-meter-name` | `aria-meter-name` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/aria-meter-name.js` |
| `aria-progressbar-name` | `aria-progressbar-name` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/aria-progressbar-name.js` |
| `aria-prohibited-attr` | `aria-prohibited-attr` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/aria-prohibited-attr.js` |
| `aria-required-attr` | `aria-required-attr` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/aria-required-attr.js` |
| `aria-required-children` | `aria-required-children` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/aria-required-children.js` |
| `aria-required-parent` | `aria-required-parent` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/aria-required-parent.js` |
| `aria-roles` | `aria-roles` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/aria-roles.js` |
| `aria-text` | `aria-text` | not stated | Serious, best-practice | 7 | binary | `core/audits/accessibility/aria-text.js` |
| `aria-toggle-field-name` | `aria-toggle-field-name` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/aria-toggle-field-name.js` |
| `aria-tooltip-name` | `aria-tooltip-name` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/aria-tooltip-name.js` |
| `aria-treeitem-name` | `aria-treeitem-name` | not stated | Serious, best-practice | 7 | binary | `core/audits/accessibility/aria-treeitem-name.js` |
| `aria-valid-attr` | `aria-valid-attr` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/aria-valid-attr.js` |
| `aria-valid-attr-value` | `aria-valid-attr-value` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/aria-valid-attr-value.js` |
| `autocomplete-valid` | `autocomplete-valid` | not stated | Informational | 1 | binary | `core/audits/accessibility/autocomplete-valid.js` |
| `button-name` | `button-name` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/button-name.js` |
| `bypass` | `bypass` | not stated | Serious, wcag2a | 7 | informative | `core/audits/accessibility/bypass.js` |
| `color-contrast` | `color-contrast` | not stated | Serious, wcag2aa | 7 | binary | `core/audits/accessibility/color-contrast.js` |
| `definition-list` | `definition-list` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/definition-list.js` |
| `dlitem` | `dlitem` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/dlitem.js` |
| `document-title` | `document-title` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/document-title.js` |
| `duplicate-id-aria` | `duplicate-id-aria` | not stated | Critical, wcag2a | 10 | informative | `core/audits/accessibility/duplicate-id-aria.js` |
| `empty-heading` | `empty-heading` | not stated | Minor, best-practice | 0 | informative | `core/audits/accessibility/empty-heading.js` |
| `form-field-multiple-labels` | `form-field-multiple-labels` | not stated | Moderate, wcag2a | 3 | informative | `core/audits/accessibility/form-field-multiple-labels.js` |
| `frame-title` | `frame-title` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/frame-title.js` |
| `heading-order` | `heading-order` | not stated | Moderate, best-practice | 3 | binary | `core/audits/accessibility/heading-order.js` |
| `html-has-lang` | `html-has-lang` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/html-has-lang.js` |
| `html-lang-valid` | `html-lang-valid` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/html-lang-valid.js` |
| `html-xml-lang-mismatch` | `html-xml-lang-mismatch` | not stated | Moderate, wcag2a | 3 | binary | `core/audits/accessibility/html-xml-lang-mismatch.js` |
| `identical-links-same-purpose` | `identical-links-same-purpose` | not stated | Minor, wcag2aaa | 0 | informative | `core/audits/accessibility/identical-links-same-purpose.js` |
| `image-alt` | `image-alt` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/image-alt.js` |
| `image-redundant-alt` | `image-redundant-alt` | not stated | Minor, best-practice | 0 | informative | `core/audits/accessibility/image-redundant-alt.js` |
| `input-button-name` | `input-button-name` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/input-button-name.js` |
| `input-image-alt` | `input-image-alt` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/input-image-alt.js` |
| `label` | `label` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/label.js` |
| `label-content-name-mismatch` | `label-content-name-mismatch` | not stated | Serious, experimental | 0 | binary | `core/audits/accessibility/label-content-name-mismatch.js` |
| `landmark-one-main` | `landmark-one-main` | not stated | Moderate, best-practice | 3 | binary | `core/audits/accessibility/landmark-one-main.js` |
| `link-in-text-block` | `link-in-text-block` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/link-in-text-block.js` |
| `link-name` | `link-name` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/link-name.js` |
| `list` | `list` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/list.js` |
| `listitem` | `listitem` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/listitem.js` |
| `meta-refresh` | `meta-refresh` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/meta-refresh.js` |
| `meta-viewport` | `meta-viewport` | not stated | Critical, wcag2aa | 10 | binary | `core/audits/accessibility/meta-viewport.js` |
| `object-alt` | `object-alt` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/object-alt.js` |
| `presentation-role-conflict` | `presentation-role-conflict` | not stated | Informational | 1 | binary | `core/audits/accessibility/presentation-role-conflict.js` |
| `select-name` | `select-name` | not stated | Critical, wcag2a | 10 | binary | `core/audits/accessibility/select-name.js` |
| `skip-link` | `skip-link` | not stated | Moderate, best-practice | 3 | binary | `core/audits/accessibility/skip-link.js` |
| `svg-img-alt` | `svg-img-alt` | not stated | Informational | 1 | binary | `core/audits/accessibility/svg-img-alt.js` |
| `tabindex` | `tabindex` | not stated | Serious, best-practice | 7 | binary | `core/audits/accessibility/tabindex.js` |
| `table-duplicate-name` | `table-duplicate-name` | not stated | Minor, best-practice | 0 | informative | `core/audits/accessibility/table-duplicate-name.js` |
| `table-fake-caption` | `table-fake-caption` | not stated | Serious, experimental | 0 | binary | `core/audits/accessibility/table-fake-caption.js` |
| `target-size` | `target-size` | not stated | Serious, wcag22aa | 7 | binary | `core/audits/accessibility/target-size.js` |
| `td-has-header` | `td-has-header` | not stated | Critical, experimental | 0 | binary | `core/audits/accessibility/td-has-header.js` |
| `td-headers-attr` | `td-headers-attr` | not stated | Serious, wcag2a | 7 | binary | `core/audits/accessibility/td-headers-attr.js` |
| `th-has-data-cells` | `th-has-data-cells` | not stated | Serious, wcag2a | 7 | informative | `core/audits/accessibility/th-has-data-cells.js` |
| `valid-lang` | `valid-lang` | not stated | Serious, wcag2aa | 7 | binary | `core/audits/accessibility/valid-lang.js` |
| `video-caption` | `video-caption` | not stated | Critical, wcag2a | 10 | informative | `core/audits/accessibility/video-caption.js` |

Total axe-backed audits: 66. Audits whose mode is `informative` keep their configured weight in the table, but the report scoring sets weight to 0 for informative results (`core/scoring.js`).

The impact in the fourth column is **Lighthouse's own comment** in `core/config/default-config.js`,
not axe-core's rule impact. The port carries **axe-core 4.14.0's** impact, and the two differ
for four of the 66: `autocomplete-valid` (Lighthouse "Informational", axe `serious`),
`meta-viewport` (Lighthouse "Critical", axe `moderate`), `presentation-role-conflict`
(Lighthouse "Informational", axe `minor`) and `svg-img-alt` (Lighthouse "Informational", axe
`serious`). `src/lighthouse/axe/rule_ids.json` is the list of axe-core's own impacts.

## The 39 axe-core rules with no Lighthouse audit

These are rules axe-core 4.14.0 ships and Lighthouse's accessibility category never audits. The
port implements all of them; they can only be shown right by the direct axe-core comparison.

| axe rule | impact | axe tag (conformance, else category) | axe-core rule file |
|---|---|---|---|

Manual accessibility audits (not axe): `custom-controls-labels`, `custom-controls-roles`, `focus-traps`, `focusable-controls`, `interactive-element-affordance`, `logical-tab-order`, `managed-focus`, `offscreen-content-hidden`, `use-landmarks`, `visual-order-follows-dom` are `ManualAudit` (weight 0, mode manual; `core/audits/manual/manual-audit.js`).
| `area-alt` | critical | wcag2a | `lib/rules/area-alt.json` |
| `aria-braille-equivalent` | serious | wcag2a | `lib/rules/aria-braille-equivalent.json` |
| `aria-roledescription` | serious | wcag2a | `lib/rules/aria-roledescription.json` |
| `aria-tab-name` | serious | wcag2a | `lib/rules/aria-tab-name.json` |
| `audio-caption` | critical | wcag2a | `lib/rules/audio-caption.json` |
| `avoid-inline-spacing` | serious | wcag21aa | `lib/rules/avoid-inline-spacing.json` |
| `blink` | serious | wcag2a | `lib/rules/blink.json` |
| `color-contrast-enhanced` | serious | wcag2aaa | `lib/rules/color-contrast-enhanced.json` |
| `css-orientation-lock` | serious | wcag134 | `lib/rules/css-orientation-lock.json` |
| `duplicate-id-active` | serious | wcag2a-obsolete | `lib/rules/duplicate-id-active.json` |
| `duplicate-id` | minor | wcag2a-obsolete | `lib/rules/duplicate-id.json` |
| `empty-table-header` | minor | cat.name-role-value | `lib/rules/empty-table-header.json` |
| `focus-order-semantics` | minor | cat.keyboard | `lib/rules/focus-order-semantics.json` |
| `frame-focusable-content` | serious | wcag2a | `lib/rules/frame-focusable-content.json` |
| `frame-tested` | critical | cat.structure | `lib/rules/frame-tested.json` |
| `frame-title-unique` | serious | wcag2a | `lib/rules/frame-title-unique.json` |
| `hidden-content` | minor | cat.structure | `lib/rules/hidden-content.json` |
| `label-title-only` | serious | cat.forms | `lib/rules/label-title-only.json` |
| `landmark-banner-is-top-level` | moderate | cat.semantics | `lib/rules/landmark-banner-is-top-level.json` |
| `landmark-complementary-is-top-level` | moderate | cat.semantics | `lib/rules/landmark-complementary-is-top-level.json` |
| `landmark-contentinfo-is-top-level` | moderate | cat.semantics | `lib/rules/landmark-contentinfo-is-top-level.json` |
| `landmark-main-is-top-level` | moderate | cat.semantics | `lib/rules/landmark-main-is-top-level.json` |
| `landmark-no-duplicate-banner` | moderate | cat.semantics | `lib/rules/landmark-no-duplicate-banner.json` |
| `landmark-no-duplicate-contentinfo` | moderate | cat.semantics | `lib/rules/landmark-no-duplicate-contentinfo.json` |
| `landmark-no-duplicate-main` | moderate | cat.semantics | `lib/rules/landmark-no-duplicate-main.json` |
| `landmark-unique` | moderate | cat.semantics | `lib/rules/landmark-unique.json` |
| `marquee` | serious | wcag2a | `lib/rules/marquee.json` |
| `meta-refresh-no-exceptions` | minor | wcag2aaa | `lib/rules/meta-refresh-no-exceptions.json` |
| `meta-viewport-large` | minor | cat.sensory-and-visual-cues | `lib/rules/meta-viewport-large.json` |
| `nested-interactive` | serious | wcag2a | `lib/rules/nested-interactive.json` |
| `no-autoplay-audio` | moderate | wcag2a | `lib/rules/no-autoplay-audio.json` |
| `p-as-heading` | serious | wcag2a | `lib/rules/p-as-heading.json` |
| `page-has-heading-one` | moderate | cat.semantics | `lib/rules/page-has-heading-one.json` |
| `region` | moderate | cat.keyboard | `lib/rules/region.json` |
| `role-img-alt` | serious | wcag2a | `lib/rules/role-img-alt.json` |
| `scope-attr-valid` | moderate | cat.tables | `lib/rules/scope-attr-valid.json` |
| `scrollable-region-focusable` | serious | wcag2a | `lib/rules/scrollable-region-focusable.json` |
| `server-side-image-map` | minor | wcag2a | `lib/rules/server-side-image-map.json` |
| `summary-name` | serious | wcag2a | `lib/rules/summary-name.json` |
