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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_center_is_top_left_plus_half_extent() {
        let b = Bounds { x: 100, y: 200, width: 50, height: 30 };
        assert_eq!(b.center(), (125, 215));
    }

    #[test]
    fn bounds_center_handles_zero_origin() {
        let b = Bounds { x: 0, y: 0, width: 10, height: 10 };
        assert_eq!(b.center(), (5, 5));
    }

    #[test]
    fn node_ref_id_concatenates_bus_and_path() {
        let r = NodeRef {
            bus_name: ":1.42".into(),
            object_path: "/org/a11y/atspi/accessible/123".into(),
        };
        assert_eq!(r.id(), ":1.42/org/a11y/atspi/accessible/123");
    }

    #[test]
    fn ui_node_round_trips_through_json() {
        let n = UiNode {
            id: "abc".into(),
            r#ref: NodeRef { bus_name: ":1.0".into(), object_path: "/x".into() },
            role: "push button".into(),
            name: "Open".into(),
            description: None,
            bounds: Some(Bounds { x: 0, y: 0, width: 10, height: 10 }),
            states: vec!["enabled".into(), "showing".into()],
            children: vec![],
        };
        let json = serde_json::to_string(&n).unwrap();
        let back: UiNode = serde_json::from_str(&json).unwrap();
        assert_eq!(back.id, "abc");
        assert_eq!(back.role, "push button");
        assert_eq!(back.bounds.unwrap().center(), (5, 5));
        assert_eq!(back.states.len(), 2);
    }
}
