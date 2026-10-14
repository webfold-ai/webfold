// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! WebMCP algorithms over webfold's native DOM: form-control discovery, input-schema
//! generation, fill-plan validation (`prepare_fill`), navigation-result extraction,
//! tool-name validation, and declarative tool discovery (`declarative_tools`,
//! `plan_tool_call`). The MCP server exposes them as `webmcp_tools` and `webmcp_plan`;
//! the CLI as `webfold webmcp`.
//!
//! The browser owns label ownership, HTML pattern validation, invocation lifetimes and
//! applying updates. Callers supply the label and pattern hooks where those are needed.
//! Controls are addressed by their index into `Document::elements`.

mod execute;
mod forms;
mod imperative;
mod number;
mod plan;
mod result;
mod schema;
mod submit;
mod tools;
mod validity;

pub use execute::{invoke_declarative, invoke_tool};
pub use forms::labels_for;
pub use imperative::{
    invoke_imperative, list_imperative, run_registering_scripts, ImperativeRegistry, ImperativeTool,
};
pub use plan::{prepare_fill, Fill};
pub use result::navigation_result;
pub use schema::{input_schema, parameter_controls, ParameterControls};
pub use tools::{declarative_tools, plan_tool_call, DeclarativeTool};

/// Chromium's shared name restriction for imperative and declarative tools:
/// 1 to 128 bytes of ASCII letters, digits, `_`, `-` and `.`.
pub fn is_valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::build_dom_tree;
    use serde_json::{json, Value};

    const FORM: &str = r#"<html><body><form id="f">
        <label for="q">Search term</label>
        <input id="q" name="query" type="text" pattern="[a-z]+" required>
        <input type="number" name="qty" min="0" max="10" step="2">
        <select name="color">
          <option value="r">Red</option>
          <option value="g">Green</option>
        </select>
        <input type="checkbox" id="agree" name="agree">
        <label for="agree">I agree</label>
        <label><input type="checkbox" name="tags" value="a"> Alpha</label>
        <label><input type="checkbox" name="tags" value="b"> Beta</label>
        <input name="locked" value="x" disabled>
      </form></body></html>"#;

    const DATE_FORM: &str = r#"<form><input type="date" name="when"></form>"#;

    fn parse(html: &str) -> crate::dom::Document {
        build_dom_tree(html, "http://test/")
    }

    // `Document::get_elements_by_tag_name` searches below the root and never matches it,
    // so the form fixtures are searched from the document element itself.
    fn root(doc: &crate::dom::Document) -> usize {
        doc.document_element.expect("document element")
    }

    fn schema_for(html: &str) -> Value {
        let doc = parse(html);
        let params = parameter_controls(&doc, root(&doc));
        let schema = input_schema(&doc, params, |control| labels_for(&doc, control), |_| true);
        serde_json::from_str(&schema).expect("schema is JSON")
    }

    fn plan_for(html: &str, input: &str) -> Option<Vec<Fill>> {
        let doc = parse(html);
        let params = parameter_controls(&doc, root(&doc));
        prepare_fill(&doc, &params, input)
    }

    #[test]
    fn schema_covers_text_number_select_and_checkbox_controls() {
        let schema = schema_for(FORM);
        assert_eq!(schema["type"], json!("object"));
        assert_eq!(schema["required"], json!(["query"]));

        let props = &schema["properties"];
        assert_eq!(
            props["query"],
            json!({
                "type": "string",
                "pattern": "[a-z]+",
                "description": "Search term"
            })
        );
        assert_eq!(
            props["qty"],
            json!({
                "type": "number",
                "minimum": 0.0,
                "maximum": 10.0,
                "multipleOf": 2.0
            })
        );
        assert_eq!(
            props["color"],
            json!({
                "type": "string",
                "anyOf": [
                    {"type": "string", "const": "r", "title": "Red"},
                    {"type": "string", "const": "g", "title": "Green"}
                ],
                "enum": ["r", "g"]
            })
        );
        assert_eq!(
            props["agree"],
            json!({"type": "boolean", "description": "I agree"})
        );
        assert_eq!(props["tags"]["type"], json!("array"));
        assert_eq!(props["tags"]["uniqueItems"], json!(true));
        assert_eq!(props["tags"]["items"]["enum"], json!(["a", "b"]));
        assert_eq!(
            props["tags"]["items"]["anyOf"][1],
            json!({"type": "string", "const": "b", "title": "Beta"})
        );
        assert!(
            props.get("locked").is_none(),
            "disabled controls are omitted"
        );
    }

    #[test]
    fn prepare_fill_accepts_a_valid_plan_in_source_order() {
        let plan = plan_for(
            FORM,
            r#"{"query":"rust","qty":4,"color":"g","agree":true,"tags":["a"]}"#,
        )
        .expect("valid plan");
        // query, qty, color, agree, then one Checkable per member of the tags group.
        assert_eq!(plan.len(), 6);
        assert!(matches!(&plan[0], Fill::Value(_, v) if v == "rust"));
        assert!(matches!(&plan[1], Fill::Value(_, v) if v == "4"));
        assert!(matches!(&plan[2], Fill::Select(_, v) if v == &["g".to_string()]));
        assert!(matches!(&plan[3], Fill::Checked(_, true)));
        assert!(matches!(&plan[4], Fill::Checkable { radio: false, .. }));
    }

    #[test]
    fn prepare_fill_rejects_invalid_plans() {
        // Unknown parameter.
        assert!(plan_for(FORM, r#"{"nope":"x"}"#).is_none());
        // Option outside the select's choices.
        assert!(plan_for(FORM, r#"{"color":"blue"}"#).is_none());
        // Non-numeric value for a number input.
        assert!(plan_for(FORM, r#"{"qty":"abc"}"#).is_none());
        // Non-boolean value for a checkbox.
        assert!(plan_for(FORM, r#"{"agree":"maybe"}"#).is_none());
        // One invalid field rejects the whole plan, including valid fields before it.
        assert!(plan_for(FORM, r#"{"query":"rust","color":"blue"}"#).is_none());
        // Input that is not a JSON object.
        assert!(plan_for(FORM, r#"["query"]"#).is_none());
    }

    #[test]
    fn prepare_fill_checks_date_validity() {
        assert!(plan_for(DATE_FORM, r#"{"when":"2024-02-29"}"#).is_some());
        assert!(plan_for(DATE_FORM, r#"{"when":"2023-02-29"}"#).is_none());
        assert!(plan_for(DATE_FORM, r#"{"when":"2024-13-01"}"#).is_none());
    }

    #[test]
    fn tool_names_are_length_and_charset_limited() {
        assert!(is_valid_tool_name("search_products-v2.1"));
        assert!(is_valid_tool_name("a"));
        assert!(is_valid_tool_name(&"a".repeat(128)));

        assert!(!is_valid_tool_name(""));
        assert!(!is_valid_tool_name(&"a".repeat(129)));
        for bad in [
            "has space",
            "slash/path",
            "colon:name",
            "quote\"",
            "naïve",
            "emoji😀",
        ] {
            assert!(!is_valid_tool_name(bad), "{bad:?} should be rejected");
        }
    }
}
