//! a11y rules. Owned by one author at a time; see `seo_rules/mod.rs` for the contract.
//!
//! How it works. `html` parses the page into a bounded element arena. `rules` judges one
//! behaviour per `Concept`, returning one string per problem. `aria` holds the ARIA vocabulary
//! and the ARIA checks. The table below maps each incumbent rule onto one or more concepts, and
//! is the single source for both `COVERAGE` and the rows that emit findings.
//!
//! Scoring. Each row emits at most one finding per page. A defect that two incumbents both
//! check is scored once: the row marked penalized owns it, and the other rows are echoes with
//! `penalized: false`. Finding codes must be unique across families, so each row has its own.
//! Every axe-derived row is advisory (the README marks them so) and is not penalized.
//!
//! Engine-backed rows have no markup concepts (`[]`): their findings come from `wcag` (the
//! WCAG rule engine, one code per engine rule), `layout_facts` (focus outline, reduced motion,
//! mobile tap targets, link colour in text) and `autocomplete` (markup fallback). The markup
//! concepts are judged on every page, so each incumbent's code fires with or without layout facts.
//! When the engine reports the same problem on the page, its findings fold into the markup finding
//! (`wcag::absorb`: the engine's code goes into `also`), so each defect is reported once.
//!
//! Pages without layout facts (the audit ran without the layout pass, or it failed on the page)
//! get the markup rules, the autocomplete fallback and the static reads in `static_facts` for the
//! two checks that otherwise need layout: text contrast and a removed focus outline.

pub mod aliases;
mod alt_ratio;
mod aria;
mod autocomplete;
#[cfg(test)]
mod defect_tests;
mod html;
mod layout_facts;
mod names;
mod rules;
mod static_facts;
#[cfg(test)]
mod tests;
mod wcag;
#[cfg(test)]
mod wcag_tests;

use std::collections::HashMap;

use super::{finding, is_ok};
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use rules::Concept;

/// One emitted finding: its code, whether it is scored, and the concepts it reports.
struct Rule {
    code: &'static str,
    penalized: bool,
    concepts: &'static [Concept],
}

/// Builds `COVERAGE` and the rule table from one list, so they cannot drift apart.
macro_rules! rules {
    ($( $id:literal => $code:literal, $pen:literal, [$($c:ident),*]; )*) => {
        /// Pairs of (incumbent rule id, our finding code) this family covers.
        pub const COVERAGE: &[(&str, &str)] = &[ $( ($id, $code), )* ];

        const RULES: &[Rule] = &[ $( Rule {
            code: $code,
            penalized: $pen,
            concepts: &[ $( Concept::$c ),* ],
        }, )* ];
    };
}

