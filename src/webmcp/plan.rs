// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Validate all input and prepare native control updates before applying any.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use serde::de::{Deserializer, MapAccess, Visitor};
use serde::Deserialize;
use serde_json::Value;

use crate::dom::Document;

use super::forms::{
    accepts_value, checkable_values, input_type, is_tag, option_values, select_options, InputType,
};
use super::number;
use super::schema::{parameter_element, ParameterControls};

/// Updates to apply in order after the complete input has been validated.
/// Control handles are indices into `Document::elements`.
#[derive(Debug)]
pub enum Fill {
    Value(usize, String),
    Checked(usize, bool),
    Select(usize, Vec<String>),
    Checkable {
        handle: usize,
        selected: Arc<HashSet<String>>,
        radio: bool,
    },
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => Some(number::stringify(value)),
        Value::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

fn boolean(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(value) => Some(*value),
        Value::Number(value) => Some(number::integer(value)? != 0),
        Value::String(value) if value.eq_ignore_ascii_case("true") || value == "1" => Some(true),
        Value::String(value) if value.eq_ignore_ascii_case("false") || value == "0" => Some(false),
        _ => None,
    }
}

fn values(value: &Value) -> Option<Vec<String>> {
    let values = value
        .as_array()?
        .iter()
        .map(scalar)
        .collect::<Option<Vec<_>>>()?;
    let unique = values.iter().collect::<HashSet<_>>();
    (unique.len() == values.len()).then_some(values)
}

/// A JSON object that keeps its keys in source order. A repeated key keeps its first
/// position and takes the later value, as an insertion-ordered map does.
struct OrderedObject(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for OrderedObject {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor;

        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = OrderedObject;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries: Vec<(String, Value)> = Vec::new();
                let mut positions: HashMap<String, usize> = HashMap::new();
                while let Some((key, value)) = map.next_entry::<String, Value>()? {
                    match positions.get(&key) {
                        Some(&position) => entries[position].1 = value,
                        None => {
                            positions.insert(key.clone(), entries.len());
                            entries.push((key, value));
                        }
                    }
                }
                Ok(OrderedObject(entries))
            }
        }

        deserializer.deserialize_map(ObjectVisitor)
    }
}

/// Validate all arguments without mutating the DOM.
///
/// Unknown parameters and invalid choices reject the entire fill plan. Returns `None`
/// when the input is not a JSON object or any field fails validation.
pub fn prepare_fill(
    doc: &Document,
    parameters: &ParameterControls,
    input: &str,
) -> Option<Vec<Fill>> {
    let input: OrderedObject = serde_json::from_str(input).ok()?;
    let mut plan = Vec::new();
    for (name, value) in &input.0 {
        let group = parameters
            .iter()
            .find(|(group, _)| group == name)
            .map(|(_, controls)| controls.as_slice())?;
        let element = parameter_element(doc, group)?;
        let first = group[0];
        if is_tag(element, "select") {
            let multiple = element.attr("multiple").is_some();
            let selected = if multiple {
                values(value)?
            } else {
                vec![scalar(value)?]
            };
            let options = select_options(doc, first);
            let choices = option_values(doc, &options);
            if selected.iter().any(|value| !choices.contains(value)) {
                return None;
            }
            // Earlier fields dispatch author events before this field is filled, so keep the
            // values rather than option handles that those events may replace.
            plan.push(Fill::Select(first, selected));
        } else if is_tag(element, "input")
            && input_type(element) == InputType::Checkbox
            && group.len() == 1
        {
            plan.push(Fill::Checked(first, boolean(value)?));
        } else if is_tag(element, "input")
            && matches!(input_type(element), InputType::Checkbox | InputType::Radio)
        {
            let kind = input_type(element);
            let selected = if kind == InputType::Checkbox {
                values(value)?
            } else {
                vec![scalar(value)?]
            };
            let choices = checkable_values(doc, group);
            if selected.iter().any(|value| !choices.contains(value)) {
                return None;
            }
            let selected = Arc::new(selected.into_iter().collect::<HashSet<_>>());
            plan.extend(group.iter().copied().map(|handle| Fill::Checkable {
                handle,
                selected: selected.clone(),
                radio: kind == InputType::Radio,
            }));
        } else {
            let value = scalar(value)?;
            if is_tag(element, "input") {
                let kind = input_type(element);
                let numeric = matches!(kind, InputType::Number | InputType::Range);
                if (numeric && value.is_empty())
                    || (!value.is_empty() && !accepts_value(kind, &value))
                {
                    return None;
                }
            }
            let value = if is_tag(element, "textarea") {
                value.replace("\r\n", "\n").replace('\r', "\n")
            } else {
                value
            };
            plan.push(Fill::Value(first, value));
        }
    }
    Some(plan)
}
