use anyhow::{anyhow, Context, Result};
use atspi_perception::{Error as PerceptionError, Perception};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::Mutex;
use uinput_action::{Button, Keyboard, Pointer};

/// A tool's result on the happy path is arbitrary JSON. A recoverable failure — one an agent
/// can act on by re-observing and retrying, rather than one that means the server itself is
/// broken — carries a machine-checkable `code` plus a human `hint`, and is still reported as
/// an MCP tool result (`isError: true`) rather than a JSON-RPC transport error: the caller
/// asked a well-formed question and got a well-formed "not right now, try this" answer, not a
/// protocol fault.
enum ToolOutcome {
    Ok(Value),
    Error { code: &'static str, message: String, hint: &'static str },
}

impl ToolOutcome {
    fn from_perception_error(err: PerceptionError) -> Result<Self> {
        match err {
            PerceptionError::StaleRef { handle } => Ok(ToolOutcome::Error {
                code: "stale_ref",
                message: format!("{handle} no longer matches the element it was observed on"),
                hint: "re-observe via get_ui_tree or find_elements, then retry with the new handle",
            }),
            PerceptionError::UnknownRef(handle) => Ok(ToolOutcome::Error {
                code: "unknown_ref",
                message: format!("{handle} was never returned by an observation, or has expired"),
                hint: "call get_ui_tree or find_elements to obtain a valid handle",
            }),
            other => Err(other.into()),
        }
    }
}

pub struct Toolbox {
    perception: Perception,
    pointer: Mutex<Pointer>,
    keyboard: Mutex<Keyboard>,
}

impl Toolbox {
    pub async fn new() -> Result<Self> {
        let perception = Perception::connect()
            .await
            .context("connecting to org.a11y.Bus")?;
        let pointer = Pointer::open().context("opening uinput pointer device")?;
        let keyboard = Keyboard::open().context("opening uinput keyboard device")?;
        Ok(Self {
            perception,
            pointer: Mutex::new(pointer),
            keyboard: Mutex::new(keyboard),
        })
    }

    pub fn descriptors(&self) -> Value {
        descriptors()
    }

    pub async fn call(&self, params: Value) -> Result<Value> {
        #[derive(Deserialize)]
        struct CallParams {
            name: String,
            #[serde(default)]
            arguments: Value,
        }
        let CallParams { name, arguments } = serde_json::from_value(params)?;

        let outcome = match name.as_str() {
            "get_ui_tree" => self.get_ui_tree(arguments).await?,
            "find_elements" => self.find_elements(arguments).await?,
            "expand_element" => self.expand_element(arguments).await?,
            "click_element" => self.click_element(arguments).await?,
            "type_text" => self.type_text(arguments).await?,
            other => return Err(anyhow!("unknown tool: {other}")),
        };

        let (text, is_error) = match outcome {
            ToolOutcome::Ok(v) => (v.to_string(), false),
            ToolOutcome::Error { code, message, hint } => {
                (json!({ "error_code": code, "message": message, "hint": hint }).to_string(), true)
            }
        };

        Ok(json!({
            "content": [{ "type": "text", "text": text }],
            "isError": is_error
        }))
    }

    async fn get_ui_tree(&self, args: Value) -> Result<ToolOutcome> {
        let max_depth = args.get("max_depth").and_then(|v| v.as_u64()).unwrap_or(3) as usize;
        let tree = self.perception.snapshot(max_depth).await?;
        Ok(ToolOutcome::Ok(serde_json::to_value(tree)?))
    }

