// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Constraint validation for WebMCP calls: where `required` takes effect, which controls are
//! suffering from being missing, and the observations the kernels judge. The planner reads a
//! parameter's observations from the document after the planned update, and submission counts
//! the missing controls of the form as it stands after the call's events.

use crate::dom::{Document, Element};
use crate::html_extract::algebra::{webmcp_required_applies, webmcp_submit_allowed};

use super::forms::{
    chosen_options, input_type, is_disabled, is_file_input, is_tag, kind_code, option_value,
    placeholder_option, sanitize_text, subtree, text_content, InputType,
};

/// Shape codes of `webmcp_value_missing` (`MoliSpec.WebMCP.Shape.code`).
pub(crate) const TEXT: u8 = 0;
pub(crate) const FLAG: u8 = 1;
pub(crate) const SELECT: u8 = 2;
pub(crate) const RADIO: u8 = 3;
pub(crate) const MULTI: u8 = 4;
pub(crate) const CHECKBOXES: u8 = 5;

/// Whether `required` takes effect on a control that is a parameter (`webmcp_required_applies`).
fn required_applies(element: &Element) -> bool {
    webmcp_required_applies(kind_code(element))
}

/// A control that carries `required`, on which that attribute takes effect as a parameter.
fn is_required_control(doc: &Document, control: usize) -> bool {
    doc.elements
        .get(control)
        .is_some_and(|el| el.attr("required").is_some() && required_applies(el))
}

/// Whether a parameter is required: `required` takes effect on one of its controls.
pub(crate) fn parameter_required(doc: &Document, controls: &[usize]) -> bool {
    controls
        .iter()
        .any(|control| is_required_control(doc, *control))
}

/// The observations of one parameter after the planned update, as `webmcp_value_missing` takes
/// them.
pub(crate) struct Observation {
    pub shape: u8,
    pub empty: bool,
    pub checked: bool,
    pub placeholder: bool,
    pub unmet: u64,
}

fn shape_of(element: &Element, controls: &[usize]) -> u8 {
    if is_tag(element, "select") {
        if element.attr("multiple").is_some() {
            MULTI
        } else {
            SELECT
        }
    } else if is_tag(element, "input") {
        match input_type(element) {
            InputType::Checkbox if controls.len() == 1 => FLAG,
            InputType::Checkbox => CHECKBOXES,
            InputType::Radio => RADIO,
            _ => TEXT,
        }
    } else {
        TEXT
    }
}

/// The observations of the parameter whose controls are `controls` and whose shape element is
/// `element`, read from `doc`.
pub(crate) fn observe(doc: &Document, controls: &[usize], element: &Element) -> Observation {
    let first = controls[0];
    let shape = shape_of(element, controls);
    let mut observation = Observation {
        shape,
        empty: false,
        checked: false,
        placeholder: false,
        unmet: 0,
    };
    match shape {
        TEXT => observation.empty = current_value(doc, first).is_empty(),
        FLAG => observation.checked = is_checked(doc, first),
        SELECT => {
            observation.placeholder = select_placeholder(doc, first);
            observation.empty = chosen_value(doc, first).is_empty();
        }
        RADIO => observation.checked = controls.iter().any(|c| is_checked(doc, *c)),
        MULTI => observation.empty = chosen_options(doc, first).is_empty(),
        _ => {
            observation.unmet = controls
                .iter()
                .filter(|c| is_required_control(doc, **c) && !is_checked(doc, **c))
                .count() as u64;
        }
    }
    observation
}

/// The number of enabled controls in `form` on which `required` takes effect that are suffering
/// from being missing (`#suffering-from-being-missing`). A file input is always missing, since
/// the page never holds a selected file.
pub(crate) fn missing_required_controls(doc: &Document, form: usize) -> u64 {
    subtree(doc, form)
        .into_iter()
        .filter(|control| suffering_from_being_missing(doc, form, *control))
        .count() as u64
}

