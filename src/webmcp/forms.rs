// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Form-control helpers over webfold's DOM: input types, labels, select options,
//! checkable values and the value-acceptance rules used by fill-plan validation.
//! Controls are addressed by their index into `Document::elements`.

use crate::dom::{ChildRef, Document, Element};

/// The input types WebMCP distinguishes. Unknown `type` values fall back to `Text`,
/// as the HTML parser does; types with no parameter shape map to `Unsupported`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputType {
    Text,
    Search,
    Password,
    Tel,
    Url,
    Email,
    Hidden,
    Number,
    Range,
    Color,
    Date,
    DatetimeLocal,
    Month,
    Week,
    Time,
    Checkbox,
    Radio,
    Unsupported,
}

pub(crate) fn input_type(element: &Element) -> InputType {
    let Some(raw) = element.attr("type") else {
        return InputType::Text;
    };
    match raw.to_ascii_lowercase().as_str() {
        "search" => InputType::Search,
        "password" => InputType::Password,
        "tel" => InputType::Tel,
        "url" => InputType::Url,
        "email" => InputType::Email,
        "hidden" => InputType::Hidden,
        "number" => InputType::Number,
        "range" => InputType::Range,
        "color" => InputType::Color,
        "date" => InputType::Date,
        "datetime-local" => InputType::DatetimeLocal,
        "month" => InputType::Month,
        "week" => InputType::Week,
        "time" => InputType::Time,
        "checkbox" => InputType::Checkbox,
        "radio" => InputType::Radio,
        "file" | "submit" | "button" | "reset" | "image" => InputType::Unsupported,
        _ => InputType::Text,
    }
}

pub(crate) fn is_tag(element: &Element, name: &str) -> bool {
    element.tag_name.eq_ignore_ascii_case(name)
}

/// The `ControlKind` code of a form control (`MoliSpec.WebMCP.ControlKind.code`): 0 for the
/// text-like inputs, 1 textarea, 2 select, 3 checkbox, 4 radio, 5 hidden, 6 range, 7 color, and 8
/// for every unsupported input type (file, submit, image, reset, button).
pub(crate) fn kind_code(element: &Element) -> u8 {
    if is_tag(element, "textarea") {
        return 1;
    }
    if is_tag(element, "select") {
        return 2;
    }
    if !is_tag(element, "input") {
        return 8;
    }
    match input_type(element) {
        InputType::Checkbox => 3,
        InputType::Radio => 4,
        InputType::Hidden => 5,
        InputType::Range => 6,
        InputType::Color => 7,
        InputType::Unsupported => 8,
        _ => 0,
    }
}

/// A file input. It is never a tool parameter, but `required` takes effect on it at submission.
pub(crate) fn is_file_input(element: &Element) -> bool {
    is_tag(element, "input")
        && element
            .attr("type")
            .is_some_and(|kind| kind.eq_ignore_ascii_case("file"))
}

/// HTML "actually disabled" (`#concept-fe-disabled`): the control's own `disabled` attribute,
/// or a disabled `fieldset` ancestor unless the control is inside that fieldset's first legend.
pub(crate) fn is_disabled(doc: &Document, control: usize) -> bool {
    let Some(element) = doc.elements.get(control) else {
        return true;
    };
    if element.attr("disabled").is_some() {
        return true;
    }
    ancestors(doc, control).into_iter().any(|ancestor| {
        let Some(fieldset) = doc.elements.get(ancestor) else {
            return false;
        };
        if !is_tag(fieldset, "fieldset") || fieldset.attr("disabled").is_none() {
            return false;
        }
        let first_legend = fieldset.node.children.iter().find_map(|child| match child {
            ChildRef::Element(idx) => doc
                .elements
                .get(*idx)
                .filter(|el| is_tag(el, "legend"))
                .map(|_| *idx),
            ChildRef::Text(_) => None,
        });
        !first_legend.is_some_and(|legend| subtree(doc, legend).contains(&control))
    })
}

/// An `option` is disabled (`#concept-option-disabled`) by its own attribute or by a disabled
/// `optgroup` parent.
pub(crate) fn option_disabled(doc: &Document, option: usize) -> bool {
    let Some(element) = doc.elements.get(option) else {
        return true;
    };
    if element.attr("disabled").is_some() {
        return true;
    }
    element
        .node
        .parent
        .and_then(|parent| doc.elements.get(parent))
        .is_some_and(|parent| is_tag(parent, "optgroup") && parent.attr("disabled").is_some())
}

