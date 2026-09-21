use crate::error::{Error, Result};
use crate::node::{Bounds, IdentityHash, NodeRef, UiNode};
use crate::registry::RefRegistry;
use atspi::proxy::accessible::AccessibleProxy;
use atspi::proxy::component::ComponentProxy;
use atspi::CoordType;

/// Default recursion cap for `find_by_name`, which has no caller-supplied depth (unlike
/// `snapshot`) — deep enough for real desktop UIs, shallow enough to bound a pathological
/// one (a text editor with a huge flat document tree, say).
const FIND_MAX_DEPTH: usize = 12;

/// A single proxy's own fields, read but not yet wrapped into a [`UiNode`] — that last step
/// needs a registry-minted handle, which is [`Perception::finish_node`]'s job, not this one's.
/// Kept as one struct instead of a growing tuple so every call site names its fields.
struct RawFields {
    node_ref: NodeRef,
    role: String,
    name: String,
    description: Option<String>,
    bounds: Option<Bounds>,
    states: Vec<String>,
}

impl RawFields {
    fn identity(&self) -> IdentityHash {
        IdentityHash::compute(&self.node_ref, &self.role, &self.name, self.bounds.as_ref())
    }
}

pub struct Perception {
    connection: atspi::AccessibilityConnection,
    refs: RefRegistry,
}

impl Perception {
    pub async fn connect() -> Result<Self> {
        let connection = atspi::AccessibilityConnection::new().await?;
        Ok(Self { connection, refs: RefRegistry::new() })
    }

    fn node_ref_of(proxy: &AccessibleProxy<'_>) -> NodeRef {
        NodeRef {
            bus_name: proxy.inner().destination().to_string(),
            object_path: proxy.inner().path().to_string(),
        }
    }

