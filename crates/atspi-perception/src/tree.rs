use crate::error::{Error, Result};
use crate::node::{Bounds, IdentityHash, NodeRef, UiNode};
use crate::registry::RefRegistry;
use atspi::proxy::accessible::AccessibleProxy;
use atspi::proxy::action::ActionProxy;
use atspi::proxy::component::ComponentProxy;
use atspi::proxy::editable_text::EditableTextProxy;
use atspi::proxy::selection::SelectionProxy;
use atspi::proxy::text::TextProxy;
use atspi::proxy::value::ValueProxy;
use atspi::{CoordType, ObjectRefOwned};

/// One registered application on the accessibility bus: its identity, and a handle minted for
/// its root so a caller can walk only that application's subtree.
#[derive(Debug, Clone)]
pub struct ApplicationEntry {
    pub handle: String,
    pub node_ref: NodeRef,
    pub name: String,
    pub role: String,
}

/// The `(bus name, object path)` of an object reference, or `None` when the reference carries no
/// bus name. atspi 0.30 made the name optional; such a reference is a null or dangling one and
/// cannot be addressed, so callers skip it or fail closed instead of inventing a name.
pub(crate) fn ref_parts(r: &ObjectRefOwned) -> Option<(String, String)> {
    Some((r.name_as_str()?.to_string(), r.path_as_str().to_string()))
}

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
    connection: ConnectionHandle,
    refs: RefRegistry,
    /// Applications that just stopped answering, and when. While an entry is fresh, further reads
    /// from that application fail at once instead of each waiting out its own timeout, so one
    /// wedged application costs a walk one wait, not one wait per element.
    hung: std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>,
    /// How long a `hung` entry stays fresh. Zero disables the breaker (the historical session-bus
    /// connection, which has no call timeout to base it on).
    hold_off: std::time::Duration,
}

/// True when `e` says the other end is not answering (a timeout, a dead connection, no reply), as
/// opposed to answering "no such object" or "no such interface", which are ordinary tree shape.
fn is_unresponsive(e: &zbus::Error) -> bool {
    use zbus::fdo::Error as Fdo;
    match e {
        zbus::Error::InputOutput(_) => true,
        zbus::Error::FDO(f) => matches!(
            **f,
            Fdo::TimedOut(_) | Fdo::NoReply(_) | Fdo::Disconnected(_)
        ),
        zbus::Error::MethodError(name, ..) => matches!(
            name.as_str(),
            "org.freedesktop.DBus.Error.NoReply" | "org.freedesktop.DBus.Error.TimedOut"
        ),
        _ => false,
    }
}

/// The bus connection every proxy is built on. `Session` is the historical path (the
/// accessibility bus found through the session bus's `org.a11y.Bus`); `Address` is a connection
/// opened directly on a known accessibility bus address, with an upper bound on every method
/// call, which is what a Computer's private bus needs.
enum ConnectionHandle {
    Session(atspi::AccessibilityConnection),
    Address(zbus::Connection),
}

impl ConnectionHandle {
    fn connection(&self) -> &zbus::Connection {
        match self {
            ConnectionHandle::Session(c) => c.connection(),
            ConnectionHandle::Address(c) => c,
        }
    }
}

