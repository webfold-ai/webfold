use anyhow::{anyhow, Context, Result};
use atspi_perception::Perception;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::Mutex;
use uinput_action::{Button, Keyboard, Pointer};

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

        let payload = match name.as_str() {
            "get_ui_tree" => self.get_ui_tree(arguments).await?,
            "find_elements" => self.find_elements(arguments).await?,
            "click_element" => self.click_element(arguments).await?,
            "type_text" => self.type_text(arguments).await?,
            other => return Err(anyhow!("unknown tool: {other}")),
        };

        Ok(json!({
            "content": [{ "type": "text", "text": payload.to_string() }],
            "isError": false
        }))
    }

    async fn get_ui_tree(&self, args: Value) -> Result<Value> {
        let max_depth = args.get("max_depth").and_then(|v| v.as_u64()).unwrap_or(8) as usize;
        let tree = self.perception.snapshot(max_depth).await?;
        Ok(serde_json::to_value(tree)?)
    }

    async fn find_elements(&self, args: Value) -> Result<Value> {
        let name = args.get("name").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("missing name"))?;
        let role = args.get("role").and_then(|v| v.as_str());
        let nodes = self.perception.find_by_name(name, role).await?;
        Ok(serde_json::to_value(nodes)?)
    }

    async fn click_element(&self, args: Value) -> Result<Value> {
        let id = args.get("id").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("missing id"))?.to_string();
        let button = match args.get("button").and_then(|v| v.as_str()).unwrap_or("left") {
            "right" => Button::Right,
            "middle" => Button::Middle,
            _ => Button::Left,
        };

        let node = self.perception.find_by_id(&id).await?;
        let bounds = node.bounds.ok_or_else(|| anyhow!("node has no bounds"))?;
        let (cx, cy) = bounds.center();

        let mut pointer = self.pointer.lock().await;
        pointer.click_at(cx, cy, button)?;
        Ok(json!({ "clicked": id, "at": [cx, cy] }))
    }

    async fn type_text(&self, args: Value) -> Result<Value> {
        let text = args.get("text").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("missing text"))?;
        let mut kb = self.keyboard.lock().await;
        kb.type_text(text)?;
        Ok(json!({ "typed_chars": text.chars().count() }))
    }
}

pub fn descriptors() -> Value {
    json!([
        {
            "name": "get_ui_tree",
            "description": "Snapshot the AT-SPI accessibility tree of the current desktop. Returns a structural JSON node graph — no pixels.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max_depth": { "type": "integer", "minimum": 1, "default": 8 }
                }
            }
        },
        {
            "name": "find_elements",
            "description": "Look up nodes by name (and optional role) in the accessibility tree.",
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
            "name": "click_element",
            "description": "Click the center of an AT-SPI node identified by id. Synthesizes a real input event via /dev/uinput.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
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
    fn descriptors_lists_four_tools_with_required_fields() {
        let v = descriptors();
        let arr = v.as_array().expect("descriptors is array");
        assert_eq!(arr.len(), 4);

        let mut names: Vec<&str> = arr.iter().map(|t| t["name"].as_str().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["click_element", "find_elements", "get_ui_tree", "type_text"]);

        for tool in arr {
            assert!(tool["description"].as_str().is_some(), "missing description");
            assert_eq!(tool["inputSchema"]["type"], "object");
        }
    }

    #[test]
    fn click_element_schema_requires_id() {
        let v = descriptors();
        let click = v.as_array().unwrap().iter().find(|t| t["name"] == "click_element").unwrap();
        let req = click["inputSchema"]["required"].as_array().unwrap();
        assert!(req.iter().any(|r| r == "id"));
    }
}