    async fn accessible_at(&self, bus_name: &str, object_path: &str) -> Result<AccessibleProxy<'_>> {
        Ok(AccessibleProxy::builder(self.connection.connection())
            .destination(bus_name.to_string())?
            .path(object_path.to_string())?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?)
    }

    /// The registry daemon's own `Accessible` interface — its `get_children()` returns every
    /// running application's root object, which is the real entry point into the desktop's
    /// accessibility tree (there is no separate "desktop" object; the registry doubles as it).
    async fn root(&self) -> Result<AccessibleProxy<'_>> {
        self.accessible_at("org.a11y.atspi.Registry", "/org/a11y/atspi/accessible/root")
            .await
    }

    /// `None` if the object doesn't implement `Component` at all (plenty of accessible
    /// objects — pure structural containers, some menu items — have no on-screen bounds),
    /// not an error: a missing interface is expected, routine tree shape, not a fault.
    async fn bounds_of(&self, node: &NodeRef) -> Option<Bounds> {
        let component = ComponentProxy::builder(self.connection.connection())
            .destination(node.bus_name.clone())
            .ok()?
            .path(node.object_path.clone())
            .ok()?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .ok()?;
        let (x, y, width, height) = component.get_extents(CoordType::Screen).await.ok()?;
        Some(Bounds { x, y, width, height })
    }

    /// Reads one proxy's own fields, with no children and no handle assigned yet — the single
    /// place per-node property fetches happen, whether called from a full walk, a name search,
    /// or a handle's re-validation.
    async fn fields_of(&self, proxy: &AccessibleProxy<'_>) -> Result<RawFields> {
        let node_ref = Self::node_ref_of(proxy);
        let role = proxy.get_role().await.map(|r| r.name().to_string()).unwrap_or_default();
        let name = proxy.name().await.unwrap_or_default();
        let description = proxy.description().await.ok().filter(|d| !d.is_empty());
        let states: Vec<String> = proxy
            .get_state()
            .await
            .map(|set| set.iter().map(|s| s.to_static_str().to_string()).collect())
            .unwrap_or_default();
        let bounds = self.bounds_of(&node_ref).await;

        Ok(RawFields { node_ref, role, name, description, bounds, states })
    }

    /// Registers this observation and wraps it into the [`UiNode`] a caller actually sees —
    /// the one place a handle gets minted, so every path that hands a node to an MCP caller
    /// (a full walk, a name search, a drill-down) goes through here and is staleness-checkable
    /// afterwards.
    fn finish_node(&self, fields: RawFields, children: Vec<UiNode>, truncated: Option<bool>) -> UiNode {
        let identity = fields.identity();
        let handle = self.refs.register(fields.node_ref.clone(), identity);
        UiNode {
            handle,
            r#ref: fields.node_ref,
            role: fields.role,
            name: fields.name,
            description: fields.description,
            bounds: fields.bounds,
            states: fields.states,
            children,
            truncated,
        }
    }

    /// Re-resolves a handle to its live element and confirms its identity hasn't drifted since
    /// it was minted. Every action that trusts a caller-supplied handle (`click_element`,
    /// `expand_element`) goes through this first and fails closed on any mismatch, rather than
    /// acting against coordinates or state that may no longer be true.
    async fn revalidate(&self, handle: &str) -> Result<RawFields> {
        let entry = self.refs.resolve(handle).ok_or_else(|| Error::UnknownRef(handle.to_string()))?;
        let proxy = self
            .accessible_at(&entry.node_ref.bus_name, &entry.node_ref.object_path)
            .await
            .map_err(|_| Error::StaleRef { handle: handle.to_string() })?;
        let fields = self.fields_of(&proxy).await?;
        if fields.identity() != entry.identity {
            return Err(Error::StaleRef { handle: handle.to_string() });
        }
        Ok(fields)
    }

    /// Depth-first walk. `remaining_depth == 0` stops descending — but unlike a bare "read this
    /// node and stop," it still checks whether children exist, so the returned node can say
    /// `truncated: true` and the caller knows `expand_element(handle)` has more to give it.
    fn walk_into<'a>(
        &'a self,
        proxy: AccessibleProxy<'a>,
        remaining_depth: usize,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<UiNode>> + 'a>> {
        Box::pin(async move {
            let fields = self.fields_of(&proxy).await?;
            if remaining_depth == 0 {
                let has_children = proxy.get_children().await.map(|c| !c.is_empty()).unwrap_or(false);
                let truncated = if has_children { Some(true) } else { None };
                return Ok(self.finish_node(fields, Vec::new(), truncated));
            }
            let Ok(child_refs) = proxy.get_children().await else {
                return Ok(self.finish_node(fields, Vec::new(), None));
            };
            let mut children = Vec::with_capacity(child_refs.len());
            for child_ref in child_refs {
                let bus_name = child_ref.name.to_string();
                let object_path = child_ref.path.to_string();
                let Ok(child_proxy) = self.accessible_at(&bus_name, &object_path).await else {
                    continue; // a child that vanished/errors mid-walk is skipped, not fatal
                };
                if let Ok(child_node) = self.walk_into(child_proxy, remaining_depth - 1).await {
                    children.push(child_node);
                }
            }
            Ok(self.finish_node(fields, children, None))
        })
    }

    /// Snapshot from the desktop root. Callers wanting a cheap overview should pass a small
    /// `max_depth` (the MCP tool default is 3) and drill into any `truncated: true` node via
    /// [`Perception::expand`] instead of asking for a large depth up front — see
    /// `docs/COMPUTER_USE.md`-style progressive traversal: a shallow skeleton plus targeted
    /// drill-down costs a small fraction of the tokens a deep upfront walk does on a dense app.
    pub async fn snapshot(&self, max_depth: usize) -> Result<UiNode> {
        let root = self.root().await?;
        self.walk_into(root, max_depth).await
    }

    /// Drills into a previously-observed node by its handle, walking up to `max_depth` from
    /// there. Fails closed with [`Error::StaleRef`]/[`Error::UnknownRef`] exactly like
    /// [`Perception::resolve_for_action`] — expanding a subtree that may no longer be rooted
    /// where the caller thinks it is would silently hand back the wrong part of the tree.
    pub async fn expand(&self, handle: &str, max_depth: usize) -> Result<UiNode> {
        let entry = self.refs.resolve(handle).ok_or_else(|| Error::UnknownRef(handle.to_string()))?;
        self.revalidate(handle).await?;
        let proxy = self.accessible_at(&entry.node_ref.bus_name, &entry.node_ref.object_path).await?;
        self.walk_into(proxy, max_depth).await
    }

    /// Re-validates a handle and returns its current fields (fresh bounds included) as a
    /// leaf [`UiNode`] carrying the *same* handle — the shape `click_element` needs to act
    /// against live coordinates instead of whatever was true when the handle was minted.
    pub async fn resolve_for_action(&self, handle: &str) -> Result<UiNode> {
        let fields = self.revalidate(handle).await?;
        Ok(UiNode {
            handle: handle.to_string(),
            r#ref: fields.node_ref,
            role: fields.role,
            name: fields.name,
            description: fields.description,
            bounds: fields.bounds,
            states: fields.states,
            children: Vec::new(),
            truncated: None,
        })
    }

    /// Real recursive search, bounded by `FIND_MAX_DEPTH` (see its own doc comment).
    /// Matches on `name` (exact, case-sensitive — AT-SPI names are usually short and
    /// application-defined, not free text worth fuzzy-matching) and optionally `role`.
    pub async fn find_by_name(&self, name: &str, role: Option<&str>) -> Result<Vec<UiNode>> {
        let root = self.root().await?;
        let mut matches = Vec::new();
        self.search_into(&root, name, role, FIND_MAX_DEPTH, &mut matches).await;
        Ok(matches)
    }

    fn search_into<'a>(
        &'a self,
        proxy: &'a AccessibleProxy<'a>,
        name: &'a str,
        role: Option<&'a str>,
        remaining_depth: usize,
        out: &'a mut Vec<UiNode>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + 'a>> {
        Box::pin(async move {
            if let Ok(fields) = self.fields_of(proxy).await {
                let name_matches = fields.name == name;
                let role_matches = role.map_or(true, |r| fields.role == r);
                if name_matches && role_matches {
                    out.push(self.finish_node(fields, Vec::new(), None));
                }
            }
            if remaining_depth == 0 {
                return;
            }
            let Ok(child_refs) = proxy.get_children().await else {
                return;
            };
            for child_ref in child_refs {
                let bus_name = child_ref.name.to_string();
                let object_path = child_ref.path.to_string();
                let Ok(child_proxy) = self.accessible_at(&bus_name, &object_path).await else {
                    continue;
                };
                self.search_into(&child_proxy, name, role, remaining_depth - 1, out).await;
            }
        })
    }
}
