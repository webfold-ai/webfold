use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ActError;

/// Result type for the agent-facing surface. Deliberately distinct from `crate::error::Result`
/// (the tree-walk error type): a refusal to act and a failure to observe are different things
/// and a caller must be able to tell them apart.
pub type ActResult<T> = std::result::Result<T, ActError>;
use crate::node::Bounds;

/// Most actions a single burst may carry. Bursts exist for transient UI where a round trip per
/// step is too slow; past this length a plan is better observed between steps.
pub const BURST_MAX_STEPS: usize = 8;

/// Largest scroll one act may request, in wheel notches. Keeps a mistaken delta from becoming a
/// runaway scroll that skips past the content the agent meant to see.
pub const SCROLL_MAX_NOTCHES: i64 = 50;

/// Most keys one chord may name.
pub const MAX_CHORD_KEYS: usize = 8;

/// Identity of the backend that produced an [`Observation`] — the BRIEF's "explicit backend
/// identity" requirement, carried on every single observation rather than being a property of
/// the process that happens to be serving. `uinput_available` is reported because it changes
/// which actions can be offered: on a host where `/dev/uinput` is not writable to this uid,
/// `key`/`scroll`/`drag` are offered but explicitly unsupported rather than silently dropped.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendIdentity {
    pub identity: String,
    pub protocol: String,
    /// Ordered list of the actuation mechanisms this backend can actually use, e.g.
    /// `["atspi-action", "atspi-editable-text", "atspi-selection", "atspi-value"]`.
    pub actuation: Vec<String>,
    pub uinput_available: bool,
}

impl Default for BackendIdentity {
    fn default() -> Self {
        Self {
            identity: "atspi2-cua".to_string(),
            protocol: "at-spi2".to_string(),
            actuation: vec![
                "atspi-action".to_string(),
                "atspi-editable-text".to_string(),
                "atspi-selection".to_string(),
                "atspi-value".to_string(),
            ],
            uinput_available: false,
        }
    }
}

/// The typed operations an agent may choose from. Each one is offered per element only when the
/// backend can really perform it (see [`ActionOffer::supported`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionKind {
    Click,
    Fill,
    Select,
    Key,
    Scroll,
    Expand,
    /// Set the value of the focused element (form input, etc.) to the
    /// supplied text. This is the semantic-`setvalue` action; for
    /// `EditableText` it is implemented via `set_text_contents`, the
    /// same primitive as [`ActionKind::Fill`]. Wire spelling:
    /// `"setvalue"` (matches the `setValue` token in the SWOT doc).
    SetValue,
    /// Perform the element's *default* action — the one a sighted
    /// user would trigger by pressing Enter, or the first action the
    /// platform's accessibility tree names for the element. The
    /// priority order is "click" → "activate" → "press" → "jump" →
    /// "switch" → "toggle" → first-listed; if none match, the
    /// element's action 0 is the fallback. Wire spelling:
    /// `"perform"`.
    Perform,
    /// Press the pointer on this element and release it over another observed element
    /// (`data.to_handle`). Synthesized HID input, so it needs a uinput actuator.
    Drag,
    /// Move keyboard focus to this element through `org.a11y.atspi.Component.grab_focus`. Not HID:
    /// it is an accessibility call. It is the way to put keys on an element, since `key` only
    /// reaches the element that already has focus.
    Focus,
}

impl ActionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ActionKind::Click => "click",
            ActionKind::Fill => "fill",
            ActionKind::Select => "select",
            ActionKind::Key => "key",
            ActionKind::Scroll => "scroll",
            ActionKind::Expand => "expand",
            ActionKind::SetValue => "setvalue",
            ActionKind::Perform => "perform",
            ActionKind::Drag => "drag",
            ActionKind::Focus => "focus",
        }
    }

    /// Parses the wire spelling. An unrecognised kind is an explicit
    /// [`crate::error::ActErrorCode::UnsupportedAction`], never a silent no-op.
    pub fn parse(s: &str) -> ActResult<Self> {
        match s {
            "click" => Ok(ActionKind::Click),
            "fill" => Ok(ActionKind::Fill),
            "select" => Ok(ActionKind::Select),
            "key" => Ok(ActionKind::Key),
            "scroll" => Ok(ActionKind::Scroll),
            "expand" => Ok(ActionKind::Expand),
            "setvalue" | "set_value" | "set-value" => Ok(ActionKind::SetValue),
            "perform" | "perform_action" | "performaction" => Ok(ActionKind::Perform),
            "drag" => Ok(ActionKind::Drag),
            "focus" => Ok(ActionKind::Focus),
            other => Err(ActError::unsupported_action(
                other,
                "kind is not one of click|fill|select|key|scroll|expand|setvalue|perform|drag|focus",
            )),
        }
    }

    /// Whether this kind is carried by synthesized HID events rather than an accessibility
    /// interface. HID kinds act wherever the pointer or focus is, so they get the extra
    /// window-level safety checks in [`crate::session::DesktopSession`].
    pub fn is_hid(self) -> bool {
        matches!(
            self,
            ActionKind::Key | ActionKind::Scroll | ActionKind::Drag
        )
    }
}

