// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Form controls retain DOM order in their JSON schema.

use crate::dom::{Document, Element};
use crate::html_extract::algebra::webmcp_control_eligible;

use super::forms::{
    ancestors, checkable_values, control_label, enabled_options, input_type, is_disabled, is_tag,
    kind_code, option_values, subtree, text_content, InputType,
};
use super::validity::parameter_required;

/// Eligible controls grouped by trimmed parameter name, in first-appearance (DOM) order.
pub type ParameterControls = Vec<(String, Vec<usize>)>;

const DATE_CONTEXT: &str = "Dates MUST be provided in 'YYYY-MM-DD' format.";

/// Group the form controls under `root` by trimmed `name`, keeping the eligible ones. A control
/// is eligible when `webmcp_control_eligible` holds: it is a supported kind, not actually disabled
/// (`is_disabled`, which includes a disabled fieldset), and not readonly where `readonly` takes
/// effect. Shape checks happen later, when the schema or fill plan is built.
pub fn parameter_controls(doc: &Document, root: usize) -> ParameterControls {
    let mut groups: ParameterControls = Vec::new();
    for idx in subtree(doc, root) {
        let Some(element) = doc.elements.get(idx) else {
            continue;
        };
        let is_control =
            is_tag(element, "select") || is_tag(element, "textarea") || is_tag(element, "input");
        if !is_control {
            continue;
        }
        let eligible = webmcp_control_eligible(
            kind_code(element),
            is_disabled(doc, idx),
            element.attr("readonly").is_some(),
        );
        if !eligible {
            continue;
        }
        let Some(name) = element
            .attr("name")
            .map(str::trim)
            .filter(|n| !n.is_empty())
        else {
            continue;
        };
        match groups.iter_mut().find(|(group, _)| group == name) {
            Some((_, controls)) => controls.push(idx),
            None => groups.push((name.to_owned(), vec![idx])),
        }
    }
    groups
}

/// Describe eligible form controls in parameter and DOM order.
///
/// Label ownership (`label_handles`) and HTML pattern validity (`pattern_is_usable`) are
/// supplied by the caller, as the browser does in moli.
pub fn input_schema(
    doc: &Document,
    parameters: ParameterControls,
    label_handles: impl Fn(usize) -> Vec<usize>,
    mut pattern_is_usable: impl FnMut(&str) -> bool,
) -> String {
    let mut properties = Vec::new();
    let mut required = Vec::new();
    for (name, controls) in parameters {
        if let Some(property) =
            parameter_schema(doc, &controls, &label_handles, &mut pattern_is_usable)
        {
            let is_required = parameter_required(doc, &controls);
            if is_required {
                required.push(json_string(&name));
            }
            properties.push((name, property));
        }
    }
    object(vec![
        ("type", json_string("object")),
        ("properties", object(properties)),
        ("required", array(required)),
    ])
}

/// Check only the control shape. Executing a tool does not need to serialize a schema or
/// traverse labels to establish which parameters it accepts.
pub(crate) fn parameter_element<'a>(doc: &'a Document, controls: &[usize]) -> Option<&'a Element> {
    let element = doc.elements.get(*controls.first()?)?;
    if is_tag(element, "select") || is_tag(element, "textarea") {
        return (controls.len() == 1).then_some(element);
    }
    if !is_tag(element, "input") {
        return None;
    }
    let kind = input_type(element);
    let uniform = controls.iter().all(|handle| {
        doc.elements
            .get(*handle)
            .is_some_and(|input| is_tag(input, "input") && input_type(input) == kind)
    });
    if !uniform {
        return None;
    }
    let supported = match kind {
        InputType::Checkbox | InputType::Radio => true,
        InputType::Hidden => {
            controls.len() == 1
                && element
                    .attr("toolparamdescription")
                    .is_some_and(|value| !value.is_empty())
        }
        InputType::Unsupported => false,
        _ => controls.len() == 1,
    };
    supported.then_some(element)
}

