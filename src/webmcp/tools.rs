//! Declarative WebMCP tools: a `<form toolname="…" tooldescription="…">` exposes the form
//! as a tool whose input schema is generated from its controls. [`declarative_tools`]
//! discovers them on a parsed page; [`plan_tool_call`] validates an invocation against the
//! form and returns the control updates plus, for a GET form, the submission URL. The live
//! execution path (`execute.rs`) applies the same [`PlannedCall`] to a page and submits it.

use serde_json::{json, Value};

use crate::dom::Document;
use crate::html_extract::algebra::{webmcp_required_met, webmcp_value_missing};

use super::forms::{is_tag, subtree};
use super::schema::parameter_element;
use super::submit::{apply_fill, form_entries, submission_url};
use super::validity::{observe, parameter_required, submission_allowed};
use super::{input_schema, is_valid_tool_name, labels_for, parameter_controls, prepare_fill, Fill};

/// One declarative tool found on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct DeclarativeTool {
    pub name: String,
    pub description: String,
    /// Input schema (a JSON Schema object) generated from the form's controls.
    pub input_schema: Value,
    /// The form, as an index into `Document::elements`.
    pub form: usize,
}

/// A validated invocation of a declarative tool: the form it targets, its method and resolved
/// action, and the control updates in order. Nothing has been applied when this is returned.
#[derive(Debug)]
pub(crate) struct PlannedCall {
    pub tool: String,
    pub form: usize,
    /// `GET`, `POST` or `DIALOG`.
    pub method: String,
    pub action: String,
    pub fills: Vec<Fill>,
}

/// HTML `pattern` attributes are anchored whole-value matches; one this regex engine
/// cannot compile is left out of the schema rather than reported wrongly.
fn pattern_is_usable(pattern: &str) -> bool {
    regex::Regex::new(&format!("^(?:{pattern})$")).is_ok()
}

/// Every `<form>` with a valid `toolname`, in document order. A name that fails
/// [`is_valid_tool_name`] or repeats an earlier tool's name is skipped.
pub fn declarative_tools(doc: &Document) -> Vec<DeclarativeTool> {
    let Some(root) = doc.document_element else {
        return Vec::new();
    };
    let mut tools: Vec<DeclarativeTool> = Vec::new();
    for idx in subtree(doc, root) {
        let Some(form) = doc.elements.get(idx) else {
            continue;
        };
        if !is_tag(form, "form") {
            continue;
        }
        let Some(name) = form.attr("toolname").map(str::trim) else {
            continue;
        };
        if !is_valid_tool_name(name) || tools.iter().any(|tool| tool.name == name) {
            continue;
        }
        let schema = input_schema(
            doc,
            parameter_controls(doc, idx),
            |control| labels_for(doc, control),
            pattern_is_usable,
        );
        let Ok(input_schema) = serde_json::from_str(&schema) else {
            continue;
        };
        tools.push(DeclarativeTool {
            name: name.to_string(),
            description: form
                .attr("tooldescription")
                .map(str::trim)
                .unwrap_or_default()
                .to_string(),
            input_schema,
            form: idx,
        });
    }
    tools
}

/// Validate `input` against the named tool's form: the tool must exist, the input must
/// satisfy the form's controls, and every required parameter must be present.
pub(crate) fn prepare_call(doc: &Document, tool: &str, input: &str) -> Result<PlannedCall, String> {
    let found = declarative_tools(doc)
        .into_iter()
        .find(|candidate| candidate.name == tool)
        .ok_or_else(|| format!("no declarative tool named {tool:?} on this page"))?;
    let parameters = parameter_controls(doc, found.form);
    let fills = prepare_fill(doc, &parameters, input)
        .ok_or_else(|| format!("input does not satisfy the {tool:?} form"))?;
    // A browser blocks submission while a required control is missing, so a call that leaves a
    // required parameter out, or leaves it missing after the update, is refused here. The
    // observations are read from the planned state, on a scratch copy.
    let mut planned = doc.clone();
    for fill in &fills {
        apply_fill(&mut planned, fill);
    }
    let given: Value = serde_json::from_str(input).unwrap_or(Value::Null);
    for (name, controls) in &parameters {
        // A group whose shape no parameter takes is not a parameter; submission judges it.
        let Some(element) = parameter_element(&planned, controls) else {
            continue;
        };
        if !parameter_required(doc, controls) {
            continue;
        }
        let present = given.get(name).is_some();
        let missing = present && {
            let o = observe(&planned, controls, element);
            webmcp_value_missing(o.shape, o.empty, o.checked, o.placeholder, o.unmet)
        };
        if !webmcp_required_met(true, present, missing) {
            return Err(format!("input to {tool:?} is missing required {name:?}"));
        }
    }
    let form = &doc.elements[found.form];
    let method = form
        .attr("method")
        .map(str::to_ascii_uppercase)
        .filter(|method| method == "POST" || method == "DIALOG")
        .unwrap_or_else(|| "GET".to_string());
    let action = crate::html_extract::resolve(&doc.base_uri, form.attr("action").unwrap_or(""));
    Ok(PlannedCall {
        tool: found.name,
        form: found.form,
        method,
        action,
        fills,
    })
}

