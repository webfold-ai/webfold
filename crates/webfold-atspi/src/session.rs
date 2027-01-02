use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};

use crate::actuate::{self, Actuation, HidRequest};
use crate::agent::{
    ActRequest, ActResponse, ActResult, ActionKind, ActionOffer, ApplicationIdentity,
    BackendIdentity, BurstResponse, BurstStep, Effect, Observation, PageIdentity, Verify,
    WireError, BURST_MAX_STEPS,
};
use crate::audit::{AuditEntry, AuditLog, Outcome};
use crate::error::{ActError, ActErrorCode, Error, Result};
use crate::journal::AuditJournal;
use crate::node::{Bounds, NodeRef, UiNode};
use crate::tree::{ApplicationEntry, Perception};
use crate::verify::{self, Snapshot};

/// How many times a check reads an element for its effect to show, and how long it waits between
/// reads. The product bounds the extra wait at about half a second, and only for checks that asked
/// for one.
const SETTLE_ATTEMPTS: u32 = 10;
const SETTLE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

/// Roles that are scroll targets in real desktop toolkits (and that carry a `Component`
/// extents). Scrolling one of these needs synthesized wheel events; anything else is not offered
/// a scroll, because inventing a scroll target the user cannot see would be a fabricated
/// capability.
const SCROLL_ROLES: &[&str] = &[
    "scroll pane",
    "list",
    "list box",
    "table",
    "tree",
    "document frame",
    "panel",
];

/// Roles an agent may drag from: controls whose meaning is a drag (a slider thumb, a splitter, a
/// reorderable row). A drag is never offered on an arbitrary element.
const DRAG_ROLES: &[&str] = &[
    "slider",
    "scroll bar",
    "split pane",
    "list item",
    "tree item",
    "table cell",
    "page tab",
];

/// Something that can synthesize HID events for the actions AT-SPI2 has no interface for.
/// Implemented by the layer that owns a `atspi-perception::uinput` bridge; kept as a trait so this crate
/// never holds a pointer itself and can still be exercised with no uinput at all.
pub trait UinputActuator {
    /// Synthesizes one HID action at the geometry the request carries. Returns the mechanism
    /// string on success, or a human-readable reason on failure.
    fn act(&mut self, request: &HidRequest) -> std::result::Result<String, String>;
}

/// Everything learned about one offered handle at observation time. Kept so `act` can check the
/// caller's choice against what was actually offered — a handle that exists but was not offered
/// this kind is a different failure from a handle that does not exist.
#[derive(Debug, Clone)]
struct OfferRecord {
    kind: ActionKind,
    supported: bool,
    bus_name: String,
}

/// The bus-free half of a session: identity, revision, and the offers currently valid. Split out
/// so every refusal rule can be unit-tested with no bus, no display, and no fixture window.
#[derive(Debug, Clone)]
pub struct Guard {
    pub session_id: String,
    revision: u64,
    /// Exact application names this session is allowed to drive. Empty means "nothing is in
    /// scope" — an empty allowlist is never "everything".
    allowlist: Vec<String>,
    legacy_fragments: bool,
    /// bus name -> application name, filled at observation time for in-scope applications only.
    scope: HashMap<String, String>,
    offers: HashMap<String, Vec<OfferRecord>>,
    /// handle -> the element's address as observed. Read after an act through the address rather
    /// than the identity fingerprint, which an act may legitimately change (see `states_at`).
    node_refs: HashMap<String, NodeRef>,
    ever_offered: HashSet<String>,
    /// Name fragments of elements this session must never offer an action on. Applied when offers
    /// are minted, so a denied element stays visible to the agent as unsupported, with the reason.
    deny: Vec<String>,
}

impl Guard {
    pub fn new(session_id: impl Into<String>, allowlist: Vec<String>) -> Self {
        Self {
            session_id: session_id.into(),
            revision: 0,
            allowlist,
            legacy_fragments: false,
            scope: HashMap::new(),
            offers: HashMap::new(),
            node_refs: HashMap::new(),
            ever_offered: HashSet::new(),
            deny: Vec::new(),
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Discards the current observation: the revision advances and every offer, scope entry and
    /// handle address is forgotten, so any act built on the old observation is refused until the
    /// caller observes again.
    fn invalidate(&mut self) {
        self.revision += 1;
        self.scope.clear();
        self.offers.clear();
        self.node_refs.clear();
    }

    /// The exact application names this session was constructed with, in the order given. A
    /// caller that has to decide whether an existing session is the one it wants compares this
    /// rather than re-deriving scope from a live observation.
    pub fn allowlist(&self) -> &[String] {
        &self.allowlist
    }

    /// The name fragments this session refuses to offer actions on, in the order given.
    pub fn deny(&self) -> &[String] {
        &self.deny
    }

    /// Sets the deny list at construction. See [`Guard::denied`] for how it matches.
    pub fn with_deny(mut self, deny: Vec<String>) -> Self {
        self.deny = deny;
        self
    }

    /// Whether an element with this accessible name is denied by the session's policy. An empty
    /// fragment matches nothing, so a blank entry cannot deny the whole desktop.
    pub fn denied(&self, name: &str) -> bool {
        let lowered = name.to_ascii_lowercase();
        self.deny
            .iter()
            .any(|frag| !frag.is_empty() && lowered.contains(&frag.to_ascii_lowercase()))
    }

    pub fn in_allowlist(&self, app_name: &str) -> bool {
        let lowered = app_name.to_ascii_lowercase();
        self.allowlist.iter().any(|frag| {
            !frag.trim().is_empty()
                && if self.legacy_fragments {
                    lowered.contains(&frag.to_ascii_lowercase())
                } else {
                    lowered == frag.to_ascii_lowercase()
                }
        })
    }

    /// Identity and revision, checked before anything else: an act naming another session, or a
    /// description of the desktop that is not the current one, never reaches an element at all.
    pub fn check_identity(&self, request: &ActRequest) -> ActResult<()> {
        if request.session_id != self.session_id {
            return Err(ActError::cross_session(&request.session_id));
        }
        if request.revision != self.revision {
            return Err(ActError::revision_mismatch(self.revision, request.revision));
        }
        Ok(())
    }

    /// The handle must have been offered *in the current revision*, for *this* action kind.
    /// `ever_offered` is what makes the two refusals distinguishable: a handle from an older
    /// revision is stale, one that was never minted is unknown.
    pub fn check_offer(&self, handle: &str, kind: ActionKind) -> ActResult<()> {
        let Some(records) = self.offers.get(handle) else {
            return Err(if self.ever_offered.contains(handle) {
                ActError::stale_handle(handle)
            } else {
                ActError::unknown_handle(handle)
            });
        };
        let record = records.iter().find(|r| r.kind == kind).ok_or_else(|| {
            ActError::unsupported_action(
                kind.as_str(),
                format!("{handle} was not offered this action kind"),
            )
        })?;
        if !record.supported {
            return Err(ActError::new(
                ActErrorCode::UnsupportedAction,
                format!("{handle} cannot perform {kind:?} on this host"),
                record.hint(),
            ));
        }
        Ok(())
    }

    /// A handle from a real observation is still not enough: it must resolve into an application
    /// this session was pointed at. This is the check that makes it impossible for a live test to
    /// drive the user's own windows.
    /// The address an observed handle was minted for, if this observation offered it.
    pub fn node_ref(&self, handle: &str) -> Option<&NodeRef> {
        self.node_refs.get(handle)
    }

    pub fn check_scope(&self, handle: &str) -> ActResult<()> {
        let Some(records) = self.offers.get(handle) else {
            return Err(ActError::unknown_handle(handle));
        };
        let Some(record) = records.first() else {
            return Err(ActError::unknown_handle(handle));
        };
        match self.scope.get(&record.bus_name) {
            Some(_app) => Ok(()),
            None => Err(ActError::out_of_scope(handle, &record.bus_name)),
        }
    }

    fn record_offer(&mut self, handle: &str, record: OfferRecord) {
        self.offers
            .entry(handle.to_string())
            .or_default()
            .push(record);
        self.ever_offered.insert(handle.to_string());
    }
}

impl OfferRecord {
    fn hint(&self) -> &'static str {
        "this backend reported the action as unsupported for this element; choose another offer"
    }
}

/// The safety gate's decision, made with no bus. `states` are the element's own states, and
/// `window_active` is whether its application has an active window: `None` when that could not be
/// read, which is treated as unsafe. An element with no state data at all skips the showing rule,
/// as the disabled check does, but a key still needs `focused` to be present, so missing data
/// fails closed for keystrokes.
pub fn safety_verdict(
    kind: ActionKind,
    states: &[String],
    window_active: Option<bool>,
) -> std::result::Result<(), &'static str> {
    let has = |state: &str| states.iter().any(|s| s == state);
    // The offer's node is the container that is acted on, for select as for every other kind, so its
    // own showing state is the safety signal. Expand is an observation, never a side effect, and
    // keeps its own refusal.
    let showing_matters = kind != ActionKind::Expand;
    if showing_matters && !states.is_empty() && !has("showing") {
        return Err("the element is not showing on screen");
    }
    if !kind.is_hid() {
        return Ok(());
    }
    if kind == ActionKind::Key && !has("focused") {
        return Err("keys go to the focused widget, and this element is not focused");
    }
    match window_active {
        Some(true) => Ok(()),
        Some(false) => Err(
            "the application has no active window, so synthesized input would land in another window",
        ),
        None => Err(
            "the application's window focus could not be read, so synthesized input is not safe to send",
        ),
    }
}

