//! The JSON shapes a burst and a verification level take on the wire, parsed in one place.
//!
//! Every face (the MCP server, `cua-adapter`, `atspi-ego-lite`) reads a burst the same way, so a
//! request that one accepts, they all accept, and a request one refuses gets the same code and
//! hint everywhere. Pure: no bus, no session.

use serde_json::Value;

use crate::agent::{ActRequest, ActResult, Action, ActionKind, Verify};
use crate::error::ActError;

/// Reads a verification level. Absent or `null` means the default, `final`. Anything else must be
/// one of `none`, `final`, `strict`.
pub fn verify_from_json(value: Option<&Value>) -> ActResult<Verify> {
    match value {
        None | Some(Value::Null) => Ok(Verify::default()),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| {
            ActError::unsupported_action(
                "verify",
                format!("verify must be one of none|final|strict: {e}"),
            )
        }),
    }
}

/// Reads a burst: `{"session_id", "revision", "actions": [{"handle", "kind", "data"?, "verify"?}],
/// "stop_on_failure"?}`. Returns one [`ActRequest`] per step, all pinned to the same session and
/// revision, and whether the burst stops at its first refusal (default true).
///
/// The length bound is not checked here: [`crate::session::DesktopSession::act_burst`] owns that
/// rule, so the refusal is the same whichever way a burst arrives.
pub fn burst_requests_from_json(value: &Value) -> ActResult<(Vec<ActRequest>, bool)> {
    let session_id = value
        .get("session_id")
        .and_then(Value::as_str)
        .ok_or_else(|| ActError::unsupported_action("burst", "missing session_id"))?;
    let revision = value
        .get("revision")
        .and_then(Value::as_u64)
        .ok_or_else(|| ActError::unsupported_action("burst", "missing revision"))?;
    let steps = value
        .get("actions")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ActError::unsupported_action("burst", "missing actions: an array of 1 to 8 steps")
        })?;
    let stop_on_failure = value
        .get("stop_on_failure")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let mut requests = Vec::with_capacity(steps.len());
    for step in steps {
        let handle = step
            .get("handle")
            .and_then(Value::as_str)
            .ok_or_else(|| ActError::unsupported_action("burst", "each step needs a handle"))?;
        let kind = ActionKind::parse(
            step.get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| ActError::unsupported_action("burst", "each step needs a kind"))?,
        )?;
        requests.push(ActRequest {
            session_id: session_id.to_string(),
            revision,
            handle: handle.to_string(),
            action: Action {
                kind,
                data: step.get("data").cloned(),
                verify: verify_from_json(step.get("verify"))?,
            },
        });
    }
    Ok((requests, stop_on_failure))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ActErrorCode;
    use serde_json::json;

    #[test]
    fn a_burst_shares_its_session_and_revision_across_every_step() {
        let (requests, stop) = burst_requests_from_json(&json!({
            "session_id": "s",
            "revision": 4,
            "stop_on_failure": false,
            "actions": [
                { "handle": "e1", "kind": "click" },
                { "handle": "e2", "kind": "key", "data": { "keys": ["enter"] }, "verify": "strict" },
            ],
        }))
        .unwrap();
        assert!(!stop);
        assert_eq!(requests.len(), 2);
        for r in &requests {
            assert_eq!(r.session_id, "s");
            assert_eq!(r.revision, 4);
        }
        assert_eq!(requests[1].action.kind, ActionKind::Key);
        assert_eq!(requests[1].action.verify, Verify::Strict);
        assert_eq!(requests[0].action.verify, Verify::Final);
    }

    #[test]
    fn stop_on_failure_defaults_to_stopping() {
        let (_, stop) = burst_requests_from_json(&json!({
            "session_id": "s", "revision": 0, "actions": [{ "handle": "e", "kind": "click" }],
        }))
        .unwrap();
        assert!(stop);
    }

    #[test]
    fn a_malformed_burst_is_refused_with_a_reason_not_a_panic() {
        for bad in [
            json!({ "revision": 0, "actions": [] }),
            json!({ "session_id": "s", "actions": [] }),
            json!({ "session_id": "s", "revision": 0 }),
            json!({ "session_id": "s", "revision": 0, "actions": [{ "kind": "click" }] }),
            json!({ "session_id": "s", "revision": 0, "actions": [{ "handle": "e" }] }),
            json!({ "session_id": "s", "revision": 0, "actions": [{ "handle": "e", "kind": "teleport" }] }),
            json!({ "session_id": "s", "revision": 0, "actions": [{ "handle": "e", "kind": "click", "verify": "maybe" }] }),
        ] {
            let err = burst_requests_from_json(&bad).unwrap_err();
            assert_eq!(err.code, ActErrorCode::UnsupportedAction, "{bad}");
        }
    }

    #[test]
    fn an_absent_verify_is_final_and_an_unknown_one_is_refused() {
        assert_eq!(verify_from_json(None).unwrap(), Verify::Final);
        assert_eq!(verify_from_json(Some(&Value::Null)).unwrap(), Verify::Final);
        assert_eq!(
            verify_from_json(Some(&json!("none"))).unwrap(),
            Verify::None
        );
        assert!(verify_from_json(Some(&json!("loud"))).is_err());
    }
}