impl Perception {
    /// `org.a11y.atspi.Action` proxy for one element, or `None` when the proxy cannot even be
    /// built (an unreachable destination). This proves the *address* is reachable, not that the
    /// object implements the interface — that comes from `Accessible.GetInterfaces` first.
    pub async fn action_of(&self, node: &NodeRef) -> Option<ActionProxy<'_>> {
        ActionProxy::builder(self.connection.connection())
            .destination(node.bus_name.clone())
            .ok()?
            .path(node.object_path.clone())
            .ok()?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .ok()
    }

    /// `org.a11y.atspi.Text` proxy for one element, or `None` when the proxy cannot even be
    /// built (an unreachable destination). This proves the *address* is reachable, not that the
    /// object implements the interface — that comes from `Accessible.GetInterfaces` first.
    pub async fn text_of(&self, node: &NodeRef) -> Option<TextProxy<'_>> {
        TextProxy::builder(self.connection.connection())
            .destination(node.bus_name.clone())
            .ok()?
            .path(node.object_path.clone())
            .ok()?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .ok()
    }

    /// `org.a11y.atspi.EditableText` proxy for one element, or `None` when the proxy cannot even be
    /// built (an unreachable destination). This proves the *address* is reachable, not that the
    /// object implements the interface — that comes from `Accessible.GetInterfaces` first.
    pub async fn editable_text_of(&self, node: &NodeRef) -> Option<EditableTextProxy<'_>> {
        EditableTextProxy::builder(self.connection.connection())
            .destination(node.bus_name.clone())
            .ok()?
            .path(node.object_path.clone())
            .ok()?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .ok()
    }

    /// `org.a11y.atspi.Selection` proxy for one element, or `None` when the proxy cannot even be
    /// built (an unreachable destination). This proves the *address* is reachable, not that the
    /// object implements the interface — that comes from `Accessible.GetInterfaces` first.
    pub async fn selection_of(&self, node: &NodeRef) -> Option<SelectionProxy<'_>> {
        SelectionProxy::builder(self.connection.connection())
            .destination(node.bus_name.clone())
            .ok()?
            .path(node.object_path.clone())
            .ok()?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .ok()
    }

    /// `org.a11y.atspi.Value` proxy for one element, or `None` when the proxy cannot even be
    /// built (an unreachable destination). This proves the *address* is reachable, not that the
    /// object implements the interface — that comes from `Accessible.GetInterfaces` first.
    pub async fn value_of(&self, node: &NodeRef) -> Option<ValueProxy<'_>> {
        ValueProxy::builder(self.connection.connection())
            .destination(node.bus_name.clone())
            .ok()?
            .path(node.object_path.clone())
            .ok()?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .ok()
    }

    /// `org.a11y.atspi.Component` proxy for one element, or `None` when the proxy cannot even be
    /// built. As for the other accessors, this proves the address, not the interface.
    pub async fn component_of(&self, node: &NodeRef) -> Option<ComponentProxy<'_>> {
        ComponentProxy::builder(self.connection.connection())
            .destination(node.bus_name.clone())
            .ok()?
            .path(node.object_path.clone())
            .ok()?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .ok()
    }

    pub async fn connect() -> Result<Self> {
        let connection = atspi::AccessibilityConnection::new().await?;
        Ok(Self {
            connection: ConnectionHandle::Session(connection),
            refs: RefRegistry::new(),
            hung: Default::default(),
            hold_off: std::time::Duration::ZERO,
        })
    }

    /// Connects straight to the accessibility bus at `address` (`unix:path=…`), without asking any
    /// session bus where it is. Every D-Bus method call on this connection fails with a timeout
    /// error after `method_timeout`, so an application that stops answering (stopped, wedged,
    /// crashed) costs a bounded wait per call instead of hanging the caller.
    pub async fn connect_address(
        address: &str,
        method_timeout: std::time::Duration,
    ) -> Result<Self> {
        let address: zbus::Address = address.parse()?;
        let connection = zbus::connection::Builder::address(address)?
            .method_timeout(method_timeout)
            .build()
            .await?;
        Ok(Self {
            connection: ConnectionHandle::Address(connection),
            refs: RefRegistry::new(),
            hung: Default::default(),
            hold_off: method_timeout,
        })
    }

    fn hung_map(
        &self,
    ) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, std::time::Instant>> {
        self.hung.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Fails at once if `bus_name` stopped answering within the hold-off window.
    fn check_not_hung(&self, bus_name: &str) -> Result<()> {
        if self.hold_off.is_zero() {
            return Ok(());
        }
        let mut hung = self.hung_map();
        match hung.get(bus_name) {
            Some(since) if since.elapsed() < self.hold_off => Err(Error::Zbus(
                zbus::Error::InputOutput(std::sync::Arc::new(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("{bus_name} stopped answering a moment ago"),
                ))),
            )),
            Some(_) => {
                hung.remove(bus_name);
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn note_hung(&self, bus_name: &str) {
        if !self.hold_off.is_zero() {
            self.hung_map()
                .insert(bus_name.to_string(), std::time::Instant::now());
        }
    }

    fn node_ref_of(proxy: &AccessibleProxy<'_>) -> NodeRef {
        NodeRef {
            bus_name: proxy.inner().destination().to_string(),
            object_path: proxy.inner().path().to_string(),
        }
    }

    async fn accessible_at(
        &self,
        bus_name: &str,
        object_path: &str,
    ) -> Result<AccessibleProxy<'_>> {
        Ok(AccessibleProxy::builder(self.connection.connection())
            .destination(bus_name.to_string())?
            .path(object_path.to_string())?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?)
    }

    /// Builds a proxy for any `NodeRef` this session minted. `None` on failure (a vanished
    /// object, an unreachable destination) rather than an error, because every caller treats a
    /// missing element as "absent" rather than as a fault to propagate.
    pub async fn accessible_of(&self, node: &NodeRef) -> Option<AccessibleProxy<'_>> {
        self.accessible_at(&node.bus_name, &node.object_path)
            .await
            .ok()
    }

    /// Same "absent, not fault" contract for each optional AT-SPI2 interface this crate drives.
    ///
    /// These build proxies; they do not prove the object implements the interface. Presence is
    /// established first from `Accessible.GetInterfaces` (see [`crate::actuate::probe`]), because
    /// building a proxy for an absent interface succeeds and only fails on first use — which
    /// The accessible name of an arbitrary bus object — used to label selection children, which
    /// this crate never mints handles for (they are reached through their parent's `select_child`
    /// index, which is the index space the interface itself defines).
    pub async fn node_name_at(&self, bus_name: &str, object_path: &str) -> Option<String> {
        let node = NodeRef {
            bus_name: bus_name.to_string(),
            object_path: object_path.to_string(),
        };
        self.accessible_of(&node).await?.name().await.ok()
    }

    /// The states an element reports right now, read through its address and not through its
    /// identity fingerprint. An action may legitimately rename or resize its own target (a Play
    /// button becoming Pause), and the fingerprint would then refuse to resolve the same object.
    /// `None` when the object cannot be reached.
    pub async fn states_at(&self, node: &NodeRef) -> Option<Vec<String>> {
        let proxy = self.accessible_of(node).await?;
        let states = proxy.get_state().await.ok()?;
        Some(
            states
                .iter()
                .map(|s| s.to_static_str().to_string())
                .collect(),
        )
    }

    /// Whether the top-level window containing `node` is `active`. Synthesized input goes to the
    /// window at its coordinates and the focused one, so an application's other windows say nothing
    /// about where a key or wheel event lands. This walks up from the element to the child of the
    /// application root, which is that element's top-level window. `None` when the chain cannot be
    /// read or ends without reaching an application root; the caller must treat that as unsafe.
    pub async fn top_level_window_active(&self, node: &NodeRef) -> Option<bool> {
        const APPLICATION_ROOT: &str = "/org/a11y/atspi/accessible/root";
        const MAX_ANCESTORS: usize = 64;
        let mut current = node.clone();
        for _ in 0..MAX_ANCESTORS {
            let proxy = self.accessible_of(&current).await?;
            let parent = proxy.parent().await.ok()?;
            // A parent reference with no bus name cannot be addressed, so the chain cannot be
            // read: report "unknown", which the caller must treat as unsafe.
            let (bus_name, object_path) = ref_parts(&parent)?;
            let parent_ref = NodeRef {
                bus_name,
                object_path,
            };
            if parent_ref.object_path == APPLICATION_ROOT {
                let states = self.states_at(&current).await?;
                return Some(states.iter().any(|s| s == "active"));
            }
            current = parent_ref;
        }
        None
    }

    /// Every application currently registered with `at-spi2-registryd`, each with a freshly
    /// minted handle so its subtree can be walked with [`Perception::expand`].
    ///
    /// This is the desktop's page/application identity: the registry root's children are the
    /// applications. A session scopes itself by choosing among these, which is what keeps a live
    /// test from ever being able to act on an unrelated user application.
    pub async fn applications(&self) -> Result<Vec<ApplicationEntry>> {
        let root = self.root().await?;
        let child_refs = match root.get_children().await {
            Ok(children) => children,
            // A bus that is gone or a registry that does not answer is an error, not an empty
            // desktop: an agent must be able to tell "nothing is running" from "I cannot see".
            Err(e) if is_unresponsive(&e) => return Err(e.into()),
            Err(_) => return Ok(Vec::new()),
        };
        let mut out = Vec::with_capacity(child_refs.len());
        for child in child_refs {
            let Some((bus_name, object_path)) = ref_parts(&child) else {
                continue;
            };
            let node = NodeRef {
                bus_name,
                object_path,
            };
            let Some(proxy) = self.accessible_of(&node).await else {
                continue;
            };
            let fields = match self.fields_of(&proxy).await {
                Ok(fields) => fields,
                Err(e) => {
                    // An application that is registered but not answering is left out rather than
                    // failing the whole listing: the others are still observable.
                    tracing::warn!(error = %e, "skipping an unresponsive application");
                    continue;
                }
            };
            let app = ApplicationEntry {
                handle: self.finish_node(fields, Vec::new(), None).handle,
                node_ref: node,
                name: proxy.name().await.unwrap_or_default(),
                role: proxy
                    .get_role()
                    .await
                    .map(|r| r.name().to_string())
                    .unwrap_or_default(),
            };
            out.push(app);
        }
        Ok(out)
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
        Some(Bounds {
            x,
            y,
            width,
            height,
        })
    }

    /// Reads one proxy's own fields, with no children and no handle assigned yet — the single
    /// place per-node property fetches happen, whether called from a full walk, a name search,
    /// or a handle's re-validation.
    async fn fields_of(&self, proxy: &AccessibleProxy<'_>) -> Result<RawFields> {
        let node_ref = Self::node_ref_of(proxy);
        self.check_not_hung(&node_ref.bus_name)?;
        // The first read decides whether the element answers at all. A timeout or a dead
        // connection is an error (the caller skips the element, and later reads from the same
        // application fail at once); "no such object" is ordinary and yields an empty role, which
        // the identity check turns into a stale handle.
        let role = match proxy.get_role().await {
            Ok(r) => r.name().to_string(),
            Err(e) if is_unresponsive(&e) => {
                self.note_hung(&node_ref.bus_name);
                return Err(e.into());
            }
            Err(_) => String::new(),
        };
        let name = proxy.name().await.unwrap_or_default();
        let description = proxy.description().await.ok().filter(|d| !d.is_empty());
        let states: Vec<String> = proxy
            .get_state()
            .await
            .map(|set| set.iter().map(|s| s.to_static_str().to_string()).collect())
            .unwrap_or_default();
        let bounds = self.bounds_of(&node_ref).await;

        Ok(RawFields {
            node_ref,
            role,
            name,
            description,
            bounds,
            states,
        })
    }

    /// Registers this observation and wraps it into the [`UiNode`] a caller actually sees —
    /// the one place a handle gets minted, so every path that hands a node to an MCP caller
    /// (a full walk, a name search, a drill-down) goes through here and is staleness-checkable
    /// afterwards.
    fn finish_node(
        &self,
        fields: RawFields,
        children: Vec<UiNode>,
        truncated: Option<bool>,
    ) -> UiNode {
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
    /// it was minted. Every action that trusts a caller-supplied handle (`expand_element`)
    /// goes through this first and fails closed on any mismatch, rather than
    /// acting against coordinates or state that may no longer be true.
    async fn revalidate(&self, handle: &str) -> Result<RawFields> {
        let entry = self
            .refs
            .resolve(handle)
            .ok_or_else(|| Error::UnknownRef(handle.to_string()))?;
        let proxy = self
            .accessible_at(&entry.node_ref.bus_name, &entry.node_ref.object_path)
            .await
            .map_err(|_| Error::StaleRef {
                handle: handle.to_string(),
            })?;
        let fields = self.fields_of(&proxy).await?;
        if fields.identity() != entry.identity {
            return Err(Error::StaleRef {
                handle: handle.to_string(),
            });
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
                let has_children = proxy
                    .get_children()
                    .await
                    .map(|c| !c.is_empty())
                    .unwrap_or(false);
                let truncated = if has_children { Some(true) } else { None };
                return Ok(self.finish_node(fields, Vec::new(), truncated));
            }
            let Ok(child_refs) = proxy.get_children().await else {
                return Ok(self.finish_node(fields, Vec::new(), None));
            };
            let mut children = Vec::with_capacity(child_refs.len());
            let mut incomplete = false;
            for child_ref in child_refs {
                let Some((bus_name, object_path)) = ref_parts(&child_ref) else {
                    continue; // a reference with no bus name cannot be addressed
                };
                let Ok(child_proxy) = self.accessible_at(&bus_name, &object_path).await else {
                    continue; // a child that vanished/errors mid-walk is skipped, not fatal
                };
                match self.walk_into(child_proxy, remaining_depth - 1).await {
                    Ok(child_node) => children.push(child_node),
                    // A child that stopped answering is not the same as one that is gone: say that
                    // the list is incomplete, so the caller knows to look again (`truncated`).
                    Err(Error::Zbus(e)) if is_unresponsive(&e) => incomplete = true,
                    Err(_) => {}
                }
            }
            Ok(self.finish_node(fields, children, incomplete.then_some(true)))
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
        let entry = self
            .refs
            .resolve(handle)
            .ok_or_else(|| Error::UnknownRef(handle.to_string()))?;
        self.revalidate(handle).await?;
        let proxy = self
            .accessible_at(&entry.node_ref.bus_name, &entry.node_ref.object_path)
            .await?;
        self.walk_into(proxy, max_depth).await
    }

    /// Re-validates a handle and returns its current fields (fresh bounds included) as a
    /// leaf [`UiNode`] carrying the *same* handle — the shape an act needs to aim
    /// at live coordinates instead of whatever was true when the handle was minted.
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
        self.search_into(&root, name, role, FIND_MAX_DEPTH, &mut matches)
            .await;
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
                let Some((bus_name, object_path)) = ref_parts(&child_ref) else {
                    continue; // a reference with no bus name cannot be addressed
                };
                let Ok(child_proxy) = self.accessible_at(&bus_name, &object_path).await else {
                    continue;
                };
                self.search_into(&child_proxy, name, role, remaining_depth - 1, out)
                    .await;
            }
        })
    }
}
