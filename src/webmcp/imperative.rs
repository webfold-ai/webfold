// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Imperative WebMCP tools: `navigator.modelContext.registerTool`, `unregisterTool` and
//! `provideContext` (the WebMCP explainer, github.com/webmachinelearning/webmcp), run by the
//! page's interpreter. The registry keeps each tool's `execute` as the source text of the
//! function the page wrote, because the interpreter's closures do not outlive the call that
//! made them; invoking a tool evaluates that source again and calls it.

use serde_json::{json, Value};

use crate::engine::Engine;

use super::is_valid_tool_name;

/// One tool a page registered. `execute` is a JavaScript function expression.
#[derive(Debug, Clone, PartialEq)]
pub struct ImperativeTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub execute: String,
}

/// The tools a page has registered, in registration order. Names are unique.
#[derive(Debug, Default)]
pub struct ImperativeRegistry {
    tools: Vec<ImperativeTool>,
}

impl ImperativeRegistry {
    /// Add `tool`. A name that is not a valid tool name, or is already registered, is refused.
    pub fn register(&mut self, tool: ImperativeTool) -> Result<(), String> {
        check_name(&tool.name)?;
        if self.get(&tool.name).is_some() {
            return Err(format!(
                "a tool named {:?} is already registered",
                tool.name
            ));
        }
        self.tools.push(tool);
        Ok(())
    }

    /// Remove the tool named `name`. An unknown name is refused.
    pub fn unregister(&mut self, name: &str) -> Result<(), String> {
        let before = self.tools.len();
        self.tools.retain(|tool| tool.name != name);
        if self.tools.len() == before {
            return Err(format!("no tool named {name:?} is registered"));
        }
        Ok(())
    }

