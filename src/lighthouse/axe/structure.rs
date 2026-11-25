//! Accessibility rules, group `structure`. See `axe/mod.rs`.
//!
//! Lists, tables, headings, landmarks, language, keyboard navigation, meta tags and autofill
//! tokens. Each rule follows axe-core 4.14's rule definition: what it selects, which checks
//! decide it, and what `incomplete` means for it.

pub(in crate::lighthouse::axe) mod util;

mod autocomplete;
mod document;
mod grid;
mod headings;
mod iso639;
mod landmarks;
mod lang;
mod lists;
mod navigation;
mod page;
mod tables;
#[cfg(test)]
mod tests;

use super::RuleDef;

/// The rules of this group.
pub const RULES: &[RuleDef] = &[
    lists::LIST,
    lists::LISTITEM,
    lists::DEFINITION_LIST,
    lists::DLITEM,
    headings::EMPTY_HEADING,
    headings::HEADING_ORDER,
    headings::PAGE_HAS_HEADING_ONE,
    headings::P_AS_HEADING,
    lang::HTML_HAS_LANG,
    lang::HTML_LANG_VALID,
    lang::HTML_XML_LANG_MISMATCH,
    lang::VALID_LANG,
    navigation::ACCESSKEYS,
    navigation::BYPASS,
    navigation::FOCUS_ORDER_SEMANTICS,
    navigation::LANDMARK_ONE_MAIN,
    navigation::SCROLLABLE_REGION_FOCUSABLE,
    navigation::SKIP_LINK,
    navigation::TABINDEX,
    tables::EMPTY_TABLE_HEADER,
    tables::SCOPE_ATTR_VALID,
    tables::TABLE_DUPLICATE_NAME,
    tables::TABLE_FAKE_CAPTION,
    tables::TD_HAS_HEADER,
    tables::TD_HEADERS_ATTR,
    tables::TH_HAS_DATA_CELLS,
    autocomplete::AUTOCOMPLETE_VALID,
    document::META_REFRESH,
    document::META_REFRESH_NO_EXCEPTIONS,
    document::META_VIEWPORT,
    document::META_VIEWPORT_LARGE,
    landmarks::LANDMARK_BANNER_IS_TOP_LEVEL,
    landmarks::LANDMARK_COMPLEMENTARY_IS_TOP_LEVEL,
    landmarks::LANDMARK_CONTENTINFO_IS_TOP_LEVEL,
    landmarks::LANDMARK_MAIN_IS_TOP_LEVEL,
    landmarks::LANDMARK_NO_DUPLICATE_BANNER,
    landmarks::LANDMARK_NO_DUPLICATE_CONTENTINFO,
    landmarks::LANDMARK_NO_DUPLICATE_MAIN,
    landmarks::LANDMARK_UNIQUE,
    landmarks::REGION,
    page::DUPLICATE_ID,
    page::DUPLICATE_ID_ACTIVE,
    page::FRAME_FOCUSABLE_CONTENT,
    page::FRAME_TESTED,
    page::FRAME_TITLE_UNIQUE,
    page::HIDDEN_CONTENT,
];