/// The enabled options of a select, in tree order.
pub(crate) fn enabled_options(doc: &Document, select: usize) -> Vec<usize> {
    select_options(doc, select)
        .into_iter()
        .filter(|option| !option_disabled(doc, *option))
        .collect()
}

/// The values of the enabled options among `options`, in order.
pub(crate) fn enabled_option_values(doc: &Document, options: &[usize]) -> Vec<String> {
    options
        .iter()
        .filter(|option| !option_disabled(doc, **option))
        .map(|option| option_value(doc, *option))
        .collect()
}

/// The options whose selectedness is true (`#selectedness-setting-algorithm`). A multiple select
/// keeps every marked option. A single select keeps its first marked option, or else its first
/// enabled option, which the browser selects by default.
pub(crate) fn chosen_options(doc: &Document, select: usize) -> Vec<usize> {
    let options = select_options(doc, select);
    let multiple = doc
        .elements
        .get(select)
        .is_some_and(|el| el.attr("multiple").is_some());
    let marked: Vec<usize> = options
        .iter()
        .copied()
        .filter(|option| {
            doc.elements
                .get(*option)
                .is_some_and(|el| el.attr("selected").is_some())
        })
        .collect();
    if multiple {
        marked
    } else if let Some(first) = marked.first() {
        vec![*first]
    } else {
        options
            .into_iter()
            .find(|option| !option_disabled(doc, *option))
            .into_iter()
            .collect()
    }
}

/// The placeholder label option of a select: its first option, with value "", a child of the
/// select, and enabled.
pub(crate) fn placeholder_option(doc: &Document, select: usize) -> Option<usize> {
    let first = *select_options(doc, select).first()?;
    let child_of_select = doc.elements.get(first)?.node.parent == Some(select);
    (child_of_select && option_value(doc, first).is_empty() && !option_disabled(doc, first))
        .then_some(first)
}

/// HTML ASCII whitespace: space, tab, line feed, form feed and carriage return.
fn trim_ascii_whitespace(text: &str) -> &str {
    text.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\u{c}' | '\r'))
}

/// The value a control holds after the value sanitization algorithm
/// (`#value-sanitization-algorithm`): the text kinds lose their newlines, `url` and `email`
/// are also trimmed (each address of a multiple email), and textarea values use LF newlines.
pub(crate) fn sanitize_text(element: &Element, value: &str) -> String {
    if is_tag(element, "textarea") {
        return value.replace("\r\n", "\n").replace('\r', "\n");
    }
    let stripped: String = value
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n'))
        .collect();
    match input_type(element) {
        InputType::Text | InputType::Search | InputType::Password | InputType::Tel => stripped,
        InputType::Url => trim_ascii_whitespace(&stripped).to_owned(),
        InputType::Email if element.attr("multiple").is_some() => stripped
            .split(',')
            .map(trim_ascii_whitespace)
            .collect::<Vec<_>>()
            .join(","),
        InputType::Email => trim_ascii_whitespace(&stripped).to_owned(),
        _ => value.to_owned(),
    }
}

/// `root` followed by its element descendants, in document order.
pub(crate) fn subtree(doc: &Document, root: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(idx) = stack.pop() {
        let Some(element) = doc.elements.get(idx) else {
            continue;
        };
        out.push(idx);
        for child in element.node.children.iter().rev() {
            if let ChildRef::Element(child_idx) = child {
                stack.push(*child_idx);
            }
        }
    }
    out
}

/// Element ancestors of `idx`, nearest first.
pub(crate) fn ancestors(doc: &Document, idx: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut current = doc.elements.get(idx).and_then(|el| el.node.parent);
    while let Some(parent) = current {
        out.push(parent);
        current = doc.elements.get(parent).and_then(|el| el.node.parent);
    }
    out
}