/// Validate `input` (a JSON object) against the named tool's form. On success returns
/// `{"tool", "method", "action", "fills": [...], "submission_url"?}`: the control updates
/// in order, and for a `GET` form the URL the browser would navigate to. Nothing is
/// submitted. An unknown tool or an input the form rejects is an error.
pub fn plan_tool_call(doc: &Document, tool: &str, input: &str) -> Result<Value, String> {
    let call = prepare_call(doc, tool, input)?;
    let fills: Vec<Value> = call.fills.iter().map(|fill| fill_json(doc, fill)).collect();
    let mut result = json!({
        "tool": call.tool,
        "method": call.method,
        "action": call.action,
        "fills": fills,
    });
    if call.method == "GET" {
        // The URL is built from the form as it would be after the updates, read off a scratch
        // copy so the caller's document is not touched.
        let mut scratch = doc.clone();
        for fill in &call.fills {
            apply_fill(&mut scratch, fill);
        }
        if !submission_allowed(&scratch, call.form) {
            return Err(format!(
                "{tool:?} form is not submitted: a required control is missing"
            ));
        }
        let entries = form_entries(&scratch, call.form);
        result["submission_url"] = json!(submission_url(&call.action, &entries));
    }
    Ok(result)
}

/// The JSON form of one control update, naming the control by its `name` attribute.
fn fill_json(doc: &Document, fill: &Fill) -> Value {
    let control_name = |handle: usize| {
        doc.elements
            .get(handle)
            .and_then(|element| element.attr("name"))
            .unwrap_or_default()
            .to_string()
    };
    match fill {
        Fill::Value(handle, value) => json!({"control": control_name(*handle), "value": value}),
        Fill::Checked(handle, checked) => {
            json!({"control": control_name(*handle), "checked": checked})
        }
        Fill::Select(handle, values) => {
            json!({"control": control_name(*handle), "selected": values})
        }
        Fill::Checkable {
            handle,
            selected,
            radio,
        } => {
            let value = doc
                .elements
                .get(*handle)
                .and_then(|e| e.attr("value"))
                .unwrap_or("on")
                .to_string();
            let checked = selected.contains(&value);
            json!({"control": control_name(*handle), "value": value, "checked": checked, "radio": radio})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::build_dom_tree;

    const PAGE: &str = r#"<html><body>
        <form toolname="search_products" tooldescription="Search the catalogue" action="/search">
          <label for="q">Search term</label>
          <input id="q" name="q" required>
          <select name="sort"><option value="price">Price</option><option value="new">Newest</option></select>
          <input type="checkbox" name="in_stock" value="yes">
        </form>
        <form toolname="bad name!"><input name="x"></form>
        <form><input name="untooled"></form>
        <form toolname="subscribe" method="post" action="https://shop.test/sub"><input name="email" type="email"></form>
      </body></html>"#;

    fn doc() -> Document {
        build_dom_tree(PAGE, "https://shop.test/catalogue/")
    }

    #[test]
    fn discovers_named_forms_only() {
        let tools = declarative_tools(&doc());
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["search_products", "subscribe"]);
        assert_eq!(tools[0].description, "Search the catalogue");
        assert_eq!(tools[0].input_schema["required"], json!(["q"]));
        assert_eq!(
            tools[0].input_schema["properties"]["sort"]["enum"],
            json!(["price", "new"])
        );
    }

    #[test]
    fn get_form_plan_yields_the_submission_url() {
        let plan = plan_tool_call(
            &doc(),
            "search_products",
            r#"{"q":"red kettle","sort":"new","in_stock":true}"#,
        )
        .unwrap();
        assert_eq!(plan["method"], json!("GET"));
        assert_eq!(
            plan["submission_url"],
            json!("https://shop.test/search?q=red+kettle&sort=new&in_stock=yes")
        );
        let defaults = plan_tool_call(&doc(), "search_products", r#"{"q":"tea"}"#).unwrap();
        assert_eq!(
            defaults["submission_url"],
            json!("https://shop.test/search?q=tea&sort=price")
        );
    }

    #[test]
    fn submission_url_carries_untouched_defaults() {
        let page = r#"<form toolname="find" action="/f">
            <input name="q" required><input type="hidden" name="lang" value="en">
            <select name="sort"><option>relevance</option><option selected>date</option></select>
            <input type="checkbox" name="safe" checked><input type="submit" name="go" value="Go">
            <input name="off" value="x" disabled><textarea name="note">hi there</textarea>
          </form>"#;
        let doc = build_dom_tree(page, "https://shop.test/");
        let plan = plan_tool_call(&doc, "find", r#"{"q":"k"}"#).unwrap();
        assert_eq!(
            plan["submission_url"],
            json!("https://shop.test/f?q=k&lang=en&sort=date&safe=on&note=hi+there")
        );
    }

    #[test]
    fn missing_required_parameters_are_refused() {
        let doc = doc();
        let error = plan_tool_call(&doc, "search_products", r#"{"sort":"new"}"#).unwrap_err();
        assert!(error.contains("missing required \"q\""), "{error}");
        assert!(plan_tool_call(&doc, "search_products", r#"{"q":""}"#).is_err());
    }

    #[test]
    fn invalid_input_and_unknown_tools_are_refused() {
        let doc = doc();
        assert!(plan_tool_call(&doc, "search_products", r#"{"sort":"cheapest"}"#).is_err());
        assert!(plan_tool_call(&doc, "search_products", r#"{"nope":1}"#).is_err());
        assert!(plan_tool_call(&doc, "missing", "{}").is_err());
        let post = plan_tool_call(&doc, "subscribe", r#"{"email":"a@b.test"}"#).unwrap();
        assert_eq!(post["method"], json!("POST"));
        assert!(post.get("submission_url").is_none());
    }
}
