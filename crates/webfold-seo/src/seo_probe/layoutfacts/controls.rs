//! Form controls: every input, select and textarea with its labels and enclosing form, and every
//! form with the number of fields it holds.

use super::tree::{ancestor_tagged, collapsed_text, snippet};
use super::{FormBoxFact, InputFact};
use crate::a11y::css_path;
use crate::dom::{Document, Element};
use std::collections::HashMap;

/// Label text is cut to this many characters.
const LABEL_CHARS: usize = 200;
/// Input types that are not fields a visitor fills in.
const NOT_FIELDS: [&str; 5] = ["hidden", "submit", "button", "reset", "image"];

/// The inputs, selects and textareas of `order`, and the forms of `order`, in document order.
/// `parents` is `tree::parent_map`.
pub(super) fn controls(
    doc: &Document,
    order: &[usize],
    parents: &[Option<usize>],
) -> (Vec<InputFact>, Vec<FormBoxFact>) {
    let labels_for = labels_by_target(doc, order);
    let mut forms = Vec::new();
    let mut form_slot: HashMap<usize, usize> = HashMap::new();
    for &idx in order {
        let el = &doc.elements[idx];
        if el.tag_name.eq_ignore_ascii_case("form") {
            form_slot.insert(idx, forms.len());
            forms.push(FormBoxFact {
                selector: css_path(doc, idx),
                snippet: snippet(doc, idx),
                tool_name: text_attr(el, "toolname"),
                tool_description: text_attr(el, "tooldescription"),
                field_count: 0,
            });
        }
    }

    let mut inputs = Vec::new();
    for &idx in order {
        let el = &doc.elements[idx];
        let tag = el.tag_name.to_ascii_lowercase();
        if !matches!(tag.as_str(), "input" | "select" | "textarea") {
            continue;
        }
        let input_type = if tag == "input" {
            el.attr("type")
                .map(|t| t.trim().to_ascii_lowercase())
                .filter(|t| !t.is_empty())
        } else {
            None
        };
        let is_field = !input_type
            .as_deref()
            .is_some_and(|t| NOT_FIELDS.contains(&t));

        let mut labels = el
            .id
            .as_deref()
            .and_then(|id| labels_for.get(id))
            .cloned()
            .unwrap_or_default();
        if let Some(label) = ancestor_tagged(doc, parents, idx, "label") {
            let text = collapsed_text(doc, label, LABEL_CHARS);
            if !text.is_empty() && !labels.contains(&text) {
                labels.push(text);
            }
        }

        let form = ancestor_tagged(doc, parents, idx, "form");
        if is_field {
            if let Some(slot) = form.and_then(|f| form_slot.get(&f).copied()) {
                forms[slot].field_count += 1;
            }
        }
        inputs.push(InputFact {
            el_idx: idx,
            tag,
            input_type,
            name: el.attr("name").map(str::to_string),
            id: el.id.clone(),
            autocomplete: el.attr("autocomplete").map(str::to_string),
            placeholder: el.attr("placeholder").map(str::to_string),
            labels,
            onpaste: el.attr("onpaste").map(str::to_string),
            form_tool_name: form.and_then(|f| text_attr(&doc.elements[f], "toolname")),
            form_tool_description: form
                .and_then(|f| text_attr(&doc.elements[f], "tooldescription")),
            selector: css_path(doc, idx),
            snippet: snippet(doc, idx),
        });
    }
    (inputs, forms)
}

/// The text of every `<label for=...>`, keyed by the id it names.
fn labels_by_target(doc: &Document, order: &[usize]) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for &idx in order {
        let el = &doc.elements[idx];
        if !el.tag_name.eq_ignore_ascii_case("label") {
            continue;
        }
        let Some(target) = el.attr("for").map(str::trim).filter(|t| !t.is_empty()) else {
            continue;
        };
        let text = collapsed_text(doc, idx, LABEL_CHARS);
        if !text.is_empty() {
            map.entry(target.to_string()).or_default().push(text);
        }
    }
    map
}

/// A trimmed, non-empty attribute value.
fn text_attr(el: &Element, name: &str) -> Option<String> {
    el.attr(name)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}
