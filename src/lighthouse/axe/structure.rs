//! Accessibility rules, group `structure`. See `axe/mod.rs`.
//!
//! Lists, tables, headings, landmarks, language, keyboard navigation, meta tags and autofill
//! tokens. Each rule follows axe-core 4.11's rule definition: what it selects, which checks decide
//! it, and what `incomplete` means for it.

pub(in crate::lighthouse::axe) mod util;

mod autocomplete;
mod document;
mod grid;
mod headings;
mod iso639;
mod lang;
mod lists;
mod navigation;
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
    lang::HTML_HAS_LANG,
    lang::HTML_LANG_VALID,
    lang::HTML_XML_LANG_MISMATCH,
    lang::VALID_LANG,
    navigation::ACCESSKEYS,
    navigation::BYPASS,
    navigation::LANDMARK_ONE_MAIN,
    navigation::SKIP_LINK,
    navigation::TABINDEX,
    tables::TABLE_DUPLICATE_NAME,
    tables::TABLE_FAKE_CAPTION,
    tables::TD_HAS_HEADER,
    tables::TD_HEADERS_ATTR,
    tables::TH_HAS_DATA_CELLS,
    autocomplete::AUTOCOMPLETE_VALID,
    document::META_REFRESH,
    document::META_VIEWPORT,
];
