use serde::{Deserialize, Serialize};

pub type NodeId = String;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeRef {
    pub bus_name: String,
    pub object_path: String,
}

impl NodeRef {
    pub fn id(&self) -> NodeId {
        format!("{}{}", self.bus_name, self.object_path)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Bounds {
    pub fn center(&self) -> (i32, i32) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiNode {
    pub id: NodeId,
    pub r#ref: NodeRef,
    pub role: String,
    pub name: String,
    pub description: Option<String>,
    pub bounds: Option<Bounds>,
    pub states: Vec<String>,
    pub children: Vec<UiNode>,
}