rules! {
    // SEOmator (README: Accessibility, 46 rules; the axe-derived groups are advisory).
    "seomator:a11y-aria-labels" => "A11Y_ARIA_LABELS", true, [LinkEmpty, IconControlName];
    "seomator:a11y-aria-labels" => "A11Y_ARIA_LABELS_BUTTONS", false, [ButtonName];
    "seomator:a11y-form-labels" => "A11Y_FORM_LABELS", true, [FormLabel];
    "seomator:a11y-heading-order" => "A11Y_HEADING_ORDER", true, [HeadingOrder];
    "seomator:a11y-landmark-regions" => "A11Y_LANDMARK_REGIONS", false, [MainLandmark];
    "seomator:a11y-link-text" => "A11Y_LINK_TEXT", true, [LinkGeneric];
    "seomator:a11y-skip-link" => "A11Y_SKIP_LINK", true, [SkipLink];
    "seomator:a11y-table-headers" => "A11Y_TABLE_HEADERS", true, [TableHeaders];
    "seomator:a11y-video-captions" => "A11Y_VIDEO_CAPTIONS", true, [VideoCaptions];
    "seomator:a11y-zoom-disabled" => "A11Y_ZOOM_DISABLED", true, [ZoomDisabled];
    "seomator:a11y-axe-names" => "A11Y_AXE_NAMES", false, [AxeImageAlt];
    "seomator:a11y-axe-landmarks" => "A11Y_AXE_LANDMARKS", false, [LandmarkUnique, MainLandmark];
    "seomator:a11y-axe-keyboard" => "A11Y_AXE_KEYBOARD", false, [TabindexPositive, AccesskeyDup];
    "seomator:a11y-axe-tables" => "A11Y_AXE_TABLES", false, [TdHeaders, ThDataCells];
    "seomator:a11y-axe-lists" => "A11Y_AXE_LISTS", false, [DefinitionList, Dlitem, ListStructure, ListitemParent];
    "seomator:a11y-axe-media" => "A11Y_AXE_MEDIA", false, [VideoCaptions, AutoplayMedia];
    "seomator:a11y-axe-frames" => "A11Y_AXE_FRAMES", false, [FrameTitle];
    "seomator:a11y-axe-aria" => "A11Y_AXE_ARIA", false, [AriaValidAttr, AriaValidValue, AriaRole, AriaDeprecatedRole, AriaRequiredAttr, AriaRequiredParent, AriaRequiredChildren, PresentationConflict, AriaHiddenBody, AriaHiddenFocus];
    "seomator:a11y-axe-language" => "A11Y_AXE_LANGUAGE", false, [HtmlLang, ValidLang, XmlLang];
    "seomator:a11y-axe-other" => "A11Y_AXE_OTHER", false, [DuplicateIdAll, AriaIdRef, MetaRefresh];
    "seomator:a11y-iframe-title" => "A11Y_IFRAME_TITLE", true, [FrameTitle];
    "seomator:a11y-object-alt" => "A11Y_OBJECT_ALT", true, [ObjectAlt];
    "seomator:a11y-empty-heading" => "A11Y_EMPTY_HEADING", true, [EmptyHeading];
    "seomator:a11y-input-image-alt" => "A11Y_INPUT_IMAGE_ALT", true, [InputImageAlt];
    "seomator:a11y-main-landmark" => "A11Y_MAIN_LANDMARK", true, [MainLandmark];
    "seomator:a11y-list-structure" => "A11Y_LIST_STRUCTURE", true, [ListStructure];
    "seomator:a11y-duplicate-id" => "A11Y_DUPLICATE_ID", true, [DuplicateIdAll];
    "seomator:a11y-tabindex-positive" => "A11Y_TABINDEX_POSITIVE", true, [TabindexPositive];
    "seomator:a11y-accesskey-unique" => "A11Y_ACCESSKEY_UNIQUE", true, [AccesskeyDup];
    "seomator:a11y-form-multiple-labels" => "A11Y_FORM_MULTIPLE_LABELS", true, [FormMultipleLabels];
    "seomator:a11y-aria-valid" => "A11Y_ARIA_VALID", true, [AriaValidAttr, AriaValidValue, AriaRole];
    "seomator:a11y-aria-hidden-focusable" => "A11Y_ARIA_HIDDEN_FOCUSABLE", true, [AriaHiddenFocus];
    "seomator:a11y-svg-img-alt" => "A11Y_SVG_IMG_ALT", true, [SvgImgAlt];
    "seomator:a11y-presentation-role-conflict" => "A11Y_PRESENTATION_ROLE_CONFLICT", true, [PresentationConflict];
    "seomator:a11y-valid-lang-element" => "A11Y_VALID_LANG_ELEMENT", true, [ValidLang];
    "seomator:a11y-redundant-alt" => "A11Y_REDUNDANT_ALT", true, [RedundantAlt];
    "seomator:a11y-table-caption" => "A11Y_TABLE_CAPTION", false, [TableCaption];
    "seomator:a11y-identical-links-purpose" => "A11Y_IDENTICAL_LINKS_PURPOSE", false, [IdenticalLinks];
    "seomator:a11y-label-name-mismatch" => "A11Y_LABEL_NAME_MISMATCH", true, [LabelNameMismatch];
    "seomator:a11y-button-name" => "A11Y_BUTTON_NAME", true, [ButtonName];
    "seomator:a11y-autocomplete" => "A11Y_AUTOCOMPLETE", true, [AutocompleteToken];
    "seomator:a11y-xml-lang-mismatch" => "A11Y_XML_LANG_MISMATCH", true, [XmlLang];
    "seomator:a11y-aria-hidden-body" => "A11Y_ARIA_HIDDEN_BODY", true, [AriaHiddenBody];
    "seomator:a11y-aria-required" => "A11Y_ARIA_REQUIRED", true, [AriaRequiredAttr, AriaRequiredParent, AriaRequiredChildren];

    // squirrelscan (docs.squirrelscan.com/rules/a11y/*). Rows that repeat a SEOmator defect are echoes.
    "squirrelscan:accessibility/skip-link" => "A11Y_SQ_SKIP_LINK", false, [SkipLink];
    "squirrelscan:accessibility/aria-labels" => "A11Y_SQ_ARIA_LABELS", false, [ButtonName, IconControlName];
    "squirrelscan:accessibility/form-labels" => "A11Y_SQ_FORM_LABELS", false, [FormLabel];
    "squirrelscan:accessibility/landmark-regions" => "A11Y_SQ_LANDMARK_REGIONS", false, [MainLandmark];
    "squirrelscan:accessibility/heading-order" => "A11Y_SQ_HEADING_ORDER", false, [HeadingOrder];
    "squirrelscan:accessibility/link-text" => "A11Y_SQ_LINK_TEXT", false, [LinkEmpty, LinkGeneric];
    "squirrelscan:accessibility/table-headers" => "A11Y_SQ_TABLE_HEADERS", false, [TableHeaders];
    "squirrelscan:accessibility/video-captions" => "A11Y_SQ_VIDEO_CAPTIONS", false, [VideoCaptions];
    "squirrelscan:accessibility/zoom-disabled" => "A11Y_SQ_ZOOM_DISABLED", false, [ZoomDisabled];
    "squirrelscan:accessibility/paste-inputs" => "A11Y_SQ_PASTE_INPUTS", true, [PasteBlocked];
    "squirrelscan:accessibility/aria-valid-attr" => "A11Y_SQ_ARIA_VALID_ATTR", false, [AriaValidAttr];
    "squirrelscan:accessibility/aria-valid-attr-value" => "A11Y_SQ_ARIA_VALID_ATTR_VALUE", false, [AriaValidValue];
    "squirrelscan:accessibility/aria-roles" => "A11Y_SQ_ARIA_ROLES", false, [AriaRole];
    "squirrelscan:accessibility/aria-required-attr" => "A11Y_SQ_ARIA_REQUIRED_ATTR", false, [AriaRequiredAttr];
    "squirrelscan:accessibility/aria-required-parent" => "A11Y_SQ_ARIA_REQUIRED_PARENT", false, [AriaRequiredParent];
    "squirrelscan:accessibility/aria-required-children" => "A11Y_SQ_ARIA_REQUIRED_CHILDREN", false, [AriaRequiredChildren];
    "squirrelscan:accessibility/aria-allowed-attr" => "A11Y_SQ_ARIA_ALLOWED_ATTR", false, [PresentationConflict];
    "squirrelscan:accessibility/aria-allowed-attr" => "A11Y_SQ_ARIA_ALLOWED_ATTR_IMG", true, [ImgDecorativeConflict];
    "squirrelscan:accessibility/aria-hidden-body" => "A11Y_SQ_ARIA_HIDDEN_BODY", false, [AriaHiddenBody];
    "squirrelscan:accessibility/aria-hidden-focus" => "A11Y_SQ_ARIA_HIDDEN_FOCUS", false, [AriaHiddenFocus];
    "squirrelscan:accessibility/aria-command-name" => "A11Y_SQ_ARIA_COMMAND_NAME", true, [CommandName];
    "squirrelscan:accessibility/aria-dialog-name" => "A11Y_SQ_ARIA_DIALOG_NAME", true, [DialogName];
    "squirrelscan:accessibility/aria-input-field-name" => "A11Y_SQ_ARIA_INPUT_FIELD_NAME", true, [InputFieldName];
    "squirrelscan:accessibility/aria-meter-name" => "A11Y_SQ_ARIA_METER_NAME", true, [MeterName];
    "squirrelscan:accessibility/aria-progressbar-name" => "A11Y_SQ_ARIA_PROGRESSBAR_NAME", true, [ProgressName];
    "squirrelscan:accessibility/aria-toggle-field-name" => "A11Y_SQ_ARIA_TOGGLE_FIELD_NAME", true, [ToggleName];
    "squirrelscan:accessibility/aria-tooltip-name" => "A11Y_SQ_ARIA_TOOLTIP_NAME", true, [TooltipName];
    "squirrelscan:accessibility/aria-text" => "A11Y_SQ_ARIA_TEXT", true, [AriaTextFocusable];
    "squirrelscan:accessibility/aria-treeitem-name" => "A11Y_SQ_ARIA_TREEITEM_NAME", true, [TreeitemName];
    "squirrelscan:accessibility/button-name" => "A11Y_SQ_BUTTON_NAME", false, [ButtonName];
    "squirrelscan:accessibility/input-image-alt" => "A11Y_SQ_INPUT_IMAGE_ALT", false, [InputImageAlt];
    "squirrelscan:accessibility/select-name" => "A11Y_SQ_SELECT_NAME", true, [SelectName];
    "squirrelscan:accessibility/svg-img-alt" => "A11Y_SQ_SVG_IMG_ALT", false, [SvgImgAlt];
    "squirrelscan:accessibility/frame-title" => "A11Y_SQ_FRAME_TITLE", false, [FrameTitle];
    "squirrelscan:accessibility/object-alt" => "A11Y_SQ_OBJECT_ALT", false, [ObjectAlt];
    "squirrelscan:accessibility/definition-list" => "A11Y_SQ_DEFINITION_LIST", true, [DefinitionList];
    "squirrelscan:accessibility/dlitem" => "A11Y_SQ_DLITEM", true, [Dlitem];
    "squirrelscan:accessibility/list-structure" => "A11Y_SQ_LIST_STRUCTURE", false, [ListStructure];
    "squirrelscan:accessibility/listitem" => "A11Y_SQ_LISTITEM", true, [ListitemParent];
    "squirrelscan:accessibility/tabindex" => "A11Y_SQ_TABINDEX", false, [TabindexPositive];
    "squirrelscan:accessibility/td-headers-attr" => "A11Y_SQ_TD_HEADERS_ATTR", true, [TdHeaders];
    "squirrelscan:accessibility/th-has-data-cells" => "A11Y_SQ_TH_HAS_DATA_CELLS", true, [ThDataCells];
    "squirrelscan:accessibility/duplicate-id-active" => "A11Y_SQ_DUPLICATE_ID_ACTIVE", false, [DuplicateIdFocusable];
    "squirrelscan:accessibility/duplicate-id-aria" => "A11Y_SQ_DUPLICATE_ID_ARIA", true, [AriaIdRef];
    "squirrelscan:accessibility/accesskeys" => "A11Y_SQ_ACCESSKEYS", false, [AccesskeyDup];
    "squirrelscan:accessibility/empty-heading" => "A11Y_SQ_EMPTY_HEADING", false, [EmptyHeading];
    "squirrelscan:accessibility/html-lang-valid" => "A11Y_SQ_HTML_LANG_VALID", true, [HtmlLang];
    "squirrelscan:accessibility/valid-lang" => "A11Y_SQ_VALID_LANG", false, [ValidLang];
    "squirrelscan:accessibility/meta-refresh" => "A11Y_SQ_META_REFRESH", true, [MetaRefresh];
    "squirrelscan:accessibility/form-field-multiple-labels" => "A11Y_SQ_FORM_FIELD_MULTIPLE_LABELS", false, [FormMultipleLabels];
    "squirrelscan:accessibility/input-types" => "A11Y_SQ_INPUT_TYPES", true, [InputType];
    "squirrelscan:accessibility/landmark-one-main" => "A11Y_SQ_LANDMARK_ONE_MAIN", false, [MainLandmark];
    "squirrelscan:accessibility/html-xml-lang-mismatch" => "A11Y_SQ_HTML_XML_LANG_MISMATCH", false, [XmlLang];
    "squirrelscan:accessibility/aria-deprecated-role" => "A11Y_SQ_ARIA_DEPRECATED_ROLE", true, [AriaDeprecatedRole];
    "squirrelscan:accessibility/image-redundant-alt" => "A11Y_SQ_IMAGE_REDUNDANT_ALT", false, [RedundantAlt];
    "squirrelscan:accessibility/identical-links-same-purpose" => "A11Y_SQ_IDENTICAL_LINKS_SAME_PURPOSE", false, [IdenticalLinks];
    "squirrelscan:accessibility/table-duplicate-name" => "A11Y_SQ_TABLE_DUPLICATE_NAME", true, [TableDuplicateName];
    "squirrelscan:accessibility/label-content-name-mismatch" => "A11Y_SQ_LABEL_CONTENT_NAME_MISMATCH", false, [LabelNameMismatch];

    // Layout and engine rows (no markup concepts; see the module doc). Each incumbent claims the
    // code of the check it describes; a code shared by two incumbents is one finding stream.
    "seomator:a11y-color-contrast" => "A11Y_WCAG_CONTRAST_MINIMUM", true, [];
    "squirrelscan:accessibility/color-contrast" => "A11Y_WCAG_CONTRAST_MINIMUM", true, [];
    "seomator:a11y-focus-visible" => "A11Y_WCAG_FOCUS_VISIBLE", true, [];
    "seomator:a11y-focus-visible" => "A11Y_FOCUS_OUTLINE_REMOVED", false, [];
    "squirrelscan:accessibility/focus-visible" => "A11Y_WCAG_FOCUS_VISIBLE", true, [];
    "squirrelscan:accessibility/focus-visible" => "A11Y_FOCUS_OUTLINE_REMOVED", false, [];
    "seomator:a11y-touch-targets" => "A11Y_WCAG_TARGET_SIZE_MINIMUM", true, [];
    "seomator:a11y-touch-targets" => "A11Y_TAP_TARGETS_SMALL", false, [];
    "squirrelscan:accessibility/touch-targets" => "A11Y_WCAG_TARGET_SIZE_MINIMUM", true, [];
    "squirrelscan:accessibility/touch-targets" => "A11Y_TAP_TARGETS_SMALL", false, [];
    "squirrelscan:accessibility/reduced-motion" => "A11Y_REDUCED_MOTION", false, [];
    "squirrelscan:accessibility/link-in-text-block" => "A11Y_LINK_IN_TEXT_BLOCK", false, [];
    "squirrelscan:accessibility/autocomplete-tokens" => "A11Y_WCAG_IDENTIFY_INPUT_PURPOSE", true, [];
    // Same check as seomator:a11y-duplicate-id (two elements share an id). The code is emitted by
    // that row only; this row is an echo for coverage.
    "seosmith:duplicate_ids" => "A11Y_DUPLICATE_ID", false, [];
    // Ansvisor's alt-text band, computed by `alt_ratio` on every page; the row has no markup concept.
    "ansvisor:alt-text" => "A11Y_ALT_TEXT_RATIO", false, [];
}

