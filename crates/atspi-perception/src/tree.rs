use crate::error::{Error, Result};
use crate::node::{Bounds, IdentityHash, NodeRef, UiNode};
use crate::registry::RefRegistry;
use atspi::proxy::accessible::AccessibleProxy;
use atspi::proxy::action::ActionProxy;
use atspi::proxy::cache::CacheProxy;
use atspi::proxy::component::ComponentProxy;
use atspi::proxy::editable_text::EditableTextProxy;
use atspi::proxy::selection::SelectionProxy;
use atspi::proxy::text::TextProxy;
use atspi::proxy::value::ValueProxy;
use atspi::{CoordType, ObjectRefOwned};
use std::sync::Arc;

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
    /// Bounds the number of elements being read at once, so a large tree is walked concurrently
    /// without flooding the application (or the bus daemon) with thousands of pending calls.
    in_flight: std::sync::Arc<tokio::sync::Semaphore>,
    /// Whether a walk may read an application's tree in bulk from `org.a11y.atspi.Cache`.
    use_cache: bool,
}

/// Elements read concurrently by default. Measured: more than about eight buys nothing (the
/// application answers one request at a time) and a very large number only lengthens the queue
/// every other caller waits in.
pub const DEFAULT_CONCURRENCY: usize = 8;

/// The bus name of the registry daemon, which has no `Cache` interface.
const REGISTRY_BUS: &str = "org.a11y.atspi.Registry";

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
            in_flight: std::sync::Arc::new(tokio::sync::Semaphore::new(DEFAULT_CONCURRENCY)),
            use_cache: true,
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
            in_flight: std::sync::Arc::new(tokio::sync::Semaphore::new(DEFAULT_CONCURRENCY)),
            use_cache: true,
        })
    }

    /// How many elements a walk reads at once (default [`DEFAULT_CONCURRENCY`]; 1 is the old
    /// sequential walk).
    #[must_use]
    pub fn with_concurrency(mut self, n: usize) -> Self {
        self.in_flight = std::sync::Arc::new(tokio::sync::Semaphore::new(n.max(1)));
        self
    }

    /// Whether a walk may read an application's tree in bulk from `org.a11y.atspi.Cache`
    /// (default on; an application without the interface, or whose cache is incomplete, is read
    /// element by element either way).
    #[must_use]
    pub fn with_cache(mut self, on: bool) -> Self {
        self.use_cache = on;
        self
    }

    /// Waits for a slot among the elements being read at once. `None` only if the limiter was
    /// closed, which nothing here does; callers proceed without a slot in that case.
    async fn slot(&self) -> Option<tokio::sync::SemaphorePermit<'_>> {
        self.in_flight.acquire().await.ok()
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

    /// True while `bus_name` is known to have stopped answering a moment ago.
    pub(crate) fn is_hung(&self, bus_name: &str) -> bool {
        self.check_not_hung(bus_name).is_err()
    }

    /// Records `bus_name` as unresponsive if `e` says so (a timeout, a dead connection).
    pub(crate) fn note_if_unresponsive(&self, bus_name: &str, e: &zbus::Error) {
        if is_unresponsive(e) {
            self.note_hung(bus_name);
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

    /// The process id behind a bus name, as the bus daemon reports it.
    pub async fn connection_pid(&self, bus_name: &str) -> Option<u32> {
        let dbus = zbus::fdo::DBusProxy::new(self.connection.connection())
            .await
            .ok()?;
        let name = zbus::names::BusName::try_from(bus_name.to_string()).ok()?;
        dbus.get_connection_unix_process_id(name).await.ok()
    }

    /// For the top-level window containing `node`: its name, and whether *any* top-level window
    /// of the same application reports `active`. `None` when the chain cannot be read.
    pub async fn top_level_window_facts(&self, node: &NodeRef) -> Option<(String, bool)> {
        const APPLICATION_ROOT: &str = "/org/a11y/atspi/accessible/root";
        const MAX_ANCESTORS: usize = 64;
        let mut current = node.clone();
        for _ in 0..MAX_ANCESTORS {
            let proxy = self.accessible_of(&current).await?;
            let parent = proxy.parent().await.ok()?;
            let (bus_name, object_path) = ref_parts(&parent)?;
            if object_path == APPLICATION_ROOT {
                let name = proxy.name().await.unwrap_or_default();
                let root = self
                    .accessible_at(&bus_name, APPLICATION_ROOT)
                    .await
                    .ok()?;
                let mut any_active = false;
                for sibling in root.get_children().await.ok()? {
                    let Some((b, p)) = ref_parts(&sibling) else {
                        continue;
                    };
                    let sibling_ref = NodeRef {
                        bus_name: b,
                        object_path: p,
                    };
                    if let Some(states) = self.states_at(&sibling_ref).await {
                        any_active |= states.iter().any(|s| s == "active");
                    }
                }
                return Some((name, any_active));
            }
            current = NodeRef {
                bus_name,
                object_path,
            };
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
        let reads = child_refs.into_iter().filter_map(|child| {
            let (bus_name, object_path) = ref_parts(&child)?;
            Some(async move {
                let node = NodeRef {
                    bus_name,
                    object_path,
                };
                let proxy = self.accessible_of(&node).await?;
                let fields = match self.fields_of(&proxy).await {
                    Ok(fields) => fields,
                    Err(e) => {
                        // An application that is registered but not answering is left out rather
                        // than failing the whole listing: the others are still observable.
                        tracing::warn!(error = %e, "skipping an unresponsive application");
                        return None;
                    }
                };
                let (name, role) = (fields.name.clone(), fields.role.clone());
                Some(ApplicationEntry {
                    handle: self.finish_node(fields, Vec::new(), None).handle,
                    node_ref: node,
                    name,
                    role,
                })
            })
        });
        let out: Vec<ApplicationEntry> = futures_util::future::join_all(reads)
            .await
            .into_iter()
            .flatten()
            .collect();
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
    /// or a handle's re-validation. The five reads go out together.
    async fn fields_of(&self, proxy: &AccessibleProxy<'_>) -> Result<RawFields> {
        let node_ref = Self::node_ref_of(proxy);
        self.check_not_hung(&node_ref.bus_name)?;
        let _slot = self.slot().await;
        // The application may have been found unresponsive while this read waited for its turn.
        self.check_not_hung(&node_ref.bus_name)?;
        let (role, name, description, states, bounds) = tokio::join!(
            proxy.get_role(),
            proxy.name(),
            proxy.description(),
            proxy.get_state(),
            self.bounds_of(&node_ref),
        );
        // The role decides whether the element answers at all. A timeout or a dead connection is
        // an error (the caller skips the element, and later reads from the same application fail
        // at once); "no such object" is ordinary and yields an empty role, which the identity
        // check turns into a stale handle.
        let role = match role {
            Ok(r) => r.name().to_string(),
            Err(e) if is_unresponsive(&e) => {
                self.note_hung(&node_ref.bus_name);
                return Err(e.into());
            }
            Err(_) => String::new(),
        };
        Ok(RawFields {
            node_ref,
            role,
            name: name.unwrap_or_default(),
            description: description.ok().filter(|d| !d.is_empty()),
            bounds,
            states: states
                .map(|set| set.iter().map(|s| s.to_static_str().to_string()).collect())
                .unwrap_or_default(),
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

    /// Snapshot from the desktop root. Callers wanting a cheap overview should pass a small
    /// `max_depth` (the MCP tool default is 3) and drill into any `truncated: true` node via
    /// [`Perception::expand`] instead of asking for a large depth up front — see
    /// `docs/COMPUTER_USE.md`-style progressive traversal: a shallow skeleton plus targeted
    /// drill-down costs a small fraction of the tokens a deep upfront walk does on a dense app.
    pub async fn snapshot(&self, max_depth: usize) -> Result<UiNode> {
        let root = self.root().await?;
        let ctx = WalkCtx::default();
        self.walk_node(&ctx, Self::node_ref_of(&root), max_depth)
            .await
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
        let ctx = WalkCtx::default();
        self.walk_node(&ctx, entry.node_ref.clone(), max_depth)
            .await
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
    /// application-defined, not free text worth fuzzy-matching) and optionally `role`. Matches come
    /// back in document order.
    pub async fn find_by_name(&self, name: &str, role: Option<&str>) -> Result<Vec<UiNode>> {
        let root = self.root().await?;
        let ctx = WalkCtx::default();
        Ok(self
            .search_node(&ctx, Self::node_ref_of(&root), name, role, FIND_MAX_DEPTH)
            .await)
    }

    /// The registry's children are applications; everything below is one application's tree, which
    /// is read from its cache when it has one.
    async fn cache_for(&self, ctx: &WalkCtx, bus_name: &str) -> Result<Option<Arc<AppCache>>> {
        if !self.use_cache || bus_name == REGISTRY_BUS {
            return Ok(None);
        }
        let cell = {
            let mut caches = ctx.caches.lock().unwrap_or_else(|p| p.into_inner());
            caches.entry(bus_name.to_string()).or_default().clone()
        };
        match cell.get_or_init(|| self.fetch_cache(bus_name)).await {
            CacheState::Present(c) => Ok(Some(c.clone())),
            CacheState::Absent => Ok(None),
            CacheState::Unresponsive => Err(Error::Zbus(zbus::Error::InputOutput(Arc::new(
                std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("{bus_name} did not answer for its cache"),
                ),
            )))),
        }
    }

    /// One bulk read of `bus_name`'s `org.a11y.atspi.Cache`: every object the application has
    /// registered, with role, name, description, states, parent and child count, in one call. The
    /// current layout is tried first, then the older one (Qt 5 era) that lists children instead of
    /// an index and a count.
    async fn fetch_cache(&self, bus_name: &str) -> CacheState {
        if self.check_not_hung(bus_name).is_err() {
            return CacheState::Unresponsive;
        }
        let _slot = self.slot().await;
        let Ok(builder) =
            CacheProxy::builder(self.connection.connection()).destination(bus_name.to_string())
        else {
            return CacheState::Absent;
        };
        let proxy = builder
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await;
        let Ok(proxy) = proxy else {
            return CacheState::Absent;
        };
        match proxy.get_items().await {
            Ok(items) => return AppCache::from_items(items).into_state(bus_name),
            Err(e) if is_unresponsive(&e) => {
                self.note_hung(bus_name);
                return CacheState::Unresponsive;
            }
            Err(_) => {}
        }
        match proxy.get_legacy_items().await {
            Ok(items) => AppCache::from_legacy(items).into_state(bus_name),
            Err(e) if is_unresponsive(&e) => {
                self.note_hung(bus_name);
                CacheState::Unresponsive
            }
            Err(_) => CacheState::Absent,
        }
    }

    /// How many objects `bus_name` reports in its cache, or `None` when it has no usable cache
    /// (diagnostics and tests).
    pub async fn cache_size(&self, bus_name: &str) -> Option<usize> {
        let ctx = WalkCtx::default();
        match self.cache_for(&ctx, bus_name).await {
            Ok(Some(c)) => Some(c.items.len()),
            _ => None,
        }
    }

    /// One line per object the cache of `bus_name` holds (path, role, name, child count), for
    /// diagnostics and tests; `None` when there is no usable cache.
    pub async fn cache_listing(&self, bus_name: &str) -> Option<Vec<String>> {
        let ctx = WalkCtx::default();
        let cache = self.cache_for(&ctx, bus_name).await.ok()??;
        let mut lines: Vec<String> = cache
            .items
            .iter()
            .map(|((_, path), e)| {
                format!("{path} {} {:?} children={}", e.role, e.name, e.child_count)
            })
            .collect();
        lines.sort();
        Some(lines)
    }

    /// Reads one element and what the caller needs to know of its children, from the application's
    /// cache when it holds this element, and from the element itself otherwise.
    async fn read_node(
        &self,
        ctx: &WalkCtx,
        node: &NodeRef,
        need: Need,
    ) -> Result<(RawFields, Kids)> {
        let cache = self.cache_for(ctx, &node.bus_name).await?;
        let key = (node.bus_name.clone(), node.object_path.clone());
        let entry = cache.as_ref().and_then(|c| c.items.get(&key));
        let fields = match entry {
            Some(e) => {
                self.check_not_hung(&node.bus_name)?;
                let _slot = self.slot().await;
                RawFields {
                    node_ref: node.clone(),
                    role: e.role.clone(),
                    name: e.name.clone(),
                    description: Some(e.description.clone()).filter(|d| !d.is_empty()),
                    bounds: self.bounds_of(node).await,
                    states: e.states.clone(),
                }
            }
            None => {
                let proxy = self
                    .accessible_at(&node.bus_name, &node.object_path)
                    .await?;
                self.fields_of(&proxy).await?
            }
        };
        let kids = match (need, entry) {
            (Need::Nothing, _) => Kids::Unknown,
            (Need::Any, Some(e)) => Kids::Any(e.child_count > 0),
            (Need::List, Some(e)) => match cache.as_ref().and_then(|c| c.children_of(&key, e)) {
                Some(list) => Kids::List(list),
                None => self.live_children(node, need).await,
            },
            (_, None) => self.live_children(node, need).await,
        };
        Ok((fields, kids))
    }

    async fn live_children(&self, node: &NodeRef, need: Need) -> Kids {
        let Ok(proxy) = self.accessible_at(&node.bus_name, &node.object_path).await else {
            return if need == Need::Any {
                Kids::Any(false)
            } else {
                Kids::List(Vec::new())
            };
        };
        let _slot = self.slot().await;
        match proxy.get_children().await {
            Ok(children) if need == Need::Any => Kids::Any(!children.is_empty()),
            Ok(children) => Kids::List(
                children
                    .iter()
                    .filter_map(ref_parts)
                    .map(|(bus_name, object_path)| NodeRef {
                        bus_name,
                        object_path,
                    })
                    .collect(),
            ),
            Err(e) if is_unresponsive(&e) => {
                self.note_hung(&node.bus_name);
                Kids::Unanswered
            }
            Err(_) if need == Need::Any => Kids::Any(false),
            Err(_) => Kids::List(Vec::new()),
        }
    }

    /// Depth-first walk, children read concurrently. `remaining_depth == 0` stops descending —
    /// but unlike a bare "read this node and stop," it still checks whether children exist, so the
    /// returned node can say `truncated: true` and the caller knows `expand_element(handle)` has
    /// more to give it. A child that stopped answering marks its parent `truncated` too.
    fn walk_node<'a>(
        &'a self,
        ctx: &'a WalkCtx,
        node: NodeRef,
        remaining_depth: usize,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<UiNode>> + Send + 'a>> {
        Box::pin(async move {
            let need = if remaining_depth == 0 {
                Need::Any
            } else {
                Need::List
            };
            let (fields, kids) = self.read_node(ctx, &node, need).await?;
            let child_refs = match kids {
                Kids::Any(has_children) => {
                    let truncated = has_children.then_some(true);
                    return Ok(self.finish_node(fields, Vec::new(), truncated));
                }
                Kids::Unanswered => return Ok(self.finish_node(fields, Vec::new(), Some(true))),
                Kids::Unknown => return Ok(self.finish_node(fields, Vec::new(), None)),
                Kids::List(list) => list,
            };
            let walks = child_refs
                .into_iter()
                .map(|child| self.walk_node(ctx, child, remaining_depth - 1));
            let mut children = Vec::new();
            let mut incomplete = false;
            for result in futures_util::future::join_all(walks).await {
                match result {
                    Ok(child_node) => children.push(child_node),
                    // A child that stopped answering is not the same as one that is gone: say that
                    // the list is incomplete, so the caller knows to look again (`truncated`).
                    Err(Error::Zbus(e)) if is_unresponsive(&e) => incomplete = true,
                    // A child that vanished or errors mid-walk is skipped, not fatal.
                    Err(_) => {}
                }
            }
            Ok(self.finish_node(fields, children, incomplete.then_some(true)))
        })
    }

    fn search_node<'a>(
        &'a self,
        ctx: &'a WalkCtx,
        node: NodeRef,
        name: &'a str,
        role: Option<&'a str>,
        remaining_depth: usize,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<UiNode>> + Send + 'a>> {
        Box::pin(async move {
            let need = if remaining_depth == 0 {
                Need::Nothing
            } else {
                Need::List
            };
            let Ok((fields, kids)) = self.read_node(ctx, &node, need).await else {
                return Vec::new();
            };
            let mut out = Vec::new();
            if fields.name == name && role.is_none_or(|r| fields.role == r) {
                out.push(self.finish_node(fields, Vec::new(), None));
            }
            if let Kids::List(list) = kids {
                let searches = list
                    .into_iter()
                    .map(|child| self.search_node(ctx, child, name, role, remaining_depth - 1));
                for found in futures_util::future::join_all(searches).await {
                    out.extend(found);
                }
            }
            out
        })
    }
}

/// What a walk wants to know about an element's children.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Need {
    /// Nothing.
    Nothing,
    /// Only whether there are any.
    Any,
    /// Their addresses, in order.
    List,
}

/// What a read learned about an element's children.
enum Kids {
    /// Not asked.
    Unknown,
    /// Whether there are any.
    Any(bool),
    /// Their addresses, in order.
    List(Vec<NodeRef>),
    /// The application stopped answering.
    Unanswered,
}

/// Per-walk state: each application's cache is read at most once per walk, so a walk sees one
/// consistent table and a later walk sees what changed.
#[derive(Default)]
struct WalkCtx {
    caches:
        std::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::OnceCell<CacheState>>>>,
}

enum CacheState {
    Present(Arc<AppCache>),
    /// The application has no usable `Cache` interface.
    Absent,
    /// The application did not answer.
    Unresponsive,
}

type ObjectKey = (String, String);

struct CacheEntry {
    child_count: i32,
    role: String,
    name: String,
    description: String,
    states: Vec<String>,
    /// The layout that lists children explicitly (Qt 5 era), if that is what the application sent.
    listed_children: Option<Vec<ObjectKey>>,
}

/// One application's registered objects, as `GetItems` returned them.
struct AppCache {
    items: std::collections::HashMap<ObjectKey, CacheEntry>,
    /// children by parent, with their index in it
    by_parent: std::collections::HashMap<ObjectKey, Vec<(i32, ObjectKey)>>,
}

fn key_of(r: &ObjectRefOwned) -> Option<ObjectKey> {
    ref_parts(r)
}

impl AppCache {
    fn from_items(items: Vec<atspi::CacheItem>) -> Self {
        let mut table = std::collections::HashMap::with_capacity(items.len());
        let mut by_parent: std::collections::HashMap<ObjectKey, Vec<(i32, ObjectKey)>> =
            Default::default();
        for it in items {
            let Some(key) = key_of(&it.object) else {
                continue;
            };
            if let Some(parent) = key_of(&it.parent) {
                by_parent
                    .entry(parent)
                    .or_default()
                    .push((it.index, key.clone()));
            }
            table.insert(
                key,
                CacheEntry {
                    child_count: it.children,
                    role: it.role.name().to_string(),
                    // atspi-common names the wire fields the other way round: `short_name` is the
                    // accessible name and `name` the description.
                    name: it.short_name,
                    description: it.name,
                    states: it
                        .states
                        .iter()
                        .map(|s| s.to_static_str().to_string())
                        .collect(),
                    listed_children: None,
                },
            );
        }
        Self {
            items: table,
            by_parent,
        }
    }

    fn from_legacy(items: Vec<atspi::LegacyCacheItem>) -> Self {
        let mut table = std::collections::HashMap::with_capacity(items.len());
        for it in items {
            let Some(key) = key_of(&it.object) else {
                continue;
            };
            let listed: Vec<ObjectKey> = it.children.iter().filter_map(key_of).collect();
            table.insert(
                key,
                CacheEntry {
                    child_count: i32::try_from(listed.len()).unwrap_or(i32::MAX),
                    role: it.role.name().to_string(),
                    name: it.short_name,
                    description: it.name,
                    states: it
                        .states
                        .iter()
                        .map(|s| s.to_static_str().to_string())
                        .collect(),
                    listed_children: Some(listed),
                },
            );
        }
        Self {
            items: table,
            by_parent: Default::default(),
        }
    }

    /// A cache that contradicts itself is not used. Measured: GTK 4 serves a stub holding only the
    /// objects it has already created, with the application root claiming no children while its
    /// window is cached under it. Every object's child count must equal the number of cached
    /// objects naming it as parent, and every cached parent must be cached itself.
    fn is_consistent(&self) -> bool {
        if self.items.is_empty() {
            return false;
        }
        for (key, entry) in &self.items {
            if entry.listed_children.is_some() {
                continue;
            }
            let cached_children = self.by_parent.get(key).map_or(0, Vec::len);
            if usize::try_from(entry.child_count) != Ok(cached_children) {
                return false;
            }
        }
        // A parent that is not cached must be the application's root (whose parent is the
        // registry), so at most one parent key may be missing.
        let missing = self
            .by_parent
            .keys()
            .filter(|k| !self.items.contains_key(*k))
            .count();
        missing <= 1
    }

    fn into_state(self, bus_name: &str) -> CacheState {
        if self.is_consistent() {
            CacheState::Present(Arc::new(self))
        } else {
            tracing::debug!(
                bus = bus_name,
                items = self.items.len(),
                "ignoring an inconsistent accessibility cache"
            );
            CacheState::Absent
        }
    }

    /// The addresses of `key`'s children in order, only if the cache holds all of them: a toolkit
    /// registers objects lazily, so a count that does not match what is cached means "ask the
    /// element".
    fn children_of(&self, key: &ObjectKey, entry: &CacheEntry) -> Option<Vec<NodeRef>> {
        let to_ref = |(bus_name, object_path): &ObjectKey| NodeRef {
            bus_name: bus_name.clone(),
            object_path: object_path.clone(),
        };
        if let Some(listed) = &entry.listed_children {
            return Some(listed.iter().map(to_ref).collect());
        }
        let want = usize::try_from(entry.child_count).ok()?;
        if want == 0 {
            return Some(Vec::new());
        }
        let mut found = self.by_parent.get(key)?.clone();
        if found.len() != want {
            return None;
        }
        found.sort_by_key(|(index, _)| *index);
        if found
            .iter()
            .enumerate()
            .any(|(i, (index, _))| usize::try_from(*index) != Ok(i))
        {
            return None;
        }
        Some(found.iter().map(|(_, k)| to_ref(k)).collect())
    }
}
