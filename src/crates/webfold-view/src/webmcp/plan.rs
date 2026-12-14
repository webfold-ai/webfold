// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Validate all input and prepare native control updates before applying any.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use serde::de::{Deserializer, MapAccess, Visitor};
use serde::Deserialize;
use serde_json::Value;

use crate::dom::{Document, Element};
use crate::html_extract::algebra::{webmcp_choice_accept, webmcp_coerce_bool, webmcp_entry_accept};

use super::forms::{
    accepts_value, checkable_values, enabled_option_values, input_type, is_tag, sanitize_text,
    select_options, InputType,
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

/// Boolean coercion. The decision table is `webmcp_coerce_bool` in the proof kernel; this
/// function only classifies the JSON scalar for it.
fn boolean(value: &Value) -> Option<bool> {
    let (kind, boolean_value, number_class, text_class) = match value {
        Value::Bool(value) => (0, *value, 0, 0),
        Value::Number(value) => (1, false, classify_number(value), 0),
        Value::String(value) => (2, false, 0, classify_text(value)),
        _ => (3, false, 0, 0),
    };
    match webmcp_coerce_bool(kind, boolean_value, number_class, text_class) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

/// 0 for a non-integral number (rejected), 1 for integral zero, 2 for any other integer.
fn classify_number(value: &serde_json::Number) -> u8 {
    match number::integer(value) {
        None => 0,
        Some(0) => 1,
        Some(_) => 2,
    }
}

/// 1 for "true" (any case) or "1", 2 for "false" (any case) or "0", 0 otherwise.
fn classify_text(value: &str) -> u8 {
    if value.eq_ignore_ascii_case("true") || value == "1" {
        1
    } else if value.eq_ignore_ascii_case("false") || value == "0" {
        2
    } else {
        0
    }
}

/// A JSON array of scalars, as the list of their strings. Whether the list is an acceptable
/// choice is decided by [`choice_accepted`].
fn values(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(scalar).collect()
}

/// The chosen values of a choice: an array of scalars for a multiple choice, one scalar otherwise.
fn choice_values(value: &Value, multiple: bool) -> Option<Vec<String>> {
    if multiple {
        values(value)
    } else {
        scalar(value).map(|value| vec![value])
    }
}

/// Whether the given values are an acceptable choice. `webmcp_choice_accept` takes the number of
/// values, the number of distinct values among them and the number that are offered.
fn choice_accepted(multiple: bool, selected: &[String], offered: &[String]) -> bool {
    let distinct = selected.iter().collect::<HashSet<_>>().len();
    let hits = selected
        .iter()
        .filter(|value| offered.contains(*value))
        .count();
    webmcp_choice_accept(
        multiple,
        selected.len() as u64,
        distinct as u64,
        hits as u64,
    )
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

/// The fills for one supplied argument, and whether the parameter's shape accepts its value.
/// A rejected value yields no fills.
fn entry_fills(
    doc: &Document,
    group: &[usize],
    element: &Element,
    value: &Value,
) -> (Vec<Fill>, bool) {
    let first = group[0];
    if is_tag(element, "select") {
        let multiple = element.attr("multiple").is_some();
        let Some(selected) = choice_values(value, multiple) else {
            return (Vec::new(), false);
        };
        let offered = enabled_option_values(doc, &select_options(doc, first));
        if !choice_accepted(multiple, &selected, &offered) {
            return (Vec::new(), false);
        }
        // Earlier fields dispatch author events before this field is filled, so keep the
        // values rather than option handles that those events may replace.
        (vec![Fill::Select(first, selected)], true)
    } else if is_tag(element, "input")
        && input_type(element) == InputType::Checkbox
        && group.len() == 1
    {
        match boolean(value) {
            Some(checked) => (vec![Fill::Checked(first, checked)], true),
            None => (Vec::new(), false),
        }
    } else if is_tag(element, "input")
        && matches!(input_type(element), InputType::Checkbox | InputType::Radio)
    {
        let radio = input_type(element) == InputType::Radio;
        let Some(selected) = choice_values(value, !radio) else {
            return (Vec::new(), false);
        };
        let offered = checkable_values(doc, group);
        if !choice_accepted(!radio, &selected, &offered) {
            return (Vec::new(), false);
        }
        let selected = Arc::new(selected.into_iter().collect::<HashSet<_>>());
        let fills = group
            .iter()
            .copied()
            .map(|handle| Fill::Checkable {
                handle,
                selected: selected.clone(),
                radio,
            })
            .collect();
        (fills, true)
    } else {
        let Some(raw) = scalar(value) else {
            return (Vec::new(), false);
        };
        let value = sanitize_text(element, &raw);
        let accepted = if is_tag(element, "input") {
            let kind = input_type(element);
            let numeric = matches!(kind, InputType::Number | InputType::Range);
            !(numeric && value.is_empty()) && (value.is_empty() || accepts_value(kind, &value))
        } else {
            true
        };
        if !accepted {
            return (Vec::new(), false);
        }
        (vec![Fill::Value(first, value)], true)
    }
}

/// Validate all arguments without mutating the DOM.
///
/// Unknown parameters and invalid choices reject the entire fill plan. Returns `None`
/// when the input is not a JSON object or any field fails validation. Every argument's
/// verdict goes through `webmcp_entry_accept`.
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
            .map(|(_, controls)| controls.as_slice());
        let element = group.and_then(|group| parameter_element(doc, group).map(|el| (group, el)));
        let known = element.is_some();
        let (fills, value_ok) = match element {
            Some((group, element)) => entry_fills(doc, group, element, value),
            None => (Vec::new(), false),
        };
        if !webmcp_entry_accept(known, value_ok) {
            return None;
        }
        plan.extend(fills);
    }
    Some(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Independent statement of the boolean rule: integral i32 numbers (0 is false), the
    /// strings "true" and "1" (true), "false" and "0" (false) in any case, nothing else.
    fn spec_boolean(value: &Value) -> Option<bool> {
        match value {
            Value::Bool(value) => Some(*value),
            Value::Number(number) => {
                let as_f64 = number.as_f64()?;
                let integral = as_f64.fract() == 0.0
                    && as_f64 >= f64::from(i32::MIN)
                    && as_f64 <= f64::from(i32::MAX);
                integral.then_some(as_f64 != 0.0)
            }
            Value::String(text) => match text.to_ascii_lowercase().as_str() {
                "true" | "1" => Some(true),
                "false" | "0" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    #[test]
    fn boolean_coercion_matches_spec_over_json_domain() {
        let texts = [
            "true",
            "false",
            "null",
            "0",
            "1",
            "-1",
            "2",
            "0.0",
            "1.5",
            "-0.5",
            "2147483647",
            "2147483648",
            "-2147483649",
            "[]",
            "[true]",
            "{}",
            "{\"a\":1}",
            "\"true\"",
            "\"TRUE\"",
            "\"True\"",
            "\"1\"",
            "\"0\"",
            "\"False\"",
            "\"FALSE\"",
            "\"yes\"",
            "\"\"",
            "\" 1\"",
            "\"tru\"",
        ];
        for text in texts {
            let value: Value = serde_json::from_str(text).unwrap();
            assert_eq!(boolean(&value), spec_boolean(&value), "{text}");
        }
    }

    #[test]
    fn choices_accept_exactly_when_their_scalars_are_distinct() {
        // Scalars stringify to a, b, 1, 1, true, true: `1` vs "1" and `true` vs "true" collide.
        let alphabet = [
            json!("a"),
            json!("b"),
            json!(1),
            json!("1"),
            json!(true),
            json!("true"),
        ];
        let mut checked = 0usize;
        for len in 0..=3u32 {
            for index in 0..alphabet.len().pow(len) {
                let mut rest = index;
                let items: Vec<Value> = (0..len)
                    .map(|_| {
                        let item = alphabet[rest % alphabet.len()].clone();
                        rest /= alphabet.len();
                        item
                    })
                    .collect();
                let scalars: Vec<String> = items
                    .iter()
                    .map(|item| match item {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    })
                    .collect();
                let mut seen = HashSet::new();
                let distinct = scalars.iter().all(|scalar| seen.insert(scalar.clone()));
                let listed = values(&Value::Array(items)).expect("a list of scalars");
                assert_eq!(listed, scalars);
                // Every value is offered, so only repetition can refuse the choice.
                assert_eq!(
                    choice_accepted(true, &listed, &listed),
                    distinct,
                    "{scalars:?}"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 1 + 6 + 36 + 216);
        assert!(values(&json!("a")).is_none(), "a non-list is rejected");
        assert!(
            values(&json!([null])).is_none(),
            "a non-scalar item is rejected"
        );
    }
}
