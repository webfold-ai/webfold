use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ActError;

/// Result type for the agent-facing surface. Deliberately distinct from `crate::error::Result`
/// (the tree-walk error type): a refusal to act and a failure to observe are different things
/// and a caller must be able to tell them apart.
pub type ActResult<T> = std::result::Result<T, ActError>;
use crate::node::Bounds;

/// Identity of the backend that produced an [`Observation`] — the BRIEF's "explicit backend
/// identity" requirement, carried on every single observation rather than being a property of
/// the process that happens to be serving. `uinput_available` is reported because it changes
/// which actions can be offered: on a host where `/dev/uinput` is not writable to this uid,
/// `key`/`scroll` are offered but explicitly unsupported rather than silently dropped.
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

/// The typed operations an agent may choose from. These are the BRIEF's five kinds; each one is
/// offered per element only when the backend can really perform it (see
/// [`ActionOffer::supported`]).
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
            other => Err(ActError::unsupported_action(
                other,
                "kind is not one of click|fill|select|key|scroll|expand",
            )),
        }
    }
}

/// One operation offered on one observed element.
///
/// `params` carries the data the backend has already fixed for this offer (for a combo box
/// option: `{"child_index":2,"child_name":"beta"}`) and the shape the agent must supply
/// (for a fill: `{"text":"<string>"}`). It is data, not instructions — the agent still chooses.
#[derive(Debug, Clone, Serialize, Deserialize)]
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
                let ok = self
                    .action
                    .data
                    .as_ref()
                    .is_some_and(|d| d.get("child_index").and_then(|i| i.as_i64()).is_some());
                if !ok {
                    return Err(ActError::unsupported_action(
                        "select",
                        "select requires data.child_index (integer), as offered on the ActionOffer params",
                    ));
                }
                Ok(())
            }
            ActionKind::Scroll => {
                let ok = self
                    .action
                    .data
                    .as_ref()
                    .is_some_and(|d| d.get("delta_y").and_then(|i| i.as_i64()).is_some());
                if !ok {
                    return Err(ActError::unsupported_action(
                        "scroll",
                        "scroll requires data.delta_y (integer, signed)",
                    ));
                }
                Ok(())
            }
            // click / key / expand carry no required data; an offer's params, if any, were
            // already fixed by the backend.
            ActionKind::Click | ActionKind::Key | ActionKind::Expand => Ok(()),
            // setvalue and perform carry no extra data; the offer's existing
            // params (text, default action) are read by the actuator.
            ActionKind::SetValue | ActionKind::Perform => Ok(()),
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
/// post-actuation read of the acted element and of the subtree it lives in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Effect {
    pub kind: ActionKind,
    pub handle: String,
    /// The interface that carried it out: `"org.a11y.atspi.Action"`, `".EditableText"`, …
    pub mechanism: String,
    pub evidence: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActResponse {
    /// A fresh observation taken *after* the effect, at the new revision.
    pub observation: Observation,
    pub effect: Effect,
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
            action: Action {
                kind: ActionKind::Fill,
                data: Some(data),
            },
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
    fn select_requires_child_index_and_scroll_requires_delta_y() {
        let select = ActRequest {
            session_id: "s1".into(),
            revision: 1,
            handle: "e0".into(),
            action: Action {
                kind: ActionKind::Select,
                data: Some(json!({ "child_index": 2 })),
            },
        };
        assert!(select.validate_data().is_ok());
        let err = ActRequest {
            action: Action {
                kind: ActionKind::Select,
                data: Some(json!({ "value": "beta" })),
            },
            ..select.clone()
        }
        .validate_data()
        .unwrap_err();
        assert_eq!(err.code, ActErrorCode::UnsupportedAction);

        let scroll = ActRequest {
            action: Action {
                kind: ActionKind::Scroll,
                data: Some(json!({ "delta_y": -3 })),
            },
            ..select
        };
        assert!(scroll.validate_data().is_ok());
        assert!(ActRequest {
            action: Action {
                kind: ActionKind::Scroll,
                data: None
            },
            ..scroll
        }
        .validate_data()
        .is_err());
    }

    #[test]
    fn click_key_expand_need_no_data() {
        for kind in [ActionKind::Click, ActionKind::Key, ActionKind::Expand] {
            let r = ActRequest {
                session_id: "s".into(),
                revision: 0,
                handle: "e".into(),
                action: Action { kind, data: None },
            };
            assert!(r.validate_data().is_ok(), "{kind:?} should need no data");
        }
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
