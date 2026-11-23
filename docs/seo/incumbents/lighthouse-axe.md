# Lighthouse accessibility audits and their axe-core rules

Source: `core/audits/accessibility/*.js` (extend `AxeAudit`, `core/audits/accessibility/axe-audit.js`), weights and tags from the comments in `core/config/default-config.js` (the `accessibility` category, lines ~507-588).

How the mapping works: `AxeAudit.audit()` looks up the axe result whose `id` equals `this.meta.id`, so the Lighthouse audit id is the axe rule id. Score is `Number(rule === undefined)` (pass when axe reports no violation), `notApplicable` when axe lists the rule as inapplicable, and for informative rules the `incomplete` list is also treated as failure (`core/audits/accessibility/axe-audit.js`).

WCAG success criteria: the source does not state SC numbers for these rules. It only gives the axe tag in a comment (for example `wcag2a`, `wcag2aa`, `wcag22aa`, `best-practice`, `wcag2aaa`, `experimental`). The column below copies that tag; the SC is "not stated".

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

Manual accessibility audits (not axe): `custom-controls-labels`, `custom-controls-roles`, `focus-traps`, `focusable-controls`, `interactive-element-affordance`, `logical-tab-order`, `managed-focus`, `offscreen-content-hidden`, `use-landmarks`, `visual-order-follows-dom` are `ManualAudit` (weight 0, mode manual; `core/audits/manual/manual-audit.js`).
