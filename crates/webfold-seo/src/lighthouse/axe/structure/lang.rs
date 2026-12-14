//! Rules for the document and element language: `html-has-lang`, `html-lang-valid`,
//! `html-xml-lang-mismatch` and `valid-lang`.

use super::iso639::is_valid_language;
use super::util::{
    attr, attr_nonblank, has_attr, has_text, html_element, node, tag_of, verdict, View,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const HTML_HAS_LANG: RuleDef = RuleDef {
    id: "html-has-lang",
    impact: "serious",
    tags: &[
        "cat.language",
        "wcag2a",
        "wcag311",
        "TTv5",
        "TT11.a",
        "EN-301-549",
        "EN-9.3.1.1",
        "ACT",
        "RGAAv4",
        "RGAA-8.3.1",
    ],
    check: check_html_has_lang,
};

pub(super) const HTML_LANG_VALID: RuleDef = RuleDef {
    id: "html-lang-valid",
    impact: "serious",
    tags: &[
        "cat.language",
        "wcag2a",
        "wcag311",
        "TTv5",
        "TT11.a",
        "EN-301-549",
        "EN-9.3.1.1",
        "ACT",
        "RGAAv4",
        "RGAA-8.4.1",
    ],
    check: check_html_lang_valid,
};

pub(super) const HTML_XML_LANG_MISMATCH: RuleDef = RuleDef {
    id: "html-xml-lang-mismatch",
    impact: "moderate",
    tags: &[
        "cat.language",
        "wcag2a",
        "wcag311",
        "EN-301-549",
        "EN-9.3.1.1",
        "ACT",
        "RGAAv4",
        "RGAA-8.3.1",
    ],
    check: check_html_xml_lang_mismatch,
};

pub(super) const VALID_LANG: RuleDef = RuleDef {
    id: "valid-lang",
    impact: "serious",
    tags: &[
        "cat.language",
        "wcag2aa",
        "wcag312",
        "TTv5",
        "TT11.b",
        "EN-301-549",
        "EN-9.3.1.2",
        "ACT",
        "RGAAv4",
        "RGAA-8.8.1",
    ],
    check: check_valid_lang,
};

const LANG_ATTRS: [&str; 2] = ["lang", "xml:lang"];

/// The primary language subtag: the text before the first hyphen, trimmed and lower-cased.
pub fn base_lang(value: &str) -> String {
    value
        .trim()
        .split('-')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// True when a lang value is not acceptable: its primary subtag is not an ISO 639 code, or it is
/// only white space.
fn lang_value_invalid(value: &str) -> bool {
    let base = base_lang(value);
    (!base.is_empty() && !is_valid_language(&base))
        || (!value.is_empty() && value.trim().is_empty())
}

fn check_html_has_lang(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let Some(html) = html_element(doc) else {
        return Outcome::NotApplicable;
    };
    let lang = attr_nonblank(doc, html, "lang");
    if lang.is_some() {
        return Outcome::Pass;
    }
    let why = if attr_nonblank(doc, html, "xml:lang").is_some() {
        "The html element sets xml:lang but not lang; HTML documents need lang."
    } else {
        "The html element has no lang attribute, so the page language is unknown."
    };
    verdict(vec![node(doc, html, why)])
}

fn check_html_lang_valid(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let Some(html) = html_element(doc) else {
        return Outcome::NotApplicable;
    };
    let applicable = LANG_ATTRS
        .iter()
        .any(|a| attr(doc, html, a).is_some_and(|v| !v.is_empty()));
    if !applicable {
        return Outcome::NotApplicable;
    }
    let invalid = LANG_ATTRS
        .iter()
        .any(|a| attr(doc, html, a).is_some_and(|v| lang_value_invalid(&v)));
    if invalid {
        verdict(vec![node(
            doc,
            html,
            "The html lang value is not a valid language code.",
        )])
    } else {
        Outcome::Pass
    }
}

fn check_html_xml_lang_mismatch(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let Some(html) = html_element(doc) else {
        return Outcome::NotApplicable;
    };
    if !(has_attr(doc, html, "lang") && has_attr(doc, html, "xml:lang")) {
        return Outcome::NotApplicable;
    }
    let lang = base_lang(&attr(doc, html, "lang").unwrap_or_default());
    let xml = base_lang(&attr(doc, html, "xml:lang").unwrap_or_default());
    if !(is_valid_language(&lang) && is_valid_language(&xml)) {
        return Outcome::NotApplicable;
    }
    if lang == xml {
        Outcome::Pass
    } else {
        verdict(vec![node(
            doc,
            html,
            "The lang and xml:lang attributes name different primary languages.",
        )])
    }
}

fn check_valid_lang(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let elements = view.visible_elements(|el| {
        tag_of(doc, el) != "html" && LANG_ATTRS.iter().any(|a| has_attr(doc, el, a))
    });
    if elements.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = elements
        .into_iter()
        .filter(|&el| {
            LANG_ATTRS
                .iter()
                .any(|a| attr(doc, el, a).is_some_and(|v| lang_value_invalid(&v)))
                && has_text(doc, el)
        })
        .map(|el| node(doc, el, "The lang value is not a valid language code."))
        .collect();
    verdict(bad)
}
