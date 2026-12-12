//! Alias groups of the accessibility family. Each group lists one primary code and the codes that
//! report the same check on the same element or page. See `crate::seo_rules::fold`.

/// (primary code, codes folded into it when both are on one URL).
pub const ALIAS_GROUPS: &[(&str, &[&str])] = &[
    (
        "A11Y_BUTTON_NAME",
        &["A11Y_SQ_BUTTON_NAME", "A11Y_SQ_ARIA_LABELS"],
    ),
    (
        "A11Y_SQ_HTML_LANG_VALID",
        &["LANG_MISSING", "I18N_LANG_FORMAT"],
    ),
    ("A11Y_ARIA_HIDDEN_FOCUSABLE", &["A11Y_SQ_ARIA_HIDDEN_FOCUS"]),
    ("A11Y_ARIA_HIDDEN_BODY", &["A11Y_SQ_ARIA_HIDDEN_BODY"]),
    ("A11Y_ARIA_VALID", &["A11Y_SQ_ARIA_ROLES"]),
    ("A11Y_EMPTY_HEADING", &["A11Y_SQ_EMPTY_HEADING"]),
    (
        "A11Y_LINK_TEXT",
        &[
            "A11Y_ARIA_LABELS",
            "LINK_ANCHOR_EMPTY",
            "A11Y_SQ_LINK_TEXT",
            "LINK_ANCHOR_GENERIC",
        ],
    ),
    ("A11Y_HEADING_ORDER", &["A11Y_SQ_HEADING_ORDER"]),
    (
        "A11Y_FORM_LABELS",
        &["A11Y_SQ_FORM_LABELS", "A11Y_SQ_SELECT_NAME"],
    ),
    ("A11Y_SKIP_LINK", &["A11Y_SQ_SKIP_LINK"]),
    ("A11Y_TABLE_HEADERS", &["A11Y_SQ_TABLE_HEADERS"]),
    ("A11Y_LIST_STRUCTURE", &["A11Y_SQ_LIST_STRUCTURE"]),
    ("A11Y_TABINDEX_POSITIVE", &["A11Y_SQ_TABINDEX"]),
    (
        "A11Y_ZOOM_DISABLED",
        &["A11Y_SQ_ZOOM_DISABLED", "MOBILE_VIEWPORT_ZOOM_DISABLED"],
    ),
    ("A11Y_MAIN_LANDMARK", &["A11Y_SQ_LANDMARK_ONE_MAIN"]),
    ("A11Y_SVG_IMG_ALT", &["A11Y_SQ_SVG_IMG_ALT"]),
    ("A11Y_INPUT_IMAGE_ALT", &["A11Y_SQ_INPUT_IMAGE_ALT"]),
    ("A11Y_REDUNDANT_ALT", &["A11Y_SQ_IMAGE_REDUNDANT_ALT"]),
];