    /// Replace the whole set with `tools`. Every name is checked before anything changes, so a
    /// refused list leaves the previous set in place.
    pub fn provide(&mut self, tools: Vec<ImperativeTool>) -> Result<(), String> {
        for (i, tool) in tools.iter().enumerate() {
            check_name(&tool.name)?;
            if tools[..i].iter().any(|earlier| earlier.name == tool.name) {
                return Err(format!("a tool named {:?} is listed twice", tool.name));
            }
        }
        self.tools = tools;
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&ImperativeTool> {
        self.tools.iter().find(|tool| tool.name == name)
    }

    pub fn tools(&self) -> &[ImperativeTool] {
        &self.tools
    }
}

fn check_name(name: &str) -> Result<(), String> {
    if is_valid_tool_name(name) {
        Ok(())
    } else {
        Err(format!("{name:?} is not a valid tool name"))
    }
}

/// The page's imperative tools as `{name, description, inputSchema}` objects.
pub fn list_imperative(engine: &Engine, page: u64) -> Vec<Value> {
    engine
        .model_context(page)
        .map(|registry| {
            registry
                .tools()
                .iter()
                .map(|tool| {
                    json!({
                        "name": tool.name,
                        "description": tool.description,
                        "inputSchema": tool.input_schema,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Call the named tool's `execute` with `input` in the page's interpreter. The promise it
/// returns is awaited and its value returned as JSON. A throw, or a rejected promise, comes back
/// as an error naming the error.
pub fn invoke_imperative(
    engine: &mut Engine,
    page: u64,
    name: &str,
    input: &Value,
) -> Result<Value, String> {
    let source = engine
        .model_context(page)
        .and_then(|registry| registry.get(name))
        .map(|tool| tool.execute.clone())
        .ok_or_else(|| format!("no imperative tool named {name:?} on this page"))?;
    crate::cdp::call_page_function(engine, page, &source, std::slice::from_ref(input))
}

/// Run each `<script>` of `html` that uses `navigator.modelContext` through the page's
/// interpreter, so the tools it registers exist. The other scripts run in the engine's
/// document runtime, which has no `navigator.modelContext`. Returns how many ran.
pub fn run_registering_scripts(
    engine: &mut Engine,
    page: u64,
    html: &str,
) -> Result<usize, String> {
    let mut ran = 0;
    for script in crate::engine::document_scripts(html) {
        if script.contains("navigator.modelContext") {
            crate::cdp::run_page_script(engine, page, &script)?;
            ran += 1;
        }
    }
    Ok(ran)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdp::call_page_function;
    use serde_json::json;

    fn page_with(html: &str) -> (Engine, u64) {
        let mut engine = Engine::new();
        let page = engine.new_page("https://shop.test/");
        engine
            .set_page_html(page, html, "https://shop.test/")
            .expect("page html");
        (engine, page)
    }

    /// Run `body` as the body of a page function, the way a page script runs in the interpreter.
    fn in_page(engine: &mut Engine, page: u64, body: &str) -> Result<Value, String> {
        call_page_function(engine, page, &format!("() => {{ {body} }}"), &[])
    }

    const REGISTER_ADD: &str = r#"navigator.modelContext.registerTool({
        name: "add",
        description: "Add two numbers",
        inputSchema: {type: "object", properties: {a: {type: "number"}, b: {type: "number"}}},
        execute: async (input) => input.a + input.b
    });"#;

    #[test]
    fn register_list_and_invoke_a_page_tool() {
        let (mut engine, page) = page_with("<html><body></body></html>");
        in_page(&mut engine, page, REGISTER_ADD).expect("register");

        let listed = list_imperative(&engine, page);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["name"], "add");
        assert_eq!(listed[0]["description"], "Add two numbers");
        assert_eq!(listed[0]["inputSchema"]["type"], "object");

        let sum =
            invoke_imperative(&mut engine, page, "add", &json!({"a": 2, "b": 3})).expect("invoke");
        assert_eq!(sum, json!(5));
    }

    #[test]
    fn a_duplicate_name_and_an_invalid_name_are_refused() {
        let (mut engine, page) = page_with("<html><body></body></html>");
        in_page(&mut engine, page, REGISTER_ADD).expect("register");

        let again = in_page(&mut engine, page, REGISTER_ADD).expect_err("duplicate");
        assert!(again.contains("already registered"), "{again}");
        let bad = in_page(
            &mut engine,
            page,
            r#"navigator.modelContext.registerTool({name: "has space", description: "x", execute: () => 1})"#,
        )
        .expect_err("invalid name");
        assert!(bad.contains("not a valid tool name"), "{bad}");
        assert_eq!(list_imperative(&engine, page).len(), 1);
    }

    #[test]
    fn unregister_removes_the_tool_and_unknown_names_are_refused() {
        let (mut engine, page) = page_with("<html><body></body></html>");
        in_page(&mut engine, page, REGISTER_ADD).expect("register");
        in_page(
            &mut engine,
            page,
            r#"navigator.modelContext.unregisterTool("add")"#,
        )
        .expect("unregister");

        assert!(list_imperative(&engine, page).is_empty());
        let gone = invoke_imperative(&mut engine, page, "add", &json!({})).expect_err("gone");
        assert!(gone.contains("no imperative tool named"), "{gone}");
        let unknown = in_page(
            &mut engine,
            page,
            r#"navigator.modelContext.unregisterTool("add")"#,
        )
        .expect_err("already gone");
        assert!(unknown.contains("no tool named"), "{unknown}");
    }

    #[test]
    fn provide_context_replaces_the_whole_set() {
        let (mut engine, page) = page_with("<html><body></body></html>");
        in_page(&mut engine, page, REGISTER_ADD).expect("register");
        in_page(
            &mut engine,
            page,
            r#"navigator.modelContext.provideContext({tools: [
                {name: "echo", description: "Echo", execute: (input) => input.text},
                {name: "shout", description: "Shout", execute: (input) => input.text + "!"}
            ]})"#,
        )
        .expect("provide");

        let names: Vec<String> = list_imperative(&engine, page)
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["echo", "shout"]);
        assert!(invoke_imperative(&mut engine, page, "add", &json!({})).is_err());
        assert_eq!(
            invoke_imperative(&mut engine, page, "shout", &json!({"text": "hi"})).unwrap(),
            json!("hi!")
        );
    }

    #[test]
    fn a_refused_provide_context_leaves_the_previous_set() {
        let (mut engine, page) = page_with("<html><body></body></html>");
        in_page(&mut engine, page, REGISTER_ADD).expect("register");
        let refused = in_page(
            &mut engine,
            page,
            r#"navigator.modelContext.provideContext({tools: [
                {name: "x", description: "x", execute: () => 1},
                {name: "x", description: "x", execute: () => 2}
            ]})"#,
        )
        .expect_err("duplicate in one list");
        assert!(refused.contains("listed twice"), "{refused}");
        assert_eq!(list_imperative(&engine, page)[0]["name"], "add");
    }

    #[test]
    fn an_execute_that_throws_surfaces_the_error() {
        let (mut engine, page) = page_with("<html><body></body></html>");
        in_page(
            &mut engine,
            page,
            r#"navigator.modelContext.registerTool({name: "boom", description: "Fails",
                execute: () => { throw new Error("kaboom") }})"#,
        )
        .expect("register");
        let error = invoke_imperative(&mut engine, page, "boom", &json!({})).expect_err("throws");
        assert!(error.contains("kaboom"), "{error}");
    }

    #[test]
    fn a_page_script_registers_its_tools_on_navigation_scripts_that_use_model_context() {
        let html = r#"<html><body><main id="out">idle</main>
            <script>document.title = "ready"</script>
            <script>navigator.modelContext.registerTool({name: "ping", description: "Ping",
                execute: () => "pong"})</script></body></html>"#;
        let (mut engine, page) = page_with(html);
        let ran = run_registering_scripts(&mut engine, page, html).expect("scripts");
        assert_eq!(
            ran, 1,
            "only the script that uses navigator.modelContext runs here"
        );
        assert_eq!(
            invoke_imperative(&mut engine, page, "ping", &json!({})).unwrap(),
            json!("pong")
        );
    }

    #[test]
    fn the_registry_refuses_a_name_registered_twice_and_keeps_order() {
        let mut registry = ImperativeRegistry::default();
        let tool = |name: &str| ImperativeTool {
            name: name.into(),
            description: String::new(),
            input_schema: json!({}),
            execute: "() => 1".into(),
        };
        registry.register(tool("b")).unwrap();
        registry.register(tool("a")).unwrap();
        assert!(registry.register(tool("a")).is_err());
        let order: Vec<&str> = registry.tools().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(order, ["b", "a"]);
    }
}
