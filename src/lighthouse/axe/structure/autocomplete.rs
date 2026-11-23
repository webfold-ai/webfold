//! Rule `autocomplete-valid`: the value of an `autocomplete` attribute must follow the HTML autofill
//! token grammar: `on` or `off` alone, or an optional `section-*` token, an optional `shipping` or
//! `billing`, an optional contact hint (`home`, `work`, `mobile`, `fax`, `pager`), one field name,
//! and an optional `webauthn` last.

use super::util::{attr, attr_nonblank, has_attr, node, tag_of, verdict, View};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const AUTOCOMPLETE_VALID: RuleDef = RuleDef {
    id: "autocomplete-valid",
    impact: "serious",
    tags: &[
        "cat.forms",
        "wcag21aa",
        "wcag135",
        "EN-301-549",
        "EN-9.1.3.5",
        "ACT",
        "RGAAv4",
        "RGAA-11.13.1",
    ],
    check: check_autocomplete_valid,
};

const FIELD_NAMES: &[&str] = &[
    "name",
    "honorific-prefix",
    "given-name",
    "additional-name",
    "family-name",
    "honorific-suffix",
    "nickname",
    "username",
    "new-password",
    "current-password",
    "one-time-code",
    "organization-title",
    "organization",
    "street-address",
    "address-line1",
    "address-line2",
    "address-line3",
    "address-level4",
    "address-level3",
    "address-level2",
    "address-level1",
    "country",
    "country-name",
    "postal-code",
    "cc-name",
    "cc-given-name",
    "cc-additional-name",
    "cc-family-name",
    "cc-number",
    "cc-exp",
    "cc-exp-month",
    "cc-exp-year",
    "cc-csc",
    "cc-type",
    "transaction-currency",
    "transaction-amount",
    "language",
    "bday",
    "bday-day",
    "bday-month",
    "bday-year",
    "sex",
    "tel",
    "tel-country-code",
    "tel-national",
    "tel-area-code",
    "tel-local",
    "tel-local-prefix",
    "tel-local-suffix",
    "tel-extension",
    "email",
    "impp",
    "url",
    "photo",
];

/// Fields a contact hint (home, work, mobile, fax, pager) may precede.
const CONTACT_FIELDS: &[&str] = &[
    "tel",
    "tel-country-code",
    "tel-national",
    "tel-area-code",
    "tel-local",
    "tel-local-prefix",
    "tel-local-suffix",
    "tel-extension",
    "email",
    "impp",
];

const CONTACT_HINTS: &[&str] = &["home", "work", "mobile", "fax", "pager"];

/// True when `value` is a valid autofill token sequence.
pub fn is_valid_autofill(value: &str) -> bool {
    let tokens: Vec<String> = value
        .split_ascii_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    match tokens.as_slice() {
        [] => return false,
        [only] if only == "on" || only == "off" => return true,
        _ => {}
    }
    let mut rest: &[String] = &tokens;
    if let Some(first) = rest.first() {
        if first
            .strip_prefix("section-")
            .is_some_and(|name| !name.is_empty())
        {
            rest = &rest[1..];
        }
    }
    if rest
        .first()
        .is_some_and(|t| t == "shipping" || t == "billing")
    {
        rest = &rest[1..];
    }
    let mut contact_hint = false;
    if rest
        .first()
        .is_some_and(|t| CONTACT_HINTS.contains(&t.as_str()))
    {
        contact_hint = true;
        rest = &rest[1..];
    }
    let Some(field) = rest.first() else {
        return false;
    };
    if !FIELD_NAMES.contains(&field.as_str()) {
        return false;
    }
    if contact_hint && !CONTACT_FIELDS.contains(&field.as_str()) {
        return false;
    }
    rest = &rest[1..];
    if rest.first().is_some_and(|t| t == "webauthn") {
        rest = &rest[1..];
    }
    rest.is_empty()
}

fn check_autocomplete_valid(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let controls = view.visible_elements(|el| {
        matches!(tag_of(doc, el).as_str(), "input" | "select" | "textarea")
            && attr_nonblank(doc, el, "autocomplete").is_some()
            && !has_attr(doc, el, "readonly")
            && !has_attr(doc, el, "disabled")
            && !attr(doc, el, "aria-readonly").is_some_and(|v| v.eq_ignore_ascii_case("true"))
            && !attr(doc, el, "aria-disabled").is_some_and(|v| v.eq_ignore_ascii_case("true"))
            && !(tag_of(doc, el) == "input"
                && attr(doc, el, "type").is_some_and(|t| {
                    matches!(
                        t.to_ascii_lowercase().as_str(),
                        "submit" | "reset" | "button" | "hidden"
                    )
                }))
    });
    if controls.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = controls
        .into_iter()
        .filter(|&el| {
            let value = attr(doc, el, "autocomplete").unwrap_or_default();
            !is_valid_autofill(&value)
        })
        .map(|el| {
            let value = attr(doc, el, "autocomplete").unwrap_or_default();
            node(
                doc,
                el,
                &format!(
                    "The autocomplete value \"{}\" is not a valid autofill token sequence.",
                    value.trim()
                ),
            )
        })
        .collect();
    verdict(bad)
}
