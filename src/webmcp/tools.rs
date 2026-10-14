//! Declarative WebMCP tools: a `<form toolname="…" tooldescription="…">` exposes the form
//! as a tool whose input schema is generated from its controls. [`declarative_tools`]
//! discovers them on a parsed page; [`plan_tool_call`] validates an invocation against the
//! form and returns the control updates plus, for a GET form, the submission URL.

use serde_json::{json, Value};

use crate::dom::Document;

use super::forms::{is_tag, subtree};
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

/// Validate `input` (a JSON object) against the named tool's form. On success returns
/// `{"tool", "method", "action", "fills": [...], "submission_url"?}`: the control updates
/// in order, and for a `GET` form the URL the browser would navigate to. Nothing is
/// submitted. An unknown tool or an input the form rejects is an error.
pub fn plan_tool_call(doc: &Document, tool: &str, input: &str) -> Result<Value, String> {
    let found = declarative_tools(doc)
        .into_iter()
        .find(|candidate| candidate.name == tool)
        .ok_or_else(|| format!("no declarative tool named {tool:?} on this page"))?;
    let parameters = parameter_controls(doc, found.form);
    let plan = prepare_fill(doc, &parameters, input)
        .ok_or_else(|| format!("input does not satisfy the {tool:?} form"))?;
    let control_name = |handle: usize| {
        doc.elements
            .get(handle)
            .and_then(|element| element.attr("name"))
            .unwrap_or_default()
            .to_string()
    };
    let mut pairs: Vec<(String, String)> = Vec::new();
    let fills: Vec<Value> = plan
        .iter()
        .map(|fill| match fill {
            Fill::Value(handle, value) => {
                pairs.push((control_name(*handle), value.clone()));
                json!({"control": control_name(*handle), "value": value})
            }
            Fill::Checked(handle, checked) => {
                let element = doc.elements.get(*handle);
                if *checked {
                    let value = element.and_then(|e| e.attr("value")).unwrap_or("on");
                    pairs.push((control_name(*handle), value.to_string()));
                }
                json!({"control": control_name(*handle), "checked": checked})
            }
            Fill::Select(handle, values) => {
                for value in values {
                    pairs.push((control_name(*handle), value.clone()));
                }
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
                if checked {
                    pairs.push((control_name(*handle), value.clone()));
                }
                json!({"control": control_name(*handle), "value": value, "checked": checked, "radio": radio})
            }
        })
        .collect();
    let form = &doc.elements[found.form];
    let method = form
        .attr("method")
        .map(str::to_ascii_uppercase)
        .filter(|method| method == "POST" || method == "DIALOG")
        .unwrap_or_else(|| "GET".to_string());
    let action = crate::html_extract::resolve(&doc.base_uri, form.attr("action").unwrap_or(""));
    let mut result = json!({
        "tool": found.name,
        "method": method,
        "action": action,
        "fills": fills,
    });
    if method == "GET" {
        let query = pairs
            .iter()
            .map(|(name, value)| format!("{}={}", form_encode(name), form_encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        let base = action.split('#').next().unwrap_or(&action);
        let base = base.split('?').next().unwrap_or(base);
        result["submission_url"] = json!(format!("{base}?{query}"));
    }
    Ok(result)
}

/// `application/x-www-form-urlencoded` encoding of one name or value.
fn form_encode(text: &str) -> String {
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