/// Concatenated text of an element's subtree, unmodified.
pub(crate) fn text_content(doc: &Document, idx: usize) -> String {
    let mut out = String::new();
    let mut stack = vec![ChildRef::Element(idx)];
    while let Some(child) = stack.pop() {
        match child {
            ChildRef::Text(text_idx) => {
                if let Some(node) = doc.nodes.get(text_idx) {
                    out.push_str(&node.node_value);
                }
            }
            ChildRef::Element(el_idx) => {
                if let Some(element) = doc.elements.get(el_idx) {
                    stack.extend(element.node.children.iter().rev().copied());
                }
            }
        }
    }
    out
}

/// HTML "strip and collapse ASCII whitespace".
pub(crate) fn collapse_whitespace(text: &str) -> String {
    text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_labelable(doc: &Document, idx: usize) -> bool {
    let Some(element) = doc.elements.get(idx) else {
        return false;
    };
    [
        "button", "meter", "output", "progress", "select", "textarea",
    ]
    .iter()
    .any(|tag| is_tag(element, tag))
        || (is_tag(element, "input") && input_type(element) != InputType::Hidden)
}

/// `<label>` elements that label `control`: a `for` attribute naming the control's id,
/// or, without `for`, a label whose first labelable descendant is the control.
pub fn labels_for(doc: &Document, control: usize) -> Vec<usize> {
    let Some(control_el) = doc.elements.get(control) else {
        return Vec::new();
    };
    let id = control_el.attr("id").filter(|id| !id.is_empty());
    let mut out = Vec::new();
    for (idx, label) in doc.elements.iter().enumerate() {
        if !is_tag(label, "label") {
            continue;
        }
        let labels = match label.attr("for") {
            Some(target) => id == Some(target),
            None => {
                subtree(doc, idx)
                    .into_iter()
                    .skip(1)
                    .find(|candidate| is_labelable(doc, *candidate))
                    == Some(control)
            }
        };
        if labels {
            out.push(idx);
        }
    }
    out
}

/// Label text with interactive descendants skipped.
pub(crate) fn label_text(doc: &Document, label: usize) -> String {
    let mut text = String::new();
    let mut stack = vec![ChildRef::Element(label)];
    while let Some(child) = stack.pop() {
        match child {
            ChildRef::Text(text_idx) => {
                if let Some(node) = doc.nodes.get(text_idx) {
                    text.push_str(&node.node_value);
                }
            }
            ChildRef::Element(el_idx) => {
                let Some(element) = doc.elements.get(el_idx) else {
                    continue;
                };
                if [
                    "button", "input", "meter", "output", "progress", "select", "textarea",
                ]
                .iter()
                .any(|tag| is_tag(element, tag))
                {
                    continue;
                }
                stack.extend(element.node.children.iter().rev().copied());
            }
        }
    }
    text.trim().to_owned()
}

/// Joined text of every label for `control`, as used for parameter descriptions.
pub(crate) fn control_label(
    doc: &Document,
    control: usize,
    label_handles: &impl Fn(usize) -> Vec<usize>,
) -> String {
    label_handles(control)
        .into_iter()
        .map(|label| label_text(doc, label))
        .collect::<Vec<_>>()
        .join("; ")
}

/// `<option>` elements under a select, in document order.
pub(crate) fn select_options(doc: &Document, select: usize) -> Vec<usize> {
    subtree(doc, select)
        .into_iter()
        .skip(1)
        .filter(|idx| {
            doc.elements
                .get(*idx)
                .is_some_and(|el| is_tag(el, "option"))
        })
        .collect()
}

/// An option's submitted value: its `value` attribute, else its collapsed text.
pub(crate) fn option_value(doc: &Document, option: usize) -> String {
    match doc.elements.get(option).and_then(|el| el.attr("value")) {
        Some(value) => value.to_owned(),
        None => collapse_whitespace(&text_content(doc, option)),
    }
}

pub(crate) fn option_values(doc: &Document, options: &[usize]) -> Vec<String> {
    options
        .iter()
        .map(|option| option_value(doc, *option))
        .collect()
}

/// Checkbox and radio values; a missing `value` attribute means `on`.
pub(crate) fn checkable_values(doc: &Document, controls: &[usize]) -> Vec<String> {
    controls
        .iter()
        .map(|control| {
            doc.elements
                .get(*control)
                .and_then(|el| el.attr("value"))
                .unwrap_or("on")
                .to_owned()
        })
        .collect()
}

/// Whether a non-empty value survives HTML value sanitization for `kind`. Only acceptance
/// matters: rejected values never reach the DOM. Invalid range values sanitize to the
/// midpoint and invalid colors to black, so both are accepted.
pub(crate) fn accepts_value(kind: InputType, value: &str) -> bool {
    let stripped: String = value
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n'))
        .collect();
    match kind {
        InputType::Number => valid_floating_point(value),
        InputType::Range | InputType::Color => true,
        InputType::Date => date_parts(value).is_some(),
        InputType::Month => year_month(value).is_some(),
        InputType::Week => year_week(value).is_some(),
        InputType::Time => valid_time(value),
        InputType::DatetimeLocal => value
            .split_once('T')
            .or_else(|| value.split_once(' '))
            .is_some_and(|(date, time)| date_parts(date).is_some() && valid_time(time)),
        InputType::Url | InputType::Email => !stripped
            .trim_matches(|c: char| c.is_ascii_whitespace())
            .is_empty(),
        _ => !stripped.is_empty(),
    }
}

fn valid_floating_point(value: &str) -> bool {
    let bytes = value.strip_prefix('-').unwrap_or(value).as_bytes();
    let digits = |i: &mut usize| {
        let start = *i;
        while *i < bytes.len() && bytes[*i].is_ascii_digit() {
            *i += 1;
        }
        *i > start
    };
    let mut i = 0;
    if !digits(&mut i) {
        return false;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        if !digits(&mut i) {
            return false;
        }
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        if !digits(&mut i) {
            return false;
        }
    }
    i == bytes.len() && value.parse::<f64>().is_ok_and(f64::is_finite)
}

/// A string of exactly `len` ASCII digits.
fn fixed_digits(text: &str, len: usize) -> Option<u32> {
    if text.len() == len && text.bytes().all(|b| b.is_ascii_digit()) {
        text.parse().ok()
    } else {
        None
    }
}

/// A calendar year: four to nine digits, not zero.
fn year(text: &str) -> Option<u32> {
    if text.len() < 4 || text.len() > 9 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|year| *year > 0)
}