fn parameter_schema(
    doc: &Document,
    controls: &[usize],
    label_handles: &impl Fn(usize) -> Vec<usize>,
    pattern_is_usable: &mut impl FnMut(&str) -> bool,
) -> Option<String> {
    let element = parameter_element(doc, controls)?;
    let mut fields: Vec<(&str, String)>;
    if is_tag(element, "select") {
        let options = enabled_options(doc, controls[0]);
        let values = option_values(doc, &options);
        let alternatives = options
            .iter()
            .zip(&values)
            .map(|(option, value)| alternative(value, Some(text_content(doc, *option))))
            .collect();
        fields = choices_schema(alternatives, &values, element.attr("multiple").is_some());
    } else if is_tag(element, "textarea") {
        fields = vec![("type", json_string("string"))];
    } else {
        let kind = input_type(element);
        fields = match kind {
            InputType::Checkbox if controls.len() == 1 => vec![("type", json_string("boolean"))],
            InputType::Checkbox | InputType::Radio => {
                let values = checkable_values(doc, controls);
                let alternatives = values
                    .iter()
                    .zip(controls)
                    .map(|(value, control)| {
                        let title = control_label(doc, *control, label_handles);
                        alternative(value, (!title.is_empty()).then_some(title))
                    })
                    .collect();
                choices_schema(alternatives, &values, kind == InputType::Checkbox)
            }
            InputType::Number | InputType::Range => numeric_fields(element, kind),
            InputType::Text
            | InputType::Search
            | InputType::Password
            | InputType::Tel
            | InputType::Url
            | InputType::Email
            | InputType::Hidden => vec![("type", json_string("string"))],
            InputType::Color => vec![
                ("type", json_string("string")),
                ("format", json_string("^#[0-9a-zA-Z]{6}$")),
            ],
            InputType::Date
            | InputType::DatetimeLocal
            | InputType::Month
            | InputType::Week
            | InputType::Time => vec![
                ("type", json_string("string")),
                ("format", json_string(&temporal_format(element, kind))),
            ],
            InputType::Unsupported => return None,
        };
        let takes_pattern = matches!(
            kind,
            InputType::Text
                | InputType::Search
                | InputType::Password
                | InputType::Tel
                | InputType::Url
                | InputType::Email
                | InputType::Hidden
                | InputType::Number
        );
        if takes_pattern {
            if let Some(pattern) = element.attr("pattern") {
                if pattern_is_usable(pattern) {
                    fields.push(("pattern", json_string(pattern)));
                }
            }
        }
    }

    let mut description = description(doc, controls, label_handles);
    if input_type(element) == InputType::Date {
        description = if description.is_empty() {
            DATE_CONTEXT.to_owned()
        } else {
            format!("{description} ({DATE_CONTEXT})")
        };
    }
    if !description.is_empty() {
        fields.push(("description", json_string(&description)));
    }
    Some(object(fields))
}

fn numeric_fields(element: &Element, kind: InputType) -> Vec<(&'static str, String)> {
    let range = kind == InputType::Range;
    let minimum = number_attribute(element, "min").or(range.then_some(0.0));
    let maximum = number_attribute(element, "max")
        .or(range.then_some(100.0))
        .map(|maximum| {
            if range {
                maximum.max(minimum.unwrap_or(0.0))
            } else {
                maximum
            }
        });
    let mut fields = vec![("type", json_string("number"))];
    if let Some(value) = minimum {
        fields.push(("minimum", json_number(value)));
    }
    if let Some(value) = maximum {
        fields.push(("maximum", json_number(value)));
    }
    // An explicit, positive step that the value 0 lies on becomes `multipleOf`.
    if let Some(step) = number_attribute(element, "step").filter(|step| *step > 0.0) {
        let base = number_attribute(element, "min")
            .or_else(|| number_attribute(element, "value"))
            .unwrap_or(0.0);
        let quotient = (0.0 - base) / step;
        if (quotient - quotient.round()).abs() < 1e-9 {
            fields.push(("multipleOf", json_number(step)));
        }
    }
    fields
}