/// A burst carries between one and [`BURST_MAX_STEPS`] actions. Checked before any step runs, so
/// an oversized burst does nothing rather than doing its first few steps.
pub fn validate_burst_len(len: usize) -> ActResult<()> {
    if len == 0 || len > BURST_MAX_STEPS {
        return Err(ActError::unsupported_action(
            "burst",
            format!("a burst takes 1 to {BURST_MAX_STEPS} actions, got {len}"),
        ));
    }
    Ok(())
}

/// The refusal for a journal write that failed. Nothing was actuated when it is returned: the
/// attempt is written before the side effect, so a failed write stops the act first.
fn journal_failure(err: std::io::Error) -> ActError {
    ActError::journal_unavailable(err)
}

/// Whether `err` is a journal write failure, as built by [`journal_failure`].
fn is_journal_failure(err: &ActError) -> bool {
    err.code == ActErrorCode::JournalUnavailable
}

/// The write-ahead step for one act: the `attempted` record goes to the journal before the side
/// effect. Returns `Ok` without writing when no journal is attached. The caller maps an error
/// with [`journal_failure`].
pub(crate) fn write_ahead(
    journal: Option<&mut AuditJournal>,
    session_id: &str,
    entry: &AuditEntry,
) -> std::io::Result<()> {
    match journal {
        Some(journal) => journal.append(session_id, entry),
        None => Ok(()),
    }
}

/// Whether a burst ends after a step that refused or failed. A journal write failure always ends
/// it, whatever `stop_on_failure` says, because that step's attempt never reached disk.
fn burst_should_stop(stop_on_failure: bool, journal_failed: bool) -> bool {
    stop_on_failure || journal_failed
}

/// The requests of a timed-out burst that were not matched by a performed entry at or after
/// `start_seq`. Each performed entry covers one request with the same handle, so a burst `[A, A]`
/// with one performed `A` leaves the second `A` unperformed. Those steps were not observed to act,
/// so their outcome is recorded as failed.
fn unperformed_requests<'a>(
    entries: impl Iterator<Item = &'a AuditEntry>,
    start_seq: u64,
    requests: &'a [ActRequest],
) -> Vec<&'a ActRequest> {
    let mut performed: HashMap<&'a str, usize> = HashMap::new();
    for e in entries {
        if e.seq >= start_seq && e.outcome == Outcome::Performed {
            *performed.entry(e.handle.as_str()).or_insert(0) += 1;
        }
    }
    requests
        .iter()
        .filter(|request| match performed.get_mut(request.handle.as_str()) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => true,
        })
        .collect()
}

/// Elements whose interfaces are probed at once while building an observation.
const OFFER_CONCURRENCY: usize = 16;

/// An agent-facing desktop session over the accessibility bus: observe the allowlisted
/// applications, offer typed actions on what was really observed, and act on exactly one offered
/// handle at a time with every check made before the side effect happens.
pub struct DesktopSession {
    perception: Perception,
    guard: Guard,
    depth: usize,
    backend: BackendIdentity,
    audit: AuditLog,
    journal: Option<AuditJournal>,
    gate: Option<std::sync::Arc<dyn crate::gate::ActGate>>,
    active_window: Option<std::sync::Arc<dyn crate::gate::ActiveWindow>>,
}

static SESSION_SEQ: AtomicU64 = AtomicU64::new(0);

impl DesktopSession {
    /// Connects to `org.a11y.Bus` and scopes itself to applications whose name matches one of
    /// `allowlist` (case-insensitive). `uinput_available` is reported verbatim in every
    /// observation and decides whether `key`/`scroll`/`drag` offers are supported or explicitly not.
    pub async fn connect(
        allowlist: Vec<String>,
        depth: usize,
        uinput_available: bool,
    ) -> Result<Self> {
        let perception = Perception::connect().await?;
        Ok(Self::with_perception(
            perception,
            allowlist,
            depth,
            uinput_available,
        ))
    }

    /// Like [`DesktopSession::connect`], but on the accessibility bus at `address` rather than the
    /// one the session bus advertises, and with every D-Bus call bounded by `method_timeout`. This
    /// is how a session is pointed at one sandbox Computer's private bus.
    pub async fn connect_address(
        address: &str,
        method_timeout: std::time::Duration,
        allowlist: Vec<String>,
        depth: usize,
        uinput_available: bool,
    ) -> Result<Self> {
        let perception = Perception::connect_address(address, method_timeout).await?;
        Ok(Self::with_perception(
            perception,
            allowlist,
            depth,
            uinput_available,
        ))
    }

    fn with_perception(
        perception: Perception,
        allowlist: Vec<String>,
        depth: usize,
        uinput_available: bool,
    ) -> Self {
        let seq = SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
        let session_id = format!("atspi2-cua-{}-{}", std::process::id(), seq);
        let backend = BackendIdentity {
            uinput_available,
            ..BackendIdentity::default()
        };
        Self {
            perception,
            guard: Guard::new(session_id, allowlist),
            depth: depth.max(1),
            backend,
            audit: AuditLog::new(),
            journal: None,
            gate: None,
            active_window: None,
        }
    }

    /// Lets the window manager's answer stand in for the `active` state a toolkit never reports
    /// (see [`crate::gate::ActiveWindow`]).
    pub fn with_active_window(
        mut self,
        oracle: std::sync::Arc<dyn crate::gate::ActiveWindow>,
    ) -> Self {
        self.active_window = Some(oracle);
        self
    }