fn suffering_from_being_missing(doc: &Document, form: usize, control: usize) -> bool {
    let Some(element) = doc.elements.get(control) else {
        return false;
    };
    let is_control =
        is_tag(element, "select") || is_tag(element, "textarea") || is_tag(element, "input");
    if !is_control || element.attr("required").is_none() || is_disabled(doc, control) {
        return false;
    }
    // A readonly text-like input or textarea is barred from constraint validation, so `required`
    // never makes it missing (readonly applies to the kinds 0 and 1 of `webmcp_control_eligible`).
    if element.attr("readonly").is_some() && kind_code(element) <= 1 {
        return false;
    }
    if is_file_input(element) {
        return true;
    }
    if !required_applies(element) {
        return false;
    }
    if is_tag(element, "select") {
        if element.attr("multiple").is_some() {
            chosen_options(doc, control).is_empty()
        } else {
            select_placeholder(doc, control) && chosen_value(doc, control).is_empty()
        }
    } else if is_tag(element, "input") && input_type(element) == InputType::Checkbox {
        !is_checked(doc, control)
    } else if is_tag(element, "input") && input_type(element) == InputType::Radio {
        !radio_group_checked(doc, form, control)
    } else {
        current_value(doc, control).is_empty()
    }
}

/// Whether some radio button in the group of `control` (same name, in `form`) is checked. A
/// radio without a name is a group of its own.
fn radio_group_checked(doc: &Document, form: usize, control: usize) -> bool {
    let Some(name) = doc.elements.get(control).and_then(|el| el.attr("name")) else {
        return is_checked(doc, control);
    };
    subtree(doc, form).into_iter().any(|member| {
        doc.elements.get(member).is_some_and(|other| {
            is_tag(other, "input")
                && input_type(other) == InputType::Radio
                && other.attr("name") == Some(name)
        }) && is_checked(doc, member)
    })
}

/// Submission is allowed when the form has `novalidate` or no control is missing
/// (`webmcp_submit_allowed`).
pub(crate) fn submission_allowed(doc: &Document, form: usize) -> bool {
    let no_validate = doc
        .elements
        .get(form)
        .is_some_and(|el| el.attr("novalidate").is_some());
    webmcp_submit_allowed(no_validate, missing_required_controls(doc, form))
}

/// The value a control holds: its `value` attribute, or for a textarea its text. An input's
/// value is the sanitized one, as a browser holds it.
pub(crate) fn current_value(doc: &Document, idx: usize) -> String {
    let Some(element) = doc.elements.get(idx) else {
        return String::new();
    };
    match element.attr("value") {
        Some(value) if is_tag(element, "input") => sanitize_text(element, value),
        Some(value) => value.to_owned(),
        None if is_tag(element, "textarea") => text_content(doc, idx),
        None => String::new(),
    }
}

fn is_checked(doc: &Document, idx: usize) -> bool {
    doc.elements
        .get(idx)
        .is_some_and(|el| el.attr("checked").is_some())
}

/// The value of a single select's chosen option ("" when there is none).
fn chosen_value(doc: &Document, select: usize) -> String {
    chosen_options(doc, select)
        .first()
        .map(|option| option_value(doc, *option))
        .unwrap_or_default()
}