/// How hard an act checks its own effect (the Artemis-style verification levels, reduced to what
/// an accessibility tree can show). Wire spellings: `none`, `final`, `strict`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verify {
    /// No check at all. The response says so.
    None,
    /// Read the element back where a readback exists (fill and setvalue). The default: a readback
    /// that disagrees is reported, and a kind with no readback is reported as unverified rather
    /// than as success.
    #[default]
    Final,
    /// Everything `Final` does, and every other kind must show a change on its target element.
    /// An act that cannot be checked at all, or that left the target identical, reports
    /// `passed: false`.
    Strict,
}

/// What the act's own check found. `passed: None` means the check was not possible at this
/// level, which is different from a failed check and is never reported as success.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verification {
    pub level: Verify,
    pub method: String,
    pub passed: Option<bool>,
    pub reason: String,
}

/// One operation offered on one observed element.
///
/// `params` carries the data the backend has already fixed for this offer (for a combo box
/// option: `{"child_index":2,"child_name":"beta"}`) and the shape the agent must supply
/// (for a fill: `{"text":"<string>"}`). It is data, not instructions — the agent still chooses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionOffer {
    pub handle: String,
    pub kind: ActionKind,
    pub role: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub states: Vec<String>,
    /// Real on-screen geometry, or `None` when the object does not implement `Component`.
    /// Never synthesized, never faked from a parent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Bounds>,
    pub supported: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupported_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

impl ActionOffer {
    /// A well-formed offer: supported, with an empty unsupported-reason. Asserted by every
    /// constructor path so `supported: false` can never carry a reason of `None` (which would
    /// read as "unknown failure" to a caller).
    pub fn supported(
        handle: impl Into<String>,
        kind: ActionKind,
        role: impl Into<String>,
        label: impl Into<String>,
        states: Vec<String>,
        bounds: Option<Bounds>,
    ) -> Self {
        Self {
            handle: handle.into(),
            kind,
            role: role.into(),
            label: label.into(),
            value: None,
            states,
            bounds,
            supported: true,
            unsupported_reason: None,
            params: None,
        }
    }

    pub fn unsupported(
        handle: impl Into<String>,
        kind: ActionKind,
        role: impl Into<String>,
        label: impl Into<String>,
        states: Vec<String>,
        bounds: Option<Bounds>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            supported: false,
            unsupported_reason: Some(reason.into()),
            ..Self::supported(handle, kind, role, label, states, bounds)
        }
    }

    pub fn with_params(mut self, params: Value) -> Self {
        self.params = Some(params);
        self
    }

    pub fn with_value(mut self, value: Option<String>) -> Self {
        self.value = value;
        self
    }
}

/// What the agent chose to do. `data` is validated against `kind` by
/// [`ActRequest::validate_data`] before anything is actuated.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Action {
    pub kind: ActionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    /// How hard the act checks its own effect. Absent or `null` on the wire means [`Verify::Final`].
    #[serde(default, deserialize_with = "verify_or_default")]
    pub verify: Verify,
}

/// Reads a verification level, treating an explicit `null` as the default. Serde's `default` only
/// covers an absent key, so without this the faces that deserialize an act directly would refuse
/// `"verify": null` that the shared burst parser accepts.
fn verify_or_default<'de, D>(deserializer: D) -> Result<Verify, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<Verify>::deserialize(deserializer)?.unwrap_or_default())
}