    /// Puts every side effect of every act behind `gate` (see [`crate::gate::ActGate`]). Reads
    /// (`observe`) are never gated. Without a gate the session behaves as it always did.
    pub fn with_gate(mut self, gate: std::sync::Arc<dyn crate::gate::ActGate>) -> Self {
        self.gate = Some(gate);
        self
    }

    /// Cubicle compatibility for existing local clients which pass name fragments.
    /// This is deliberately unavailable through DesktopTools.
    pub fn with_legacy_application_fragments(mut self) -> Self {
        self.guard.invalidate();
        self.guard.legacy_fragments = true;
        self
    }

    pub(crate) fn assign_host_identity(&mut self, id: String) {
        self.guard.session_id = id;
    }

    pub fn guard(&self) -> &Guard {
        &self.guard
    }

    pub fn session_id(&self) -> &str {
        &self.guard.session_id
    }

    /// Refuses to offer actions on any element whose name matches one of `deny`. Set before the
    /// first observation; a denied element stays visible to the agent, as unsupported with the reason.
    pub fn with_deny(mut self, deny: Vec<String>) -> Self {
        self.guard.deny = deny;
        self
    }

    /// Attaches a write-ahead journal. Every act then writes an `attempted` record before its
    /// side effect, and the act is refused if that write fails. Without a journal the audit trail
    /// is in memory only, as before.
    pub fn with_journal(mut self, journal: AuditJournal) -> Self {
        self.journal = Some(journal);
        self
    }

    /// Every act attempt against this session, in order, with its outcome and any open incidents.
    pub fn audit(&self) -> &AuditLog {
        &self.audit
    }

