use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};

use crate::actuate::{self, Actuation};
use crate::agent::{
    ActRequest, ActResponse, ActResult, ActionKind, ActionOffer, ApplicationIdentity,
    BackendIdentity, Effect, Observation, PageIdentity,
};
use crate::error::{ActError, ActErrorCode, Error, Result};
use crate::node::{Bounds, UiNode};
use crate::tree::{ApplicationEntry, Perception};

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

/// Something that can synthesize HID events for the actions AT-SPI2 has no interface for.
/// Implemented by the layer that owns a `uinput-action` pointer/keyboard; kept as a trait so
/// this crate never holds a pointer itself and can still be exercised with no uinput at all.
pub trait UinputActuator {
    /// Returns the mechanism string on success, or a human-readable reason on failure.
    fn act(
        &mut self,
        kind: ActionKind,
        data: Option<&Value>,
    ) -> std::result::Result<String, String>;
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
    /// Application-name fragments this session is allowed to drive. Empty means "nothing is in
    /// scope" — an empty allowlist is never "everything".
    allowlist: Vec<String>,
    /// bus name -> application name, filled at observation time for in-scope applications only.
    scope: HashMap<String, String>,
    offers: HashMap<String, Vec<OfferRecord>>,
    ever_offered: HashSet<String>,
}