impl Action {
    pub fn new(kind: ActionKind, data: Option<Value>) -> Self {
        Self {
            kind,
            data,
            verify: Verify::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActRequest {
    pub session_id: String,
    pub revision: u64,
    pub handle: String,
    pub action: Action,
}

impl ActRequest {
    /// Pure, bus-free validation of the *shape* of the chosen action's data. The freshness and
    /// scope checks live in [`crate::session::DesktopSession`], which is where the live
    /// identity of a handle is known.
    pub fn validate_data(&self) -> ActResult<()> {
        match self.action.kind {
            ActionKind::Fill => {
                let text = self
                    .action
                    .data
                    .as_ref()
                    .and_then(|d| d.get("text"))
                    .and_then(|t| t.as_str())
                    .ok_or_else(|| {
                        ActError::unsupported_action(
                            self.action.kind.as_str(),
                            "fill requires data.text (string)",
                        )
                    })?;
                if text.is_empty() {
                    return Err(ActError::unsupported_action(
                        "fill",
                        "fill requires a non-empty text (use expand_element/an empty fill is never a no-op)",
                    ));
                }
                Ok(())
            }
            ActionKind::Select => {
                let data = self.action.data.as_ref();
                // A list or combo box takes the index of the child to select; a slider, spin
                // button or scroll bar takes the number to set (`Value` interface).
                let ok = data.is_some_and(|d| {
                    d.get("child_index").and_then(|i| i.as_i64()).is_some()
                        || d.get("value")
                            .and_then(|v| v.as_f64())
                            .is_some_and(f64::is_finite)
                });
                if !ok {
                    return Err(ActError::unsupported_action(
                        "select",
                        "select requires data.child_index (integer) or data.value (number), as offered on the ActionOffer params",
                    ));
                }
                Ok(())
            }
            ActionKind::Scroll => {
                let axis = |key: &str| {
                    self.action
                        .data
                        .as_ref()
                        .and_then(|d| d.get(key))
                        .and_then(|i| i.as_i64())
                };
                let (dy, dx) = (axis("delta_y"), axis("delta_x"));
                if dy.is_none() && dx.is_none() {
                    return Err(ActError::unsupported_action(
                        "scroll",
                        "scroll requires data.delta_y and/or data.delta_x (integer wheel notches, signed; positive is up or right)",
                    ));
                }
                if [dy, dx]
                    .iter()
                    .flatten()
                    // unsigned_abs: i64::abs overflows on i64::MIN, which untrusted JSON can send.
                    .any(|n| n.unsigned_abs() > SCROLL_MAX_NOTCHES as u64)
                {
                    return Err(ActError::unsupported_action(
                        "scroll",
                        format!("scroll is capped at {SCROLL_MAX_NOTCHES} notches per act; scroll again after observing"),
                    ));
                }
                Ok(())
            }
            ActionKind::Key => {
                let ok = self
                    .action
                    .data
                    .as_ref()
                    .and_then(|d| d.get("keys"))
                    .and_then(|k| k.as_array())
                    .is_some_and(|keys| {
                        !keys.is_empty()
                            && keys.len() <= MAX_CHORD_KEYS
                            && keys
                                .iter()
                                .all(|k| k.as_str().is_some_and(|s| !s.trim().is_empty()))
                    });
                if !ok {
                    return Err(ActError::unsupported_action(
                        "key",
                        "key requires data.keys: a non-empty array (at most 8) of key names, e.g. [\"ctrl\", \"s\"]",
                    ));
                }
                Ok(())
            }
            ActionKind::Drag => {
                let ok = self
                    .action
                    .data
                    .as_ref()
                    .and_then(|d| d.get("to_handle"))
                    .and_then(|h| h.as_str())
                    .is_some_and(|h| !h.is_empty());
                if !ok {
                    return Err(ActError::unsupported_action(
                        "drag",
                        "drag requires data.to_handle: the handle of the destination element, from the same observation",
                    ));
                }
                Ok(())
            }
            ActionKind::SetValue => {
                let ok = self
                    .action
                    .data
                    .as_ref()
                    .and_then(|d| d.get("text"))
                    .and_then(|t| t.as_str())
                    .is_some();
                // Empty is allowed: setting a field to "" is how a caller clears it.
                if !ok {
                    return Err(ActError::unsupported_action(
                        "setvalue",
                        "setvalue requires data.text (a string; \"\" clears the field)",
                    ));
                }
                Ok(())
            }
            // click / expand carry no required data; an offer's params, if any, were already fixed
            // by the backend. perform takes its default action from the element itself.
            ActionKind::Click | ActionKind::Expand | ActionKind::Perform | ActionKind::Focus => {
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplicationIdentity {
    pub handle: String,
    pub name: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageIdentity {
    /// `"desktop-root"` — the desktop's analogue of a browser page/session target. Named
    /// explicitly so a consumer written against the shared contract can branch on it instead of
    /// guessing whether it is looking at a browser backend.
    pub kind: String,
    pub applications: Vec<ApplicationIdentity>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Observation {
    pub backend: BackendIdentity,
    pub session_id: String,
    pub revision: u64,
    pub page: PageIdentity,
    /// Flattened text of everything observed, so a text-only decision provider sees the same
    /// content a DOM-backend observation would carry.
    pub text: String,
    pub actions: Vec<ActionOffer>,
}

/// What actually happened, as observed — never "the model said DONE". `evidence` carries the
/// post-actuation read of the acted element; `verification` says what the act's own check
/// concluded at the level the caller asked for.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Effect {
    pub kind: ActionKind,
    pub handle: String,
    /// The interface that carried it out: `"org.a11y.atspi.Action"`, `".EditableText"`, …
    pub mechanism: String,
    pub evidence: Value,
    pub verification: Verification,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActResponse {
    /// A fresh observation taken *after* the effect, at the new revision.
    pub observation: Observation,
    pub effect: Effect,
}

/// A refusal or failure in the wire shape both faces serialize. [`ActError`] itself is not
/// `Serialize`, and a burst reports each step's refusal inside a successful response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireError {
    pub code: String,
    pub message: String,
    pub hint: String,
}

impl From<&ActError> for WireError {
    fn from(err: &ActError) -> Self {
        Self {
            code: err.code.as_str().to_string(),
            message: err.message.clone(),
            hint: err.hint.clone(),
        }
    }
}

/// One step of a burst. `status` is `performed`, `refused` (stopped before any side effect),
/// `failed` (the actuator failed, so a side effect may have happened) or `skipped`; a step after a stop is
/// `skipped` and was never attempted.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BurstStep {
    pub index: usize,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<WireError>,
}

/// A burst's outcome: every step's status, how many were performed, where it stopped if it did,
/// and one fresh observation taken after the last step that ran.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BurstResponse {
    pub steps: Vec<BurstStep>,
    pub performed: usize,
    pub stopped_at: Option<usize>,
    pub observation: Observation,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ActErrorCode;
    use serde_json::json;

    fn fill_request(data: Value) -> ActRequest {
        ActRequest {
            session_id: "s1".into(),
            revision: 1,
            handle: "e0".into(),
            action: Action::new(ActionKind::Fill, Some(data)),
        }
    }

    fn request_of(kind: ActionKind, data: Option<Value>) -> ActRequest {
        ActRequest {
            session_id: "s".into(),
            revision: 0,
            handle: "e".into(),
            action: Action::new(kind, data),
        }
    }

    #[test]
    fn every_kind_round_trips_through_its_wire_spelling() {
        for (wire, kind) in [
            ("click", ActionKind::Click),
            ("fill", ActionKind::Fill),
            ("select", ActionKind::Select),
            ("key", ActionKind::Key),
            ("scroll", ActionKind::Scroll),
            ("expand", ActionKind::Expand),
            ("setvalue", ActionKind::SetValue),
            ("perform", ActionKind::Perform),
            ("drag", ActionKind::Drag),
            ("focus", ActionKind::Focus),
        ] {
            assert_eq!(ActionKind::parse(wire).unwrap(), kind);
            let json = serde_json::to_value(kind).unwrap();
            assert_eq!(json, json!(wire));
            assert_eq!(kind.as_str(), wire);
        }
    }

    #[test]
    fn unknown_kind_is_an_explicit_unsupported_action_not_a_silent_drop() {
        let err = ActionKind::parse("teleport").unwrap_err();
        assert_eq!(err.code, ActErrorCode::UnsupportedAction);
        assert!(err.message.contains("teleport"));
    }

    #[test]
    fn only_key_scroll_and_drag_are_hid_kinds() {
        for kind in [ActionKind::Key, ActionKind::Scroll, ActionKind::Drag] {
            assert!(kind.is_hid(), "{kind:?} should be HID");
        }
        for kind in [
            ActionKind::Click,
            ActionKind::Fill,
            ActionKind::Select,
            ActionKind::Expand,
            ActionKind::SetValue,
            ActionKind::Perform,
            ActionKind::Focus,
        ] {
            assert!(!kind.is_hid(), "{kind:?} should not be HID");
        }
    }

    #[test]
    fn fill_requires_text() {
        assert!(fill_request(json!({ "text": "hello" }))
            .validate_data()
            .is_ok());
        let err = fill_request(json!({})).validate_data().unwrap_err();
        assert_eq!(err.code, ActErrorCode::UnsupportedAction);
        let err = fill_request(json!({ "text": "" }))
            .validate_data()
            .unwrap_err();
        assert_eq!(err.code, ActErrorCode::UnsupportedAction);
        let err = fill_request(json!({ "text": 7 }))
            .validate_data()
            .unwrap_err();
        assert_eq!(err.code, ActErrorCode::UnsupportedAction);
    }

    #[test]
    fn select_requires_child_index_and_scroll_requires_a_delta() {
        let select = request_of(ActionKind::Select, Some(json!({ "child_index": 2 })));
        assert!(select.validate_data().is_ok());
        let err = request_of(ActionKind::Select, Some(json!({ "value": "beta" })))
            .validate_data()
            .unwrap_err();
        assert_eq!(err.code, ActErrorCode::UnsupportedAction);

        let scroll = request_of(ActionKind::Scroll, Some(json!({ "delta_y": -3 })));
        assert!(scroll.validate_data().is_ok());
        assert!(request_of(ActionKind::Scroll, None)
            .validate_data()
            .is_err());
    }

    #[test]
    fn select_also_takes_a_number_for_a_value_widget_and_refuses_anything_else() {
        for ok in [
            json!({ "value": 42 }),
            json!({ "value": 0.5 }),
            json!({ "value": -3.0 }),
        ] {
            assert!(request_of(ActionKind::Select, Some(ok))
                .validate_data()
                .is_ok());
        }
        for bad in [
            json!({ "value": "42" }),
            json!({ "value": null }),
            json!({ "value": true }),
            json!({ "child_index": "2" }),
            json!({}),
        ] {
            assert!(
                request_of(ActionKind::Select, Some(bad.clone()))
                    .validate_data()
                    .is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn scroll_takes_either_axis_and_refuses_runaway_deltas() {
        assert!(
            request_of(ActionKind::Scroll, Some(json!({ "delta_x": 2 })))
                .validate_data()
                .is_ok()
        );
        assert!(request_of(
            ActionKind::Scroll,
            Some(json!({ "delta_y": SCROLL_MAX_NOTCHES }))
        )
        .validate_data()
        .is_ok());
        let err = request_of(
            ActionKind::Scroll,
            Some(json!({ "delta_y": SCROLL_MAX_NOTCHES + 1 })),
        )
        .validate_data()
        .unwrap_err();
        assert_eq!(err.code, ActErrorCode::UnsupportedAction);
        assert!(
            request_of(ActionKind::Scroll, Some(json!({ "delta_y": -100000 })))
                .validate_data()
                .is_err()
        );
    }

    #[test]
    fn key_requires_a_bounded_non_empty_list_of_names() {
        assert!(
            request_of(ActionKind::Key, Some(json!({ "keys": ["ctrl", "s"] })))
                .validate_data()
                .is_ok()
        );
        for bad in [
            json!({}),
            json!({ "keys": [] }),
            json!({ "keys": "ctrl" }),
            json!({ "keys": ["ctrl", ""] }),
            json!({ "keys": [1] }),
            json!({ "keys": vec!["a"; MAX_CHORD_KEYS + 1] }),
        ] {
            let err = request_of(ActionKind::Key, Some(bad.clone()))
                .validate_data()
                .unwrap_err();
            assert_eq!(err.code, ActErrorCode::UnsupportedAction, "{bad}");
        }
    }

    #[test]
    fn drag_requires_a_destination_handle() {
        assert!(
            request_of(ActionKind::Drag, Some(json!({ "to_handle": "e9" })))
                .validate_data()
                .is_ok()
        );
        assert!(
            request_of(ActionKind::Drag, Some(json!({ "to_handle": "" })))
                .validate_data()
                .is_err()
        );
        assert!(request_of(ActionKind::Drag, None).validate_data().is_err());
    }

    #[test]
    fn setvalue_takes_any_string_so_that_an_empty_value_can_clear_a_field() {
        assert!(
            request_of(ActionKind::SetValue, Some(json!({ "text": "x" })))
                .validate_data()
                .is_ok()
        );
        assert!(
            request_of(ActionKind::SetValue, Some(json!({ "text": "" })))
                .validate_data()
                .is_ok(),
            "clearing a field is setvalue with an empty string"
        );
        assert!(request_of(ActionKind::SetValue, Some(json!({ "text": 3 })))
            .validate_data()
            .is_err());
    }

    #[test]
    fn scroll_refuses_i64_min_instead_of_overflowing_on_it() {
        for n in [i64::MIN, i64::MAX] {
            assert!(
                request_of(ActionKind::Scroll, Some(json!({ "delta_y": n })))
                    .validate_data()
                    .is_err(),
                "{n} must be refused"
            );
        }
    }

    #[test]
    fn click_expand_and_perform_need_no_data() {
        for kind in [
            ActionKind::Click,
            ActionKind::Expand,
            ActionKind::Perform,
            ActionKind::Focus,
        ] {
            assert!(request_of(kind, None).validate_data().is_ok(), "{kind:?}");
        }
    }

    #[test]
    fn verify_defaults_to_final_and_parses_from_the_wire() {
        let action: Action = serde_json::from_value(json!({ "kind": "click" })).unwrap();
        assert_eq!(action.verify, Verify::Final);
        let null: Action =
            serde_json::from_value(json!({ "kind": "click", "verify": null })).unwrap();
        assert_eq!(
            null.verify,
            Verify::Final,
            "null means the default on every face"
        );
        for (wire, level) in [
            ("none", Verify::None),
            ("final", Verify::Final),
            ("strict", Verify::Strict),
        ] {
            let action: Action =
                serde_json::from_value(json!({ "kind": "click", "verify": wire })).unwrap();
            assert_eq!(action.verify, level);
        }
        assert!(
            serde_json::from_value::<Action>(json!({ "kind": "click", "verify": "maybe" }))
                .is_err()
        );
    }

    #[test]
    fn unsupported_offer_always_carries_a_reason() {
        let offer = ActionOffer::unsupported(
            "e1",
            ActionKind::Key,
            "text",
            "",
            vec![],
            None,
            "uinput unavailable",
        );
        assert!(!offer.supported);
        assert_eq!(
            offer.unsupported_reason.as_deref(),
            Some("uinput unavailable")
        );
        let json = serde_json::to_value(&offer).unwrap();
        assert_eq!(json["supported"], false);
        assert!(json.get("unsupported_reason").is_some());
    }

    #[test]
    fn supported_offer_omits_the_reason_field_from_the_wire() {
        let offer = ActionOffer::supported(
            "e2",
            ActionKind::Click,
            "push button",
            "Press Me",
            vec!["enabled".into()],
            None,
        );
        let json = serde_json::to_value(&offer).unwrap();
        assert_eq!(json["supported"], true);
        assert!(json.get("unsupported_reason").is_none());
        assert!(
            json.get("bounds").is_none(),
            "missing geometry is omitted, never invented"
        );
    }

    #[test]
    fn observation_serializes_the_shared_contract_field_names() {
        let obs = Observation {
            backend: BackendIdentity::default(),
            session_id: "sess-1".into(),
            revision: 7,
            page: PageIdentity {
                kind: "desktop-root".into(),
                applications: vec![ApplicationIdentity {
                    handle: "e0".into(),
                    name: "fixture_window.py".into(),
                    role: "application".into(),
                }],
            },
            text: "Press Me".into(),
            actions: vec![ActionOffer::supported(
                "e3",
                ActionKind::Click,
                "push button",
                "Press Me",
                vec![],
                None,
            )],
        };
        let json = serde_json::to_value(&obs).unwrap();
        for field in [
            "backend",
            "session_id",
            "revision",
            "page",
            "text",
            "actions",
        ] {
            assert!(json.get(field).is_some(), "missing {field}");
        }
        assert_eq!(json["page"]["kind"], "desktop-root");
        assert_eq!(json["actions"][0]["kind"], "click");
        assert_eq!(json["actions"][0]["handle"], "e3");
    }
}