    /// A fresh observation of the in-scope applications. Every node that implements an
    /// interface this backend can drive becomes one or more typed offers; a node that cannot be
    /// driven gets an explicitly unsupported offer rather than being hidden, so "the agent could
    /// not see this" and "the agent saw this and could not act on it" stay distinguishable.
    pub async fn observe(&mut self) -> Result<Observation> {
        self.guard.scope.clear();
        self.guard.offers.clear();
        self.guard.node_refs.clear();
        self.guard.revision += 1;

        let apps = self.perception.applications().await?;
        let mut page_apps = Vec::new();
        let mut actions = Vec::new();
        let mut text = String::new();

        let in_scope: Vec<ApplicationEntry> = apps
            .into_iter()
            .filter(|a| self.guard.in_allowlist(&a.name))
            .collect();
        for app in &in_scope {
            self.guard
                .scope
                .insert(app.node_ref.bus_name.clone(), app.name.clone());
            page_apps.push(ApplicationIdentity {
                handle: app.handle.clone(),
                name: app.name.clone(),
                role: app.role.clone(),
            });
            text.push_str(&format!("application {}\n", app.name));
            let Ok(tree) = self.perception.expand(&app.handle, self.depth).await else {
                continue;
            };
            let nodes = flatten(&tree);
            // The interface probing of the elements goes out concurrently (bounded); the results
            // are applied in document order.
            let offered: Vec<Vec<ActionOffer>> = {
                use futures_util::StreamExt;
                let this = &*self;
                futures_util::stream::iter(nodes.iter().copied())
                    .map(|node| this.offer_for(node))
                    .buffered(OFFER_CONCURRENCY)
                    .collect()
                    .await
            };
            for (node, offers) in nodes.into_iter().zip(offered) {
                text.push_str(&format!("{} {:?}\n", node.role, node.name));
                self.guard
                    .node_refs
                    .insert(node.handle.clone(), node.r#ref.clone());
                for offer in offers {
                    self.guard.record_offer(
                        &offer.handle,
                        OfferRecord {
                            kind: offer.kind,
                            supported: offer.supported,
                            bus_name: node.r#ref.bus_name.clone(),
                        },
                    );
                    actions.push(offer);
                }
            }
        }

        Ok(Observation {
            backend: self.backend.clone(),
            session_id: self.guard.session_id.clone(),
            revision: self.guard.revision,
            page: PageIdentity {
                kind: "desktop-root".to_string(),
                applications: page_apps,
            },
            text,
            actions,
        })
    }

    /// The offers for one observed node, derived from the interfaces it really implements.
    async fn offer_for(&self, node: &UiNode) -> Vec<ActionOffer> {
        let caps = actuate::probe(&self.perception, &node.r#ref).await;
        let mut offers = Vec::new();

        if caps.can_click() {
            offers.push(ActionOffer::supported(
                node.handle.clone(),
                ActionKind::Click,
                node.role.clone(),
                node.name.clone(),
                node.states.clone(),
                node.bounds,
            ));
        } else {
            let reason = if caps.actions.is_empty() {
                "element implements no org.a11y.atspi.Action"
            } else {
                "element implements Action but exposes no action"
            };
            offers.push(ActionOffer::unsupported(
                node.handle.clone(),
                ActionKind::Click,
                node.role.clone(),
                node.name.clone(),
                node.states.clone(),
                node.bounds,
                reason,
            ));
        }

        if caps.editable {
            offers.push(
                ActionOffer::supported(
                    node.handle.clone(),
                    ActionKind::Fill,
                    node.role.clone(),
                    node.name.clone(),
                    node.states.clone(),
                    node.bounds,
                )
                .with_params(json!({ "text": "" }))
                .with_value(caps.text.clone()),
            );
        } else if caps.has_text {
            offers.push(
                ActionOffer::unsupported(
                    node.handle.clone(),
                    ActionKind::Fill,
                    node.role.clone(),
                    node.name.clone(),
                    node.states.clone(),
                    node.bounds,
                    "read-only text: implements org.a11y.atspi.Text but not EditableText",
                )
                .with_value(caps.text.clone()),
            );
        }

        // setvalue is the same EditableText write as fill, under the name an agent may reach for
        // when it thinks in terms of a field's value. Offered only where fill is.
        if caps.editable {
            offers.push(
                ActionOffer::supported(
                    node.handle.clone(),
                    ActionKind::SetValue,
                    node.role.clone(),
                    node.name.clone(),
                    node.states.clone(),
                    node.bounds,
                )
                .with_params(json!({ "text": "" }))
                .with_value(caps.text.clone()),
            );
        }

        // perform names the element's default action explicitly. It reaches the same Action
        // interface as click, and reports the action name it used rather than only a index.
        if let Some(default_name) = caps.click_index().and_then(|i| caps.actions.get(i)) {
            offers.push(
                ActionOffer::supported(
                    node.handle.clone(),
                    ActionKind::Perform,
                    node.role.clone(),
                    node.name.clone(),
                    node.states.clone(),
                    node.bounds,
                )
                .with_params(json!({ "action_name": default_name })),
            );
        }

        // Focus moves keyboard focus onto a focusable element, which is what lets a later key act
        // reach it. Offered only where the element is focusable, has geometry (geometry is read
        // from Component, so its presence proves the interface), and is not focused already.
        if node.states.iter().any(|s| s == "focusable")
            && node.bounds.is_some()
            && !node.states.iter().any(|s| s == "focused")
        {
            offers.push(ActionOffer::supported(
                node.handle.clone(),
                ActionKind::Focus,
                node.role.clone(),
                node.name.clone(),
                node.states.clone(),
                node.bounds,
            ));
        }

        for (index, child_name) in &caps.selection_children {
            offers.push(
                ActionOffer::supported(
                    node.handle.clone(),
                    ActionKind::Select,
                    node.role.clone(),
                    node.name.clone(),
                    node.states.clone(),
                    node.bounds,
                )
                .with_params(json!({ "child_index": index, "child_name": child_name }))
                .with_value(Some(child_name.clone())),
            );
        }

        if let Some((min, max)) = caps.value_range {
            offers.push(
                ActionOffer::supported(
                    node.handle.clone(),
                    ActionKind::Select,
                    node.role.clone(),
                    node.name.clone(),
                    node.states.clone(),
                    node.bounds,
                )
                .with_params(
                    json!({ "value": caps.value.unwrap_or(min), "minimum": min, "maximum": max }),
                )
                .with_value(caps.value.map(|v| v.to_string())),
            );
        }

        if node.states.iter().any(|s| s == "focusable") {
            let (supported, reason) = if self.backend.uinput_available {
                (true, None)
            } else {
                (
                    false,
                    Some("key synthesis needs /dev/uinput, not writable by this process"),
                )
            };
            let mut offer = ActionOffer::supported(
                node.handle.clone(),
                ActionKind::Key,
                node.role.clone(),
                node.name.clone(),
                node.states.clone(),
                node.bounds,
            )
            .with_params(json!({ "keys": ["<name>", "..."] }));
            if !supported {
                offer.supported = false;
                offer.unsupported_reason = reason.map(str::to_string);
            }
            offers.push(offer);
        }

        if SCROLL_ROLES.contains(&node.role.as_str())
            || node.states.iter().any(|s| s == "scrollable")
        {
            let (supported, reason) = if self.backend.uinput_available {
                (true, None)
            } else {
                (
                    false,
                    Some("wheel synthesis needs /dev/uinput, not writable by this process"),
                )
            };
            let mut offer = ActionOffer::supported(
                node.handle.clone(),
                ActionKind::Scroll,
                node.role.clone(),
                node.name.clone(),
                node.states.clone(),
                node.bounds,
            );
            if !supported {
                offer.supported = false;
                offer.unsupported_reason = reason.map(str::to_string);
            }
            offers.push(offer);
        }

        if DRAG_ROLES.contains(&node.role.as_str()) && node.bounds.is_some() {
            let (supported, reason) = if self.backend.uinput_available {
                (true, None)
            } else {
                (
                    false,
                    Some("drag synthesis needs /dev/uinput, not writable by this process"),
                )
            };
            let mut offer = ActionOffer::supported(
                node.handle.clone(),
                ActionKind::Drag,
                node.role.clone(),
                node.name.clone(),
                node.states.clone(),
                node.bounds,
            )
            .with_params(
                json!({ "to_handle": "handle of a destination element in this observation" }),
            );
            if !supported {
                offer.supported = false;
                offer.unsupported_reason = reason.map(str::to_string);
            }
            offers.push(offer);
        }

        if node.truncated == Some(true) {
            offers.push(ActionOffer::supported(
                node.handle.clone(),
                ActionKind::Expand,
                node.role.clone(),
                node.name.clone(),
                node.states.clone(),
                node.bounds,
            ));
        }

        if self.guard.denied(&node.name) {
            for offer in &mut offers {
                offer.supported = false;
                offer.unsupported_reason = Some(
                    "denied by this session's policy: the element name matches a deny fragment"
                        .to_string(),
                );
            }
        }

        offers
    }

    /// Acts on exactly one offered handle, capped at `budget`. The cap is a wall-clock budget on
    /// the whole act — guards plus revalidation plus the side effect plus evidence read plus the
    /// post-effect observation. An elapsed budget returns
    /// [`ActErrorCode::ActuationFailed`] with reason "wallclock budget exceeded" rather than
    /// letting a slow bus call wedge an AI agent in the middle of a decision. The elapsed act is
    /// recorded as a failed incident, because the side effect may already have happened.
    ///
    /// A budget of `Duration::MAX` is equivalent to [`Self::act`] and is the production default;
    /// ego-lite passes a finite budget.
    pub async fn act_with_wallclock(
        &mut self,
        request: &ActRequest,
        uinput: Option<&mut (dyn UinputActuator + '_)>,
        budget: std::time::Duration,
    ) -> ActResult<ActResponse> {
        match tokio::time::timeout(budget, self.act(request, uinput)).await {
            Ok(result) => result,
            Err(_elapsed) => {
                let err = ActError::actuation_failed(
                    "wallclock",
                    format!(
                        "act exceeded the {budget:?} budget (handle={}, kind={}); it may have taken effect, so re-observe before acting again",
                        request.handle,
                        request.action.kind.as_str()
                    ),
                );
                self.audit.record_error(
                    request.revision,
                    &request.handle,
                    request.action.kind,
                    &err,
                );
                self.journal_last();
                Err(err)
            }
        }
    }

    /// Runs a burst under the same wall-clock budget as one act. See [`Self::act_burst`].
    pub async fn act_burst_with_wallclock(
        &mut self,
        requests: &[ActRequest],
        uinput: Option<&mut (dyn UinputActuator + '_)>,
        stop_on_failure: bool,
        budget: std::time::Duration,
    ) -> ActResult<BurstResponse> {
        // Entries at or after this seq are the ones this burst wrote.
        let start_seq = self.audit.next_seq();
        match tokio::time::timeout(budget, self.act_burst(requests, uinput, stop_on_failure)).await
        {
            Ok(result) => result,
            Err(_elapsed) => {
                // The future was dropped at an unknown point, so a step may have reached its side
                // effect before its audit entry was written. Only the steps with no performed record
                // are recorded as failed incidents. A step that never ran is then closed by the next
                // performed act, which is the honest record: its outcome was not observed.
                let err = ActError::actuation_failed(
                    "wallclock",
                    format!(
                        "burst exceeded the {budget:?} budget; steps may have taken effect, so re-observe before acting again"
                    ),
                );
                let pending: Vec<(u64, String, ActionKind)> =
                    unperformed_requests(self.audit.entries(), start_seq, requests)
                        .into_iter()
                        .map(|r| (r.revision, r.handle.clone(), r.action.kind))
                        .collect();
                for (revision, handle, kind) in pending {
                    self.audit.record_error(revision, &handle, kind, &err);
                    self.journal_last();
                }
                Err(err)
            }
        }
    }

    /// Acts on exactly one offered handle, then observes the desktop at a new revision.
    ///
    /// Order matters and is deliberate: identity, revision, offer, scope, then the live element's
    /// own freshness re-check — and only then the side effect. Every refusal happens with nothing
    /// actuated, so a rejected act leaves the desktop exactly as it was.
    pub async fn act(
        &mut self,
        request: &ActRequest,
        uinput: Option<&mut (dyn UinputActuator + '_)>,
    ) -> ActResult<ActResponse> {
        let effect = self.perform_step(request, uinput).await?;
        let observation = self
            .observe()
            .await
            .map_err(|e| ActError::actuation_failed("re-observation", e.to_string()))?;
        Ok(ActResponse {
            observation,
            effect,
        })
    }

    /// Runs several acts back to back on one observation, with no observation between them. For
    /// transient UI that would otherwise be gone before the next round trip.
    ///
    /// Every step is pinned to the same revision and passes every per-step check, including the
    /// live freshness re-check, so a step whose element has changed is refused rather than run
    /// blind. `stop_on_failure` ends the burst at the first refusal or failure; the steps after it are
    /// reported `skipped` and never attempted. A single observation is taken at the end.
    pub async fn act_burst(
        &mut self,
        requests: &[ActRequest],
        mut uinput: Option<&mut (dyn UinputActuator + '_)>,
        stop_on_failure: bool,
    ) -> ActResult<BurstResponse> {
        validate_burst_len(requests.len())?;
        let mut steps = Vec::with_capacity(requests.len());
        let mut performed = 0usize;
        let mut stopped_at = None;
        for (index, request) in requests.iter().enumerate() {
            match self.perform_step(request, uinput.as_deref_mut()).await {
                Ok(effect) => {
                    performed += 1;
                    steps.push(BurstStep {
                        index,
                        status: "performed".to_string(),
                        effect: Some(effect),
                        error: None,
                    });
                }
                Err(err) => {
                    // A refusal stopped the step before any side effect; a failure may have had one.
                    // A journal write failure is a refusal too: the attempt never reached disk, so
                    // nothing was actuated, and it stops the burst whatever stop_on_failure says.
                    let journal = is_journal_failure(&err);
                    let status = match err.code {
                        ActErrorCode::ActuationFailed if !journal => "failed",
                        _ => "refused",
                    };
                    steps.push(BurstStep {
                        index,
                        status: status.to_string(),
                        effect: None,
                        error: Some(WireError::from(&err)),
                    });
                    if burst_should_stop(stop_on_failure, journal) {
                        stopped_at = Some(index);
                        break;
                    }
                }
            }
        }
        for index in steps.len()..requests.len() {
            steps.push(BurstStep {
                index,
                status: "skipped".to_string(),
                effect: None,
                error: None,
            });
        }
        let observation = self
            .observe()
            .await
            .map_err(|e| ActError::actuation_failed("re-observation", e.to_string()))?;
        Ok(BurstResponse {
            steps,
            performed,
            stopped_at,
            observation,
        })
    }

    /// One act, recorded in the audit trail whatever its outcome. Shared by [`Self::act`] and each
    /// step of a burst, so every act is audited the same way on every path.
    async fn perform_step(
        &mut self,
        request: &ActRequest,
        uinput: Option<&mut (dyn UinputActuator + '_)>,
    ) -> ActResult<Effect> {
        // Write-ahead: the attempt is on disk before any side effect. It takes the seq the outcome
        // record will take, so the two journal lines for one act share a seq. If the write fails,
        // nothing has been actuated and the act is refused.
        let attempt = AuditEntry {
            seq: self.audit.next_seq(),
            revision: request.revision,
            handle: request.handle.clone(),
            kind: request.action.kind.as_str().to_string(),
            outcome: Outcome::Attempted,
            code: None,
            message: None,
            mechanism: None,
            resolved_by: None,
        };
        write_ahead(self.journal.as_mut(), &self.guard.session_id, &attempt)
            .map_err(journal_failure)?;
        let result = self.act_inner(request, uinput).await;
        match &result {
            Ok(effect) => {
                self.audit.record_performed(
                    request.revision,
                    &request.handle,
                    request.action.kind,
                    &effect.mechanism,
                );
            }
            Err(err) => {
                self.audit.record_error(
                    request.revision,
                    &request.handle,
                    request.action.kind,
                    err,
                );
            }
        }
        self.journal_last();
        result
    }

    /// Appends the most recent in-memory audit entry to the journal, if one is attached. The side
    /// effect has already happened or been refused by the time this runs, so a failed write must not
    /// change the caller's result. It is logged, and the in-memory record is still kept.
    fn journal_last(&mut self) {
        if let Some(journal) = self.journal.as_mut() {
            if let Some(entry) = self.audit.last_entry() {
                if let Err(e) = journal.append(&self.guard.session_id, entry) {
                    tracing::error!(
                        seq = entry.seq,
                        error = %e,
                        "audit journal write failed for an act outcome"
                    );
                }
            }
        }
    }

    /// The checks and the side effect for one act, without the observation that follows an act.
    async fn act_inner(
        &mut self,
        request: &ActRequest,
        uinput: Option<&mut (dyn UinputActuator + '_)>,
    ) -> ActResult<Effect> {
        self.guard.check_identity(request)?;
        request.validate_data()?;
        self.guard
            .check_offer(&request.handle, request.action.kind)?;
        self.guard.check_scope(&request.handle)?;

        // Live freshness: the handle resolved to a real element whose role/name/bounds have not
        // drifted since it was observed. This is the pre-existing IdentityHash check, reused
        // rather than replaced — and it is re-run immediately before the side effect, not once
        // per observation.
        let node = self.revalidate(&request.handle).await?;

        if !node.states.is_empty() && !node.states.iter().any(|s| s == "sensitive") {
            return Err(ActError::disabled_element(&request.handle));
        }
        self.safety_gate(request, &node).await?;

        let kind = request.action.kind;
        let destination = match kind {
            ActionKind::Drag => Some(self.drag_destination(request).await?),
            _ => None,
        };

        let level = request.action.verify;
        let before = match level {
            Verify::Strict => Some(self.snapshot_of(&node.r#ref, &node.states).await),
            _ => None,
        };

        // The side effect, as one future that the gate (if any) decides whether to poll.
        let perception = &self.perception;
        let uinput_available = self.backend.uinput_available;
        let node_ref = &node.r#ref;
        let node_bounds = node.bounds;
        let destination_bounds = destination.as_ref().and_then(|d| d.bounds);
        let data = request.action.data.as_ref();
        let oracle = self.active_window.clone();
        let node_states_are_window = node.role == "frame" || node.role == "window";
        let side_effect: crate::gate::GateFuture<'_> = Box::pin(async move {
            match actuate::perform(perception, node_ref, kind, data, uinput_available).await? {
                Actuation::Done(performed) => Ok(performed),
                Actuation::NeedsUinput { kind, data } => {
                    let actuator = uinput.ok_or_else(|| {
                        ActError::actuation_failed(
                            kind.as_str(),
                            "this action needs synthesized HID events and the session has no uinput actuator",
                        )
                    })?;
                    // A pointer click lands on whatever window is under it, so the fallback
                    // for a Focus the toolkit would not grant needs the same window check as keys.
                    if kind == ActionKind::Focus {
                        // GTK 4 reports every widget's extents with its origin at (0, 0): the
                        // size is real, the position is not. Aiming a pointer at that would hit
                        // whatever is really there, so it is refused.
                        let unplaced = node_bounds.is_none_or(|b| {
                            b.x == 0
                                && b.y == 0
                                && node_ref.object_path != "/org/a11y/atspi/accessible/root"
                                && !node_states_are_window
                        });
                        if unplaced {
                            return Err(ActError::actuation_failed(
                                "focus",
                                "the toolkit refused focus and reports no usable geometry for this element, so it cannot be clicked either",
                            ));
                        }
                        let active =
                            window_is_active(perception, oracle.as_deref(), node_ref).await;
                        if active != Some(true) {
                            return Err(ActError::safety_gate(
                                "focus",
                                "the application has no active window, so a pointer click would land in another window",
                            ));
                        }
                    }
                    let hid = HidRequest {
                        kind,
                        data,
                        from: node_bounds,
                        to: destination_bounds,
                    };
                    let mechanism = actuator
                        .act(&hid)
                        .map_err(|why| ActError::actuation_failed(kind.as_str(), why))?;
                    Ok(actuate::Performed {
                        mechanism,
                        accepted: true,
                        detail: json!({}),
                    })
                }
            }
        });
        let performed = match self.gate.clone() {
            None => side_effect.await?,
            Some(gate) => match gate.permit_and_run(side_effect).await {
                Ok(performed) => performed,
                Err(err) => {
                    if err.code == ActErrorCode::SafetyGate {
                        // A refusal means control may have changed hands: the observation the
                        // agent holds no longer describes the desktop it would act on.
                        self.guard.invalidate();
                    }
                    return Err(err);
                }
            },
        };

        // The verification read happens only when the caller asked for a check. Evidence is read
        // back from the bus after the effect, never inferred from the act's own return value.
        let after = match level {
            Verify::None => None,
            _ => match self.guard.node_ref(&request.handle).cloned() {
                Some(node_ref) => {
                    self.settle_after(&node_ref, before.as_ref(), requested_text(request))
                        .await
                }
                None => None,
            },
        };
        let verification = verify::judge(
            level,
            kind,
            requested_text(request),
            before.as_ref(),
            after.as_ref(),
        );
        Ok(Effect {
            kind,
            handle: request.handle.clone(),
            mechanism: performed.mechanism,
            evidence: self.evidence_for(&request.handle).await,
            verification,
        })
    }

    /// Re-resolves a handle to its live element, mapping each failure onto the agent taxonomy.
    async fn revalidate(&self, handle: &str) -> ActResult<UiNode> {
        match self.perception.resolve_for_action(handle).await {
            Ok(node) => Ok(node),
            Err(Error::StaleRef { handle }) => Err(ActError::stale_handle(&handle)),
            Err(Error::UnknownRef(handle)) => Err(ActError::unknown_handle(&handle)),
            Err(other) => Err(ActError::actuation_failed(
                "revalidation",
                other.to_string(),
            )),
        }
    }

    /// The pre-action safety net. It runs after identity, offer, scope and freshness have passed,
    /// and before any side effect. It refuses what an accessibility-level check cannot see: an
    /// element that is not on screen, and synthesized input that would reach something other than
    /// the element named. Each refusal is a `safety_gate` error with its reason.
    async fn safety_gate(&self, request: &ActRequest, node: &UiNode) -> ActResult<()> {
        let kind = request.action.kind;
        // Only synthesized input cares which window has focus, so only those kinds pay for the
        // window read. Every other kind passes this argument through as "not applicable".
        let window = if kind.is_hid() {
            window_is_active(&self.perception, self.active_window.as_deref(), &node.r#ref).await
        } else {
            Some(true)
        };
        safety_verdict(kind, &node.states, window)
            .map_err(|reason| ActError::safety_gate(&request.handle, reason))
    }

    /// The destination of a drag: a handle from the same observation, in scope, showing, and with
    /// on-screen geometry to drop onto. Checked before the drag begins, so a bad destination costs
    /// nothing.
    async fn drag_destination(&self, request: &ActRequest) -> ActResult<UiNode> {
        let to = request
            .action
            .data
            .as_ref()
            .and_then(|d| d.get("to_handle"))
            .and_then(|h| h.as_str())
            .unwrap_or_default();
        self.guard.check_scope(to)?;
        let node = self.revalidate(to).await?;
        if !node.states.is_empty() && !node.states.iter().any(|s| s == "showing") {
            return Err(ActError::safety_gate(
                to,
                "the drag destination is not showing on screen",
            ));
        }
        if node.bounds.is_none() {
            return Err(ActError::unsupported_action(
                "drag",
                format!("{to} has no on-screen bounds to drop onto"),
            ));
        }
        // A denied element stays observable and unactionable, and dropping onto it is an action on
        // it. The source was checked at offer time; the destination is checked here.
        if self.guard.denied(&node.name) {
            return Err(ActError::safety_gate(
                to,
                "the drag destination matches a deny fragment of this session",
            ));
        }
        Ok(node)
    }

    /// The state and readable content of one element, for the before and after of a check.
    async fn snapshot_of(&self, node: &NodeRef, states: &[String]) -> Snapshot {
        let caps = actuate::probe(&self.perception, node).await;
        Snapshot {
            states: states.to_vec(),
            text: caps.text,
            value: caps.value,
            selection: caps.selected_children,
        }
    }

    /// The element after an act, read live through its address. A check that is looking for an
    /// effect keeps reading, for a short bounded time, until the effect shows: a toolkit can reflect
    /// a state change after the method that caused it has already returned, so one read taken at
    /// that instant can still show the old state. An element that genuinely did not change is still
    /// reported unchanged once the bound runs out.
    async fn settle_after(
        &self,
        node_ref: &NodeRef,
        before: Option<&Snapshot>,
        requested: Option<&str>,
    ) -> Option<Snapshot> {
        let mut last = None;
        for attempt in 0..SETTLE_ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(SETTLE_INTERVAL).await;
            }
            let states = self.perception.states_at(node_ref).await?;
            let snapshot = self.snapshot_of(node_ref, &states).await;
            let effect_shown = match (before, requested) {
                (_, Some(wanted)) => snapshot.text.as_deref() == Some(wanted),
                (Some(before), None) => *before != snapshot,
                (None, None) => true,
            };
            last = Some(snapshot);
            if effect_shown {
                break;
            }
        }
        last
    }

    /// The post-effect read of the acted element: its current role/name/states/geometry and the
    /// interfaces it currently exposes. A click that changed nothing is visible here as an
    /// unchanged state, which is the whole point.
    async fn evidence_for(&self, handle: &str) -> Value {
        let Ok(node) = self.perception.resolve_for_action(handle).await else {
            return json!({ "readable": false, "reason": "element no longer resolves after the action" });
        };
        let caps = actuate::probe(&self.perception, &node.r#ref).await;
        json!({
            "readable": true,
            "element": {
                "role": node.role,
                "name": node.name,
                "states": node.states,
                "bounds": node.bounds,
            },
            "actions_now": caps.actions,
            "text_now": caps.text,
            "selection_now": caps.selection_children.iter().map(|(i, n)| json!({"child_index": i, "name": n})).collect::<Vec<_>>(),
            "value_now": caps.value,
        })
    }
}

/// The text an act asked to write, for a readback. `None` for every kind that writes no text.
fn requested_text(request: &ActRequest) -> Option<&str> {
    request.action.data.as_ref()?.get("text")?.as_str()
}

/// Depth-first flattening of an observed subtree into the nodes offers are derived from. The
/// root itself is included: an application's root frame is a legitimate scroll/key target.
fn flatten(node: &UiNode) -> Vec<&UiNode> {
    let mut out = vec![node];
    for child in &node.children {
        out.extend(flatten(child));
    }
    out
}

/// Maps this crate's pre-existing perception errors onto the agent-facing taxonomy. Used by the
/// MCP layer, which still speaks the older error strings.
pub fn map_perception_error(err: Error) -> ActError {
    match err {
        Error::StaleRef { handle } => ActError::stale_handle(&handle),
        Error::UnknownRef(handle) => ActError::unknown_handle(&handle),
        other => ActError::actuation_failed("perception", other.to_string()),
    }
}

/// Borrow-checker helper: the bounds field is copied into offers, so callers can keep a node
/// around after it has been offered.
pub fn bounds_of(node: &UiNode) -> Option<Bounds> {
    node.bounds
}

/// Whether `node`'s top-level window is the one input goes to: the accessibility `active` state,
/// or, only when `Some(false)` and the application never reports `active` on any of its windows,
/// the window manager's answer (the window with this process and title is the active one).
async fn window_is_active(
    perception: &Perception,
    oracle: Option<&dyn crate::gate::ActiveWindow>,
    node: &NodeRef,
) -> Option<bool> {
    match perception.top_level_window_active(node).await {
        Some(false) => {}
        other => return other,
    }
    let oracle = oracle?;
    let (title, any_reported) = perception.top_level_window_facts(node).await?;
    if any_reported {
        return Some(false);
    }
    let Some(active) = oracle.active_window() else {
        return Some(false);
    };
    let pid = perception.connection_pid(&node.bus_name).await;
    let same_process = matches!((active.pid, pid), (Some(a), Some(b)) if a == b);
    let same_title = match &active.title {
        Some(t) => title.is_empty() || *t == title || t.starts_with(&format!("{title} - ")),
        None => true,
    };
    Some(same_process && same_title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Action;
    use crate::journal::test_support::{FailingSink, RecordingSink};
    use std::sync::{Arc, Mutex};

    #[test]
    fn only_a_journal_write_failure_is_recognised_as_one() {
        let failed = journal_failure(std::io::Error::other("disk full"));
        assert_eq!(failed.code, ActErrorCode::JournalUnavailable);
        assert!(is_journal_failure(&failed));
        assert!(is_journal_failure(&ActError::journal_unavailable(
            "disk full"
        )));
        assert!(!is_journal_failure(&ActError::actuation_failed(
            "wallclock",
            "budget exceeded"
        )));
        assert!(!is_journal_failure(&ActError::actuation_failed(
            "journal",
            "not a write failure"
        )));
    }

    fn guard() -> Guard {
        Guard::new("sess-1", vec!["fixture".to_string()])
    }

    fn seeded() -> Guard {
        let mut g = guard();
        g.scope
            .insert(":1.765".to_string(), "fixture_window.py".to_string());
        g.record_offer(
            "e0",
            OfferRecord {
                kind: ActionKind::Click,
                supported: true,
                bus_name: ":1.765".to_string(),
            },
        );
        g.record_offer(
            "e1",
            OfferRecord {
                kind: ActionKind::Click,
                supported: false,
                bus_name: ":1.765".to_string(),
            },
        );
        g.record_offer(
            "e9",
            OfferRecord {
                kind: ActionKind::Click,
                supported: true,
                bus_name: ":1.999".to_string(),
            },
        );
        g
    }

    fn request(revision: u64, handle: &str, kind: ActionKind) -> ActRequest {
        ActRequest {
            session_id: "sess-1".into(),
            revision,
            handle: handle.into(),
            action: Action::new(kind, None),
        }
    }

    #[test]
    fn an_invalidated_observation_refuses_every_act_built_on_it() {
        let mut g = seeded();
        g.revision = 3;
        let r = request(3, "e0", ActionKind::Click);
        assert!(g.check_identity(&r).is_ok());
        assert!(g.check_offer("e0", ActionKind::Click).is_ok());
        g.invalidate();
        // The old revision no longer matches, and nothing the old observation offered is left.
        assert_eq!(g.revision(), 4);
        assert_eq!(
            g.check_identity(&r).unwrap_err().code,
            ActErrorCode::RevisionMismatch
        );
        assert!(g.check_offer("e0", ActionKind::Click).is_err());
        assert!(g.check_scope("e0").is_err());
        assert!(g.node_ref("e0").is_none());
    }

    #[test]
    fn a_request_from_another_session_is_refused_before_anything_is_touched() {
        let g = seeded();
        let mut r = request(1, "e0", ActionKind::Click);
        r.session_id = "sess-2".into();
        let err = g.check_identity(&r).unwrap_err();
        assert_eq!(err.code, ActErrorCode::CrossSession);
    }

    #[test]
    fn acting_on_a_superseded_revision_is_refused() {
        let mut g = seeded();
        g.revision = 4;
        let err = g
            .check_identity(&request(3, "e0", ActionKind::Click))
            .unwrap_err();
        assert_eq!(err.code, ActErrorCode::RevisionMismatch);
        assert!(g
            .check_identity(&request(4, "e0", ActionKind::Click))
            .is_ok());
    }

    #[test]
    fn an_unknown_handle_and_a_handle_from_an_older_revision_are_different_failures() {
        let mut g = seeded();
        assert_eq!(
            g.check_offer("e404", ActionKind::Click).unwrap_err().code,
            ActErrorCode::UnknownHandle
        );
        // e0 was offered, then the session re-observed and the offers were replaced.
        g.offers.clear();
        assert_eq!(
            g.check_offer("e0", ActionKind::Click).unwrap_err().code,
            ActErrorCode::StaleHandle
        );
    }

    #[test]
    fn a_kind_the_handle_was_not_offered_is_unsupported_not_a_silent_do_nothing() {
        let g = seeded();
        let err = g.check_offer("e0", ActionKind::Fill).unwrap_err();
        assert_eq!(err.code, ActErrorCode::UnsupportedAction);
        assert!(err.message.contains("not offered"));
    }

    #[test]
    fn an_offered_but_unsupported_action_is_refused_with_its_reason() {
        let g = seeded();
        let err = g.check_offer("e1", ActionKind::Click).unwrap_err();
        assert_eq!(err.code, ActErrorCode::UnsupportedAction);
    }

    #[test]
    fn an_in_scope_handle_passes_and_an_out_of_scope_one_does_not() {
        let g = seeded();
        assert!(g.check_scope("e0").is_ok());
        let err = g.check_scope("e9").unwrap_err();
        assert_eq!(err.code, ActErrorCode::OutOfScope);
        assert!(err.message.contains(":1.999"));
    }

    #[test]
    fn the_allowlist_matches_case_insensitively_and_an_empty_one_matches_nothing() {
        let g = guard();
        assert!(g.in_allowlist("FIXTURE"));
        assert!(!g.in_allowlist("FIXTURE_window.py"));
        let mut old = guard();
        old.legacy_fragments = true;
        assert!(old.in_allowlist("FIXTURE_window.py"));
        assert!(!Guard::new("s", vec![" ".into()]).in_allowlist(" "));
        assert!(!g.in_allowlist("thunderbird"));
        let none = Guard::new("s", vec![]);
        assert!(!none.in_allowlist("fixture_window.py"));
    }

    #[test]
    fn the_deny_list_matches_case_insensitively_and_a_blank_fragment_denies_nothing() {
        let g = guard().with_deny(vec!["Quit".to_string()]);
        assert!(g.denied("Quit Now"));
        assert!(g.denied("quit"));
        assert!(!g.denied("Save"));
        let blank = guard().with_deny(vec![String::new()]);
        assert!(!blank.denied("anything at all"));
        assert!(!guard().denied("Quit"), "no deny list denies nothing");
    }

    fn states(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn an_element_that_is_not_showing_is_refused_for_every_kind() {
        let hidden = states(&["enabled", "sensitive"]);
        for kind in [ActionKind::Click, ActionKind::Fill, ActionKind::Scroll] {
            assert_eq!(
                safety_verdict(kind, &hidden, Some(true)),
                Err("the element is not showing on screen"),
                "{kind:?}"
            );
        }
        assert!(safety_verdict(
            ActionKind::Click,
            &states(&["showing", "sensitive"]),
            Some(true)
        )
        .is_ok());
    }

    #[test]
    fn select_is_gated_on_its_container_being_showing_like_any_other_act() {
        // The Select offer is minted on the container that implements Selection, and that container
        // is what gets acted on, so an off-screen container must be refused.
        let hidden = states(&["enabled", "sensitive", "selectable"]);
        assert!(safety_verdict(ActionKind::Select, &hidden, Some(true)).is_err());
        let shown = states(&["enabled", "sensitive", "showing"]);
        assert!(safety_verdict(ActionKind::Select, &shown, Some(true)).is_ok());
    }

    #[test]
    fn missing_state_data_skips_the_showing_rule_but_never_the_focus_rule_for_keys() {
        assert!(safety_verdict(ActionKind::Click, &[], Some(true)).is_ok());
        assert!(
            safety_verdict(ActionKind::Key, &[], Some(true)).is_err(),
            "a key with no focus evidence must fail closed"
        );
    }

    #[test]
    fn a_key_needs_its_target_focused_and_an_active_window() {
        let focused = states(&["showing", "focused", "focusable"]);
        assert!(safety_verdict(ActionKind::Key, &focused, Some(true)).is_ok());
        let unfocused = states(&["showing", "focusable"]);
        assert_eq!(
            safety_verdict(ActionKind::Key, &unfocused, Some(true)),
            Err("keys go to the focused widget, and this element is not focused")
        );
        assert!(safety_verdict(ActionKind::Key, &focused, Some(false)).is_err());
    }

    #[test]
    fn a_wheel_or_drag_needs_an_active_window_and_an_unreadable_one_is_unsafe() {
        let showing = states(&["showing", "scrollable"]);
        for kind in [ActionKind::Scroll, ActionKind::Drag] {
            assert!(
                safety_verdict(kind, &showing, Some(true)).is_ok(),
                "{kind:?}"
            );
            assert!(
                safety_verdict(kind, &showing, Some(false)).is_err(),
                "{kind:?}"
            );
            assert!(safety_verdict(kind, &showing, None).is_err(), "{kind:?}");
        }
    }

    #[test]
    fn an_accessibility_action_does_not_depend_on_which_window_has_focus() {
        let showing = states(&["showing", "sensitive"]);
        for kind in [ActionKind::Click, ActionKind::Perform, ActionKind::Fill] {
            assert!(
                safety_verdict(kind, &showing, Some(false)).is_ok(),
                "{kind:?}"
            );
            assert!(safety_verdict(kind, &showing, None).is_ok(), "{kind:?}");
        }
    }

    #[test]
    fn write_ahead_without_a_journal_writes_nothing_and_succeeds() {
        assert!(write_ahead(None, "sess-1", &attempted(0, "e0")).is_ok());
    }

    #[test]
    fn a_failed_write_ahead_is_a_journal_refusal() {
        let mut journal = AuditJournal::with_sink(Box::new(FailingSink));
        let err = write_ahead(Some(&mut journal), "sess-1", &attempted(0, "e0")).unwrap_err();
        let refusal = journal_failure(err);
        assert_eq!(refusal.code, ActErrorCode::JournalUnavailable);
        assert!(is_journal_failure(&refusal));
    }

    #[test]
    fn write_ahead_writes_exactly_one_attempted_line() {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let mut journal = AuditJournal::with_sink(Box::new(RecordingSink(bytes.clone())));
        write_ahead(Some(&mut journal), "sess-1", &attempted(0, "e0")).unwrap();
        let text = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.contains("attempted"), "{text}");
    }

    #[test]
    fn a_burst_stops_on_a_failure_only_when_asked_or_when_the_journal_failed() {
        assert!(!burst_should_stop(false, false));
        assert!(burst_should_stop(true, false));
        assert!(burst_should_stop(false, true));
        assert!(burst_should_stop(true, true));
    }

    #[test]
    fn a_timed_out_burst_fails_only_the_steps_that_did_not_perform() {
        let requests = [
            request(1, "e0", ActionKind::Click),
            request(1, "e1", ActionKind::Click),
            request(1, "e2", ActionKind::Click),
        ];
        let entries = [
            // Before the burst started: does not count for e0.
            outcome_entry(0, "e0", Outcome::Performed),
            // Inside the burst: e1 performed, so it is not failed.
            outcome_entry(2, "e1", Outcome::Performed),
            outcome_entry(3, "e2", Outcome::Failed),
            outcome_entry(4, "e0", Outcome::Failed),
            outcome_entry(5, "e1", Outcome::Failed),
        ];
        let pending = unperformed_requests(entries.iter(), 2, &requests);
        let handles: Vec<&str> = pending.iter().map(|r| r.handle.as_str()).collect();
        assert_eq!(handles, vec!["e0", "e2"]);
    }

    #[test]
    fn a_repeated_handle_with_one_performed_entry_leaves_one_unperformed_request() {
        let requests = [
            request(1, "e0", ActionKind::Click),
            request(1, "e0", ActionKind::Click),
        ];
        let entries = [outcome_entry(2, "e0", Outcome::Performed)];
        let pending = unperformed_requests(entries.iter(), 2, &requests);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].handle, "e0");
        assert!(std::ptr::eq(pending[0], &requests[1]));
    }

    #[test]
    fn with_no_entries_every_step_of_a_timed_out_burst_is_unperformed() {
        let requests = [
            request(1, "e0", ActionKind::Click),
            request(1, "e1", ActionKind::Click),
        ];
        let pending = unperformed_requests(std::iter::empty(), 0, &requests);
        assert_eq!(pending.len(), 2);
    }

    fn attempted(seq: u64, handle: &str) -> AuditEntry {
        outcome_entry(seq, handle, Outcome::Attempted)
    }

    fn outcome_entry(seq: u64, handle: &str, outcome: Outcome) -> AuditEntry {
        AuditEntry {
            seq,
            revision: 1,
            handle: handle.to_string(),
            kind: "click".to_string(),
            outcome,
            code: None,
            message: None,
            mechanism: None,
            resolved_by: None,
        }
    }

    #[test]
    fn a_burst_takes_between_one_and_the_maximum_steps() {
        assert!(validate_burst_len(0).is_err());
        assert!(validate_burst_len(1).is_ok());
        assert!(validate_burst_len(BURST_MAX_STEPS).is_ok());
        let err = validate_burst_len(BURST_MAX_STEPS + 1).unwrap_err();
        assert_eq!(err.code, ActErrorCode::UnsupportedAction);
    }

    #[test]
    fn requested_text_is_read_only_for_kinds_that_carry_text() {
        let fill = ActRequest {
            session_id: "s".into(),
            revision: 0,
            handle: "e".into(),
            action: Action::new(ActionKind::Fill, Some(json!({ "text": "hi" }))),
        };
        assert_eq!(requested_text(&fill), Some("hi"));
        assert_eq!(requested_text(&request(0, "e", ActionKind::Click)), None);
    }

    #[test]
    fn flatten_includes_the_root_and_every_descendant() {
        let leaf = UiNode {
            handle: "e2".into(),
            r#ref: crate::node::NodeRef {
                bus_name: ":1.0".into(),
                object_path: "/2".into(),
            },
            role: "label".into(),
            name: "status".into(),
            description: None,
            bounds: None,
            states: vec![],
            children: vec![],
            truncated: None,
        };
        let root = UiNode {
            handle: "e0".into(),
            r#ref: crate::node::NodeRef {
                bus_name: ":1.0".into(),
                object_path: "/0".into(),
            },
            role: "frame".into(),
            name: "win".into(),
            description: None,
            bounds: None,
            states: vec![],
            children: vec![leaf],
            truncated: None,
        };
        let flat = flatten(&root);
        assert_eq!(flat.len(), 2);
        assert_eq!(flat[0].handle, "e0");
        assert_eq!(flat[1].handle, "e2");
    }

    #[test]
    fn perception_errors_map_onto_the_agent_taxonomy() {
        assert_eq!(
            map_perception_error(Error::StaleRef {
                handle: "e1".into()
            })
            .code,
            ActErrorCode::StaleHandle
        );
        assert_eq!(
            map_perception_error(Error::UnknownRef("e1".into())).code,
            ActErrorCode::UnknownHandle
        );
    }
}