impl Guard {
    pub fn new(session_id: impl Into<String>, allowlist: Vec<String>) -> Self {
        Self {
            session_id: session_id.into(),
            revision: 0,
            allowlist,
            scope: HashMap::new(),
            offers: HashMap::new(),
            ever_offered: HashSet::new(),
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The application-name fragments this session was constructed with, in the order given. A
    /// caller that has to decide whether an existing session is the one it wants compares this
    /// rather than re-deriving scope from a live observation.
    pub fn allowlist(&self) -> &[String] {
        &self.allowlist
    }

    pub fn in_allowlist(&self, app_name: &str) -> bool {
        let lowered = app_name.to_ascii_lowercase();
        self.allowlist
            .iter()
            .any(|frag| lowered.contains(&frag.to_ascii_lowercase()))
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

/// An agent-facing desktop session over the accessibility bus: observe the allowlisted
/// applications, offer typed actions on what was really observed, and act on exactly one offered
/// handle at a time with every check made before the side effect happens.
pub struct DesktopSession {
    perception: Perception,
    guard: Guard,
    depth: usize,
    backend: BackendIdentity,
}

static SESSION_SEQ: AtomicU64 = AtomicU64::new(0);

impl DesktopSession {
    /// Connects to `org.a11y.Bus` and scopes itself to applications whose name contains one of
    /// `allowlist` (case-insensitive). `uinput_available` is reported verbatim in every
    /// observation and decides whether `key`/`scroll` offers are supported or explicitly not.
    pub async fn connect(
        allowlist: Vec<String>,
        depth: usize,
        uinput_available: bool,
    ) -> Result<Self> {
        let perception = Perception::connect().await?;
        let seq = SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
        let session_id = format!("atspi2-cua-{}-{}", std::process::id(), seq);
        let backend = BackendIdentity {
            uinput_available,
            ..BackendIdentity::default()
        };
        Ok(Self {
            perception,
            guard: Guard::new(session_id, allowlist),
            depth: depth.max(1),
            backend,
        })
    }

    pub fn guard(&self) -> &Guard {
        &self.guard
    }

    pub fn session_id(&self) -> &str {
        &self.guard.session_id
    }

    /// A fresh observation of the in-scope applications. Every node that implements an
    /// interface this backend can drive becomes one or more typed offers; a node that cannot be
    /// driven gets an explicitly unsupported offer rather than being hidden, so "the agent could
    /// not see this" and "the agent saw this and could not act on it" stay distinguishable.
    pub async fn observe(&mut self) -> Result<Observation> {
        self.guard.scope.clear();
        self.guard.offers.clear();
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
            for node in flatten(&tree) {
                text.push_str(&format!("{} {:?}\n", node.role, node.name));
                let offers = self.offer_for(node).await;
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
            );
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

        offers
    }

    /// Acts on exactly one offered handle, capped at `budget`. The cap is a wall-clock budget on
    /// the whole act — guards plus revalidation plus the side effect plus evidence read plus the
    /// post-effect observation. An elapsed budget returns
    /// [`ActErrorCode::ActuationFailed`] with reason "wallclock budget exceeded" rather than
    /// letting a slow bus call wedge an AI agent in the middle of a decision.
    ///
    /// A budget of `Duration::MAX` is equivalent to [`Self::act`] and is the production default;
    /// ego-lite passes a finite budget.
    pub async fn act_with_wallclock(
        &mut self,
        request: &ActRequest,
        uinput: Option<&mut dyn UinputActuator>,
        budget: std::time::Duration,
    ) -> ActResult<ActResponse> {
        match tokio::time::timeout(budget, self.act(request, uinput)).await {
            Ok(result) => result,
            Err(_elapsed) => Err(ActError::actuation_failed(
                "wallclock",
                format!(
                    "act exceeded the {budget:?} budget (handle={}, kind={})",
                    request.handle,
                    request.action.kind.as_str()
                ),
            )),
        }
    }

    /// Acts on exactly one offered handle.
    ///
    /// Order matters and is deliberate: identity, revision, offer, scope, then the live element's
    /// own freshness re-check — and only then the side effect. Every refusal below happens with
    /// nothing actuated, so a rejected act leaves the desktop exactly as it was.
    pub async fn act(
        &mut self,
        request: &ActRequest,
        uinput: Option<&mut dyn UinputActuator>,
    ) -> ActResult<ActResponse> {
        self.guard.check_identity(request)?;
        request.validate_data()?;
        self.guard
            .check_offer(&request.handle, request.action.kind)?;
        self.guard.check_scope(&request.handle)?;

        // Live freshness: the handle resolved to a real element whose role/name/bounds have not
        // drifted since it was observed. This is the pre-existing IdentityHash check, reused
        // rather than replaced — and it is re-run immediately before the side effect, not once
        // per observation.
        let node = match self.perception.resolve_for_action(&request.handle).await {
            Ok(node) => node,
            Err(Error::StaleRef { handle }) => return Err(ActError::stale_handle(&handle)),
            Err(Error::UnknownRef(handle)) => return Err(ActError::unknown_handle(&handle)),
            Err(other) => {
                return Err(ActError::actuation_failed(
                    "revalidation",
                    other.to_string(),
                ))
            }
        };

        if !node.states.is_empty() && !node.states.iter().any(|s| s == "sensitive") {
            return Err(ActError::disabled_element(&request.handle));
        }

        let performed = match actuate::perform(
            &self.perception,
            &node.r#ref,
            request.action.kind,
            request.action.data.as_ref(),
            self.backend.uinput_available,
        )
        .await?
        {
            Actuation::Done(performed) => performed,
            Actuation::NeedsUinput { kind, data } => {
                let actuator = uinput.ok_or_else(|| {
                    ActError::actuation_failed(
                        kind.as_str(),
                        "this action needs synthesized HID events and the session has no uinput actuator",
                    )
                })?;
                let mechanism = actuator
                    .act(kind, data.as_ref())
                    .map_err(|why| ActError::actuation_failed(kind.as_str(), why))?;
                actuate::Performed {
                    mechanism,
                    accepted: true,
                    detail: json!({}),
                }
            }
        };

        // Evidence is read back from the bus after the effect, never inferred from the act's own
        // return value, and the returned observation is a fresh one at a new revision.
        let evidence = self.evidence_for(&request.handle).await;
        let observation = self
            .observe()
            .await
            .map_err(|e| ActError::actuation_failed("re-observation", e.to_string()))?;

        Ok(ActResponse {
            observation,
            effect: Effect {
                kind: request.action.kind,
                handle: request.handle.clone(),
                mechanism: performed.mechanism,
                evidence,
            },
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Action;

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
            action: Action { kind, data: None },
        }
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
        assert!(g.in_allowlist("FIXTURE_window.py"));
        assert!(!g.in_allowlist("thunderbird"));
        let none = Guard::new("s", vec![]);
        assert!(!none.in_allowlist("fixture_window.py"));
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
