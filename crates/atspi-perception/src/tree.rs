use crate::error::Result;
use crate::node::{NodeId, UiNode};

pub struct Perception {
    _connection: atspi::AccessibilityConnection,
}

impl Perception {
    pub async fn connect() -> Result<Self> {
        let connection = atspi::AccessibilityConnection::new().await?;
        Ok(Self { _connection: connection })
    }

    pub async fn snapshot(&self, _max_depth: usize) -> Result<UiNode> {
        Err(crate::Error::Unsupported(
            "tree walk not yet implemented; wire org.a11y.atspi.Accessible introspection here",
        ))
    }

    pub async fn find_by_id(&self, id: &NodeId) -> Result<UiNode> {
        Err(crate::Error::NodeNotFound(id.clone()))
    }

    pub async fn find_by_name(&self, _name: &str, _role: Option<&str>) -> Result<Vec<UiNode>> {
        Ok(Vec::new())
    }
}