/// A single select with a placeholder label option and display size 1 (`required` makes the
/// placeholder count as missing).
fn select_placeholder(doc: &Document, select: usize) -> bool {
    let Some(element) = doc.elements.get(select) else {
        return false;
    };
    let display_size_one = element
        .attr("size")
        .and_then(|size| size.trim().parse::<u32>().ok())
        .filter(|size| *size > 0)
        .unwrap_or(1)
        == 1;
    element.attr("required").is_some()
        && element.attr("multiple").is_none()
        && display_size_one
        && placeholder_option(doc, select).is_some()
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;
    use crate::headless::build_dom_tree;
    use crate::webmcp::{declarative_tools, plan_tool_call};

    /// A page with one GET tool `f` whose form has the given attributes and controls.
    fn page(form_attributes: &str, controls: &str) -> String {
        format!(
            r#"<html><body><form toolname="f" action="/f" {form_attributes}>{controls}</form></body></html>"#
        )
    }

    fn plan(page: &str, input: &str) -> Result<Value, String> {
        plan_tool_call(&build_dom_tree(page, "https://shop.test/"), "f", input)
    }

    fn schema(page: &str) -> Value {
        declarative_tools(&build_dom_tree(page, "https://shop.test/"))[0]
            .input_schema
            .clone()
    }

    #[test]
    fn a_required_lone_checkbox_must_be_checked() {
        let form = page(
            "",
            r#"<input type="checkbox" name="agree" value="yes" required>"#,
        );
        let error = plan(&form, r#"{"agree":false}"#).unwrap_err();
        assert!(error.contains("missing required \"agree\""), "{error}");
        let accepted = plan(&form, r#"{"agree":true}"#).unwrap();
        assert_eq!(
            accepted["submission_url"],
            json!("https://shop.test/f?agree=yes")
        );
    }

    #[test]
    fn a_required_member_of_a_checkbox_group_must_be_checked() {
        let form = page(
            "",
            r#"<input type="checkbox" name="g" value="a">
               <input type="checkbox" name="g" value="b" required>"#,
        );
        let error = plan(&form, r#"{"g":["a"]}"#).unwrap_err();
        assert!(error.contains("missing required \"g\""), "{error}");
        assert!(plan(&form, r#"{"g":[]}"#).is_err());
        let accepted = plan(&form, r#"{"g":["a","b"]}"#).unwrap();
        assert_eq!(
            accepted["submission_url"],
            json!("https://shop.test/f?g=a&g=b")
        );
    }

    #[test]
    fn disabled_options_are_neither_offered_nor_submitted() {
        let form = page(
            "",
            r#"<select name="s"><option value="a">A</option><option value="b" disabled>B</option></select>
               <select name="t"><optgroup label="x" disabled><option value="c">C</option></optgroup>
               <option value="d">D</option></select>
               <select name="u"><option value="x" disabled>X</option><option value="y">Y</option></select>"#,
        );
        assert!(plan(&form, r#"{"s":"b"}"#).is_err());
        assert!(plan(&form, r#"{"t":"c"}"#).is_err());
        let accepted = plan(&form, r#"{"t":"d"}"#).unwrap();
        assert_eq!(
            accepted["submission_url"],
            json!("https://shop.test/f?s=a&t=d&u=y")
        );
        let properties = schema(&form)["properties"].clone();
        assert_eq!(properties["s"]["enum"], json!(["a"]));
        assert_eq!(properties["t"]["enum"], json!(["d"]));
        assert_eq!(properties["u"]["enum"], json!(["y"]));
    }

    #[test]
    fn controls_in_a_disabled_fieldset_are_not_parameters_or_entries() {
        let form = page(
            "",
            r#"<input name="a">
               <fieldset disabled><input name="x" value="hidden"></fieldset>
               <fieldset disabled><legend><input name="y" value="ok"></legend></fieldset>"#,
        );
        let properties = schema(&form)["properties"].clone();
        assert!(properties.get("x").is_none(), "{properties}");
        assert!(properties.get("y").is_some(), "{properties}");
        assert!(plan(&form, r#"{"x":"v"}"#).is_err());
        let accepted = plan(&form, r#"{"a":"1"}"#).unwrap();
        assert_eq!(
            accepted["submission_url"],
            json!("https://shop.test/f?a=1&y=ok")
        );
    }

    #[test]
    fn required_does_not_apply_to_hidden_range_or_color() {
        let form = page(
            "",
            r#"<input type="range" name="r" required>
               <input type="color" name="c" required>
               <input type="hidden" name="h" value="k" required toolparamdescription="Hidden">"#,
        );
        assert_eq!(schema(&form)["required"], json!([]));
        assert!(plan(&form, "{}").is_ok());
    }

    #[test]
    fn readonly_applies_only_to_text_like_controls_and_textareas() {
        let form = page(
            "",
            r#"<input type="checkbox" name="ro" value="yes" readonly>
               <input name="t" readonly value="x">
               <textarea name="n" readonly></textarea>"#,
        );
        let properties = schema(&form)["properties"].clone();
        assert!(properties.get("ro").is_some(), "{properties}");
        assert!(properties.get("t").is_none(), "{properties}");
        assert!(properties.get("n").is_none(), "{properties}");
        let accepted = plan(&form, r#"{"ro":true}"#).unwrap();
        assert_eq!(
            accepted["submission_url"],
            json!("https://shop.test/f?ro=yes&t=x&n=")
        );
        assert!(plan(&form, r#"{"t":"new"}"#).is_err());
    }

    #[test]
    fn text_values_are_sanitized_before_they_are_judged_and_submitted() {
        let form = page(
            "",
            r#"<input name="q" required><input type="email" name="e">"#,
        );
        let accepted = plan(&form, r#"{"q":"a\nb","e":" a@b.test "}"#).unwrap();
        assert_eq!(
            accepted["submission_url"],
            json!("https://shop.test/f?q=ab&e=a%40b.test")
        );
        let error = plan(&form, r#"{"q":"\n\r"}"#).unwrap_err();
        assert!(error.contains("missing required \"q\""), "{error}");
    }

    #[test]
    fn an_empty_radio_value_and_a_non_placeholder_empty_option_are_accepted() {
        let form = page(
            "",
            r#"<input type="radio" name="r" value="" required>
               <input type="radio" name="r" value="x">
               <select name="s" required><option value="a">A</option><option value="">Empty</option></select>
               <select name="p" required><option value="">Pick one</option><option value="a">A</option></select>"#,
        );
        assert!(plan(&form, r#"{"r":"","s":"","p":"a"}"#).is_ok());
        // Choosing the placeholder leaves the required select missing.
        let error = plan(&form, r#"{"r":"","s":"a","p":""}"#).unwrap_err();
        assert!(error.contains("missing required \"p\""), "{error}");
    }

    #[test]
    fn a_form_with_a_missing_required_control_is_not_submitted() {
        let controls = r#"<input name="q">
               <input name="d" required><input name="d" required>"#;
        let error = plan(&page("", controls), r#"{"q":"z"}"#).unwrap_err();
        assert!(error.contains("not submitted"), "{error}");
        assert!(plan(&page("novalidate", controls), r#"{"q":"z"}"#).is_ok());
        let file = page(
            "",
            r#"<input name="q"><input type="file" name="upload" required>"#,
        );
        assert!(plan(&file, r#"{"q":"z"}"#).is_err());
    }

    #[test]
    fn an_unsupported_input_does_not_hide_a_parameter_sharing_its_name() {
        let form = page(
            "",
            r#"<input name="q" required><input type="submit" name="q" value="Go">"#,
        );
        assert!(schema(&form)["properties"].get("q").is_some());
        let accepted = plan(&form, r#"{"q":"z"}"#).unwrap();
        assert_eq!(accepted["submission_url"], json!("https://shop.test/f?q=z"));
    }

    fn form_index(doc: &Document) -> usize {
        let root = doc.document_element.expect("a document element");
        subtree(doc, root)
            .into_iter()
            .find(|idx| is_tag(&doc.elements[*idx], "form"))
            .expect("a form")
    }

    #[test]
    fn readonly_text_and_textarea_are_barred_from_constraint_validation() {
        let doc = build_dom_tree(
            &page(
                "",
                r#"<input name="q"><input name="d" readonly required>
                   <textarea name="t" readonly required></textarea>
                   <select name="u" readonly required><option value="">Pick</option><option value="a">A</option></select>"#,
            ),
            "https://shop.test/",
        );
        // Only the select is missing: readonly does not apply to it, so `required` still does.
        assert_eq!(missing_required_controls(&doc, form_index(&doc)), 1);
    }

    #[test]
    fn readonly_required_controls_do_not_block_a_plan() {
        let form = page(
            "",
            r#"<input name="q"><input name="d" readonly required>
               <textarea name="t" readonly required></textarea>"#,
        );
        let accepted = plan(&form, r#"{"q":"z"}"#).unwrap();
        assert_eq!(
            accepted["submission_url"],
            json!("https://shop.test/f?q=z&d=&t=")
        );
    }

    #[test]
    fn an_untouched_input_is_judged_and_submitted_sanitized() {
        // The value attribute holds a newline; the browser's held value is sanitized to "".
        let doc = build_dom_tree(
            &page(
                "",
                r#"<input name="q"><input name="d" required value="&#10;"><input name="d" required>"#,
            ),
            "https://shop.test/",
        );
        assert_eq!(missing_required_controls(&doc, form_index(&doc)), 2);
        let untouched = build_dom_tree(
            &page("", r#"<input name="q"><input name="d" value="&#10;a">"#),
            "https://shop.test/",
        );
        let plan = plan_tool_call(&untouched, "f", r#"{"q":"z"}"#).unwrap();
        assert_eq!(plan["submission_url"], json!("https://shop.test/f?q=z&d=a"));
    }
}