fn is_leap(year: u32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn date_parts(value: &str) -> Option<(u32, u32, u32)> {
    let mut parts = value.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let (y, m, d) = (year(y)?, fixed_digits(m, 2)?, fixed_digits(d, 2)?);
    let days = match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return None,
    };
    (1..=days).contains(&d).then_some((y, m, d))
}

fn year_month(value: &str) -> Option<(u32, u32)> {
    let (y, m) = value.split_once('-')?;
    let (y, m) = (year(y)?, fixed_digits(m, 2)?);
    (1..=12).contains(&m).then_some((y, m))
}

fn year_week(value: &str) -> Option<(u32, u32)> {
    let (y, w) = value.split_once("-W")?;
    let (y, w) = (year(y)?, fixed_digits(w, 2)?);
    (1..=weeks_in_year(y)).contains(&w).then_some((y, w))
}

/// ISO 8601 week count: 53 when `p(y) == 4` or `p(y - 1) == 3`, else 52.
fn weeks_in_year(year: u32) -> u32 {
    let p = |y: u64| (y + y / 4 - y / 100 + y / 400) % 7;
    let y = u64::from(year);
    if p(y) == 4 || p(y - 1) == 3 {
        53
    } else {
        52
    }
}

fn valid_time(value: &str) -> bool {
    let mut parts = value.split(':');
    let (Some(hour), Some(minute)) = (parts.next(), parts.next()) else {
        return false;
    };
    let second = parts.next();
    if parts.next().is_some() {
        return false;
    }
    let (Some(hour), Some(minute)) = (fixed_digits(hour, 2), fixed_digits(minute, 2)) else {
        return false;
    };
    if hour > 23 || minute > 59 {
        return false;
    }
    let Some(second) = second else {
        return true;
    };
    let (whole, fraction) = match second.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (second, None),
    };
    let Some(seconds) = fixed_digits(whole, 2) else {
        return false;
    };
    seconds <= 59
        && fraction.map_or(true, |f| {
            (1..=3).contains(&f.len()) && f.bytes().all(|b| b.is_ascii_digit())
        })
}
