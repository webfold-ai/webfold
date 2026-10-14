//! Applying a validated fill plan to a live document, and reading back what a browser would
//! submit for the form. Both work on the document's attributes: `value` for text-like
//! controls and `textarea`, `checked` for checkables, `selected` for `<option>`s.

use crate::dom::Document;

use super::forms::{
    chosen_options, input_type, is_disabled, is_tag, option_disabled, option_value, option_values,
    sanitize_text, select_options, subtree, text_content, InputType,
};
use super::Fill;

/// Apply one control update. Returns the handle whose `input` and `change` events a browser
/// would fire, or `None` when the update leaves the control as it was.
pub(crate) fn apply_fill(doc: &mut Document, fill: &Fill) -> Option<usize> {
    match fill {
        Fill::Value(handle, value) => {
            let before = doc.elements.get(*handle)?.attr("value").map(str::to_string);
            if before.as_deref() == Some(value.as_str()) {
                return None;
            }
            doc.set_attribute(*handle, "value", Some(value));
            Some(*handle)
        }
        Fill::Checked(handle, checked) => set_checked(doc, *handle, *checked),
        Fill::Checkable {
            handle, selected, ..
        } => {
            let value = doc.elements.get(*handle)?.attr("value").unwrap_or("on");
            let checked = selected.contains(value);
            set_checked(doc, *handle, checked)
        }
        Fill::Select(handle, chosen) => {
            let options = select_options(doc, *handle);
            let values = option_values(doc, &options);
            let disabled: Vec<bool> = options
                .iter()
                .map(|option| option_disabled(doc, *option))
                .collect();
            let mut changed = false;
            // A disabled option cannot be picked. A single-select keeps only the first matching
            // enabled option; a multiple-select keeps all of them.
            let multiple = doc.elements.get(*handle)?.attr("multiple").is_some();
            let mut claimed = false;
            for ((option, value), disabled) in options.iter().zip(&values).zip(&disabled) {
                let wanted = chosen.contains(value) && !disabled && (multiple || !claimed);
                if wanted {
                    claimed = true;
                }
                let was = doc.elements[*option].attr("selected").is_some();
                if was != wanted {
                    changed = true;
                    doc.set_attribute(*option, "selected", wanted.then_some(""));
                }
            }
            changed.then_some(*handle)
        }
    }
}

fn set_checked(doc: &mut Document, handle: usize, checked: bool) -> Option<usize> {
    let was = doc.elements.get(handle)?.attr("checked").is_some();
    if was == checked {
        return None;
    }
    doc.set_attribute(handle, "checked", checked.then_some(""));
    Some(handle)
}

/// The `(name, value)` pairs a browser would submit for `form` in the document's current state:
/// every named, enabled control in tree order. Buttons, file inputs and unchecked checkables are
/// left out; a single-select with no `selected` option submits its first option.
pub(crate) fn form_entries(doc: &Document, form: usize) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for idx in subtree(doc, form).into_iter().skip(1) {
        let Some(element) = doc.elements.get(idx) else {
            continue;
        };
        let Some(name) = element.attr("name").filter(|name| !name.is_empty()) else {
            continue;
        };
        if is_disabled(doc, idx) {
            continue;
        }
        if is_tag(element, "select") {
            // Disabled options are not in the entry list.
            for option in chosen_options(doc, idx) {
                if !option_disabled(doc, option) {
                    pairs.push((name.to_string(), option_value(doc, option)));
                }
            }
        } else if is_tag(element, "textarea") {
            let value = element
                .attr("value")
                .map(str::to_string)
                .unwrap_or_else(|| text_content(doc, idx));
            pairs.push((name.to_string(), value));
        } else if is_tag(element, "input") {
            let kind = input_type(element);
            if matches!(kind, InputType::Unsupported) {
                continue;
            }
            // The value a browser holds is the sanitized one (set when the attribute is set).
            let value = sanitize_text(element, element.attr("value").unwrap_or_default());
            if matches!(kind, InputType::Checkbox | InputType::Radio) {
                if element.attr("checked").is_some() {
                    pairs.push((
                        name.to_string(),
                        element.attr("value").unwrap_or("on").to_string(),
                    ));
                }
                continue;
            }
            pairs.push((name.to_string(), value.to_string()));
        }
    }
    pairs
}

/// `application/x-www-form-urlencoded` body for a list of entries.
pub(crate) fn form_body(entries: &[(String, String)]) -> String {
    entries
        .iter()
        .map(|(name, value)| format!("{}={}", form_encode(name), form_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// The URL a GET submission navigates to: the action with its query and fragment replaced.
pub(crate) fn submission_url(action: &str, entries: &[(String, String)]) -> String {
    let base = action.split('#').next().unwrap_or(action);
    let base = base.split('?').next().unwrap_or(base);
    format!("{base}?{}", form_body(entries))
}

/// `application/x-www-form-urlencoded` encoding of one name or value.
pub(crate) fn form_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b' ' => out.push('+'),
            b'*' | b'-' | b'.' | b'_' => out.push(byte as char),
            byte if byte.is_ascii_alphanumeric() => out.push(byte as char),
            byte => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