/// Findings per page: a few examples and a count, so one page cannot flood the report.
fn message(parts: &[(Concept, Vec<String>)]) -> String {
    const SHOWN: usize = 5;
    parts
        .iter()
        .map(|(c, hits)| {
            let mut sample = hits
                .iter()
                .take(SHOWN)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ");
            if hits.len() > SHOWN {
                sample.push_str(&format!("; and {} more", hits.len() - SHOWN));
            }
            format!("{} ({}): {}", c.summary(), hits.len(), sample)
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

pub fn page_checks(inputs: &SiteInputs, page: &CrawledPage, _is_start: bool) -> Vec<Finding> {
    if !is_ok(page) || page.html.trim().is_empty() {
        return Vec::new();
    }
    let layout = wcag::layout_for(inputs, page);
    let doc = html::parse(&page.html);
    let mut cache: HashMap<Concept, Vec<String>> = HashMap::new();
    let mut out = alt_ratio::findings(&doc, page);
    // Markup findings, each with the concepts that produced it.
    let mut rows: Vec<(Finding, Vec<Concept>)> = Vec::new();
    for rule in RULES {
        let mut parts: Vec<(Concept, Vec<String>)> = Vec::new();
        for &c in rule.concepts {
            let hits = cache.entry(c).or_insert_with(|| c.hits(&doc));
            if !hits.is_empty() {
                parts.push((c, hits.clone()));
            }
        }
        if parts.is_empty() {
            continue;
        }
        let concepts = parts.iter().map(|(c, _)| *c).collect();
        rows.push((
            finding(
                "accessibility",
                rule.code,
                SignalSeverity::Warn,
                message(&parts),
                Some(&page.url),
                rule.penalized,
            ),
            concepts,
        ));
    }
    match layout {
        Some(l) => {
            // An engine finding folds into the markup finding of the same check: the scored row first, then a row
            // that is not a broad wrapper, then table order. Findings of one engine check go to one row together.
            let mut engine_only = Vec::new();
            for (engine_rule, found) in wcag::findings_by_rule(l, page) {
                let mut taken: Vec<(usize, Vec<Finding>)> = Vec::new();
                for f in found {
                    let owner = rows
                        .iter()
                        .enumerate()
                        .filter(|(_, (_, cs))| {
                            cs.iter()
                                .any(|c| wcag::same_check(*c, engine_rule, &f.message))
                        })
                        .min_by_key(|(i, (row, _))| {
                            (
                                !row.penalized,
                                crate::seo_rules::fold::UMBRELLA_CODES.contains(&row.code),
                                *i,
                            )
                        })
                        .map(|(i, _)| i);
                    match owner {
                        Some(i) => match taken.iter_mut().find(|(row, _)| *row == i) {
                            Some((_, list)) => list.push(f),
                            None => taken.push((i, vec![f])),
                        },
                        None => engine_only.push(f),
                    }
                }
                for (i, list) in taken {
                    wcag::absorb(&mut rows[i].0, list);
                }
            }
            out.extend(rows.into_iter().map(|(f, _)| f));
            out.extend(engine_only);
            out.extend(layout_facts::findings(l, page));
        }
        None => {
            out.extend(rows.into_iter().map(|(f, _)| f));
            out.extend(autocomplete::fallback(page));
            out.extend(static_facts::contrast_findings(&doc, page));
            out.extend(static_facts::focus_outline_findings(page));
        }
    }
    out
}

pub fn site_checks(_inputs: &SiteInputs) -> Vec<Finding> {
    Vec::new()
}