/// A finite numeric attribute, parsed with HTML's leading-character check.
fn number_attribute(element: &Element, name: &str) -> Option<f64> {
    let value = element.attr(name)?;
    if !matches!(value.as_bytes().first()?, b'-' | b'.' | b'0'..=b'9') {
        return None;
    }
    value.parse::<f64>().ok().filter(|value| value.is_finite())
}

fn temporal_format(element: &Element, kind: InputType) -> String {
    match kind {
        InputType::Date => "date".into(),
        InputType::Month => "^[0-9]{4}-(0[1-9]|1[0-2])$".into(),
        InputType::Week => "^[0-9]{4}-W(0[1-9]|[1-4][0-9]|5[0-3])$".into(),
        _ => {
            // The step attribute is in seconds; the default is one minute.
            let step_ms = number_attribute(element, "step")
                .filter(|step| *step > 0.0)
                .map_or(60_000.0, |step| step * 1000.0);
            let prefix = if kind == InputType::DatetimeLocal {
                "[0-9]{4}-(0[1-9]|1[0-2])-[0-9]{2}T"
            } else {
                ""
            };
            let seconds = if step_ms < 1000.0 {
                r"(:[0-5][0-9](\.[0-9]{1,3})?)?"
            } else if step_ms < 60_000.0 {
                "(:[0-5][0-9])?"
            } else {
                ""
            };
            format!("^{prefix}([01][0-9]|2[0-3]):[0-5][0-9]{seconds}$")
        }
    }
}

fn alternative(value: &str, title: Option<String>) -> String {
    let mut fields = vec![
        ("type", json_string("string")),
        ("const", json_string(value)),
    ];
    if let Some(title) = title {
        fields.push(("title", json_string(&title)));
    }
    object(fields)
}

fn choices_schema(
    alternatives: Vec<String>,
    values: &[String],
    multiple: bool,
) -> Vec<(&'static str, String)> {
    let choices = vec![
        ("type", json_string("string")),
        ("anyOf", array(alternatives)),
        (
            "enum",
            array(values.iter().map(|value| json_string(value)).collect()),
        ),
    ];
    if multiple {
        vec![
            ("type", json_string("array")),
            ("items", object(choices)),
            ("uniqueItems", "true".to_owned()),
        ]
    } else {
        choices
    }
}

fn description(
    doc: &Document,
    controls: &[usize],
    label_handles: &impl Fn(usize) -> Vec<usize>,
) -> String {
    let Some(element) = doc.elements.get(controls[0]) else {
        return String::new();
    };
    if controls.len() == 1 {
        if let Some(value) = element
            .attr("toolparamdescription")
            .filter(|value| !value.is_empty())
        {
            return value.to_owned();
        }
        let text = control_label(doc, controls[0], label_handles);
        if !text.is_empty() {
            return text;
        }
        return element
            .attr("aria-description")
            .unwrap_or_default()
            .to_owned();
    }
    // Several controls share one parameter: use the nearest fieldset that contains them all.
    for ancestor in ancestors(doc, controls[0]) {
        let Some(fieldset) = doc.elements.get(ancestor) else {
            continue;
        };
        if !is_tag(fieldset, "fieldset") {
            continue;
        }
        let members = subtree(doc, ancestor);
        if controls.iter().all(|control| members.contains(control)) {
            return fieldset
                .attr("toolparamdescription")
                .unwrap_or_default()
                .to_owned();
        }
    }
    String::new()
}

/// JSON text for a string, with escaping.
fn json_string(value: &str) -> String {
    serde_json::to_string(value).expect("string JSON")
}

fn json_number(value: f64) -> String {
    serde_json::to_string(&value).expect("finite JSON number")
}

fn array(items: Vec<String>) -> String {
    format!("[{}]", items.join(","))
}

/// A JSON object whose keys keep the order given.
fn object<K: AsRef<str>>(fields: Vec<(K, String)>) -> String {
    let body: Vec<String> = fields
        .into_iter()
        .map(|(key, value)| format!("{}:{}", json_string(key.as_ref()), value))
        .collect();
    format!("{{{}}}", body.join(","))
}