    async fn find_elements(&self, args: Value) -> Result<ToolOutcome> {
        let name = args.get("name").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("missing name"))?;
        let role = args.get("role").and_then(|v| v.as_str());
        let nodes = self.perception.find_by_name(name, role).await?;
        Ok(ToolOutcome::Ok(serde_json::to_value(nodes)?))
    }

    async fn expand_element(&self, args: Value) -> Result<ToolOutcome> {
        let handle = args.get("handle").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("missing handle"))?;
        let max_depth = args.get("max_depth").and_then(|v| v.as_u64()).unwrap_or(3) as usize;
        match self.perception.expand(handle, max_depth).await {
            Ok(node) => Ok(ToolOutcome::Ok(serde_json::to_value(node)?)),
            Err(e) => ToolOutcome::from_perception_error(e),
        }
    }

    async fn click_element(&self, args: Value) -> Result<ToolOutcome> {
        let handle = args.get("handle").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("missing handle"))?;
        let button = match args.get("button").and_then(|v| v.as_str()).unwrap_or("left") {
            "right" => Button::Right,
            "middle" => Button::Middle,
            _ => Button::Left,
        };

        let node = match self.perception.resolve_for_action(handle).await {
            Ok(node) => node,
            Err(e) => return ToolOutcome::from_perception_error(e),
        };
        let Some(bounds) = node.bounds else {
            return Ok(ToolOutcome::Error {
                code: "no_bounds",
                message: format!("{handle} has no on-screen bounds (not a Component)"),
                hint: "this element can't be clicked by coordinate — it may need a different interaction",
            });
        };
        let (cx, cy) = bounds.center();

        let mut pointer = self.pointer.lock().await;
        pointer.click_at(cx, cy, button)?;
        Ok(ToolOutcome::Ok(json!({ "clicked": handle, "at": [cx, cy] })))
    }

    async fn type_text(&self, args: Value) -> Result<ToolOutcome> {
        let text = args.get("text").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("missing text"))?;
        let mut kb = self.keyboard.lock().await;
        kb.type_text(text)?;
        Ok(ToolOutcome::Ok(json!({ "typed_chars": text.chars().count() })))
    }
}

pub fn descriptors() -> Value {
    json!([
        {
            "name": "get_ui_tree",
            "description": "Snapshot the AT-SPI accessibility tree of the current desktop as a skeleton — depth-limited by default (3), with `truncated: true` on any node that has more children than were walked. Every node carries a `handle`; drill into a truncated one with expand_element rather than requesting a large max_depth up front.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max_depth": { "type": "integer", "minimum": 1, "default": 3 }
                }
            }
        },
        {
            "name": "find_elements",
            "description": "Look up nodes by name (and optional role) in the accessibility tree. Returns full matches (not skeletons), each with a handle.",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string" },
                    "role": { "type": "string" }
                }
            }
        },
        {
            "name": "expand_element",
            "description": "Drill into a node returned by get_ui_tree or find_elements, by its handle, walking up to max_depth further from there. Fails with error_code stale_ref/unknown_ref if the handle no longer matches a live element.",
            "inputSchema": {
                "type": "object",
                "required": ["handle"],
                "properties": {
                    "handle": { "type": "string" },
                    "max_depth": { "type": "integer", "minimum": 1, "default": 3 }
                }
            }
        },
        {
            "name": "click_element",
            "description": "Click the center of an AT-SPI node identified by handle. Synthesizes a real input event via /dev/uinput. Re-validates the handle against the element's live role/name/bounds first and fails closed (error_code stale_ref/unknown_ref) if anything has changed since the handle was observed.",
            "inputSchema": {
                "type": "object",
                "required": ["handle"],
                "properties": {
                    "handle": { "type": "string" },
                    "button": { "type": "string", "enum": ["left", "right", "middle"], "default": "left" }
                }
            }
        },
        {
            "name": "type_text",
            "description": "Type a UTF-8 string into the focused element via synthesized keyboard events.",
            "inputSchema": {
                "type": "object",
                "required": ["text"],
                "properties": { "text": { "type": "string" } }
            }
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptors_lists_five_tools_with_required_fields() {
        let v = descriptors();
        let arr = v.as_array().expect("descriptors is array");
        assert_eq!(arr.len(), 5);

        let mut names: Vec<&str> = arr.iter().map(|t| t["name"].as_str().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["click_element", "expand_element", "find_elements", "get_ui_tree", "type_text"]);

        for tool in arr {
            assert!(tool["description"].as_str().is_some(), "missing description");
            assert_eq!(tool["inputSchema"]["type"], "object");
        }
    }

    #[test]
    fn click_element_schema_requires_handle() {
        let v = descriptors();
        let click = v.as_array().unwrap().iter().find(|t| t["name"] == "click_element").unwrap();
        let req = click["inputSchema"]["required"].as_array().unwrap();
        assert!(req.iter().any(|r| r == "handle"));
    }

    #[test]
    fn expand_element_schema_requires_handle() {
        let v = descriptors();
        let expand = v.as_array().unwrap().iter().find(|t| t["name"] == "expand_element").unwrap();
        let req = expand["inputSchema"]["required"].as_array().unwrap();
        assert!(req.iter().any(|r| r == "handle"));
    }

    #[test]
    fn get_ui_tree_default_depth_is_a_shallow_skeleton() {
        let v = descriptors();
        let tree = v.as_array().unwrap().iter().find(|t| t["name"] == "get_ui_tree").unwrap();
        assert_eq!(tree["inputSchema"]["properties"]["max_depth"]["default"], 3);
    }
}
