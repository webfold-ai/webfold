use anyhow::{anyhow, Context, Result};
use atspi_perception::agent::{ActRequest, Action, ActionKind};
use atspi_perception::audit::AUDIT_CAPACITY;
use atspi_perception::{
    burst_requests_from_json, verify_from_json, ActError, DesktopSession, Error as PerceptionError,
    Perception, UinputActuator,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::Mutex;
use atspi_perception::uinput::UinputBridge;

/// How many of the newest audit entries `session_log` returns. The full log is bounded at
/// [`AUDIT_CAPACITY`] inside the session; this keeps one tool response a readable size.
const SESSION_LOG_TAIL: usize = 50;

/// Whether this process can synthesize HID events at all. Asked once, by *opening* the device
/// for writing — not by stat-ing it: on this host `/dev/uinput` exists and is `crw-------`
/// root:root, so its presence says nothing and the open is the only honest answer. The result is
/// reported verbatim in every observation and decides whether `key`/`scroll`/`drag` offers are
/// supported or explicitly unsupported-with-a-reason.
pub fn uinput_available() -> bool {
    std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/uinput")
        .is_ok()
}

/// The application-name fragments a desktop session is allowed to drive. An empty list is a
/// refusal, never "everything": there is no implicit whole-desktop mode in this adapter.
fn allowlist_from(args: &Value) -> Result<Vec<String>> {
    let list = args
        .get("allowlist")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            anyhow!("missing allowlist: an array of application-name fragments is required")
        })?;
    let allowlist: Vec<String> = list
        .iter()
        .filter_map(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if allowlist.is_empty() {
        return Err(anyhow!(
            "allowlist is empty: a session with no permitted application observes nothing, so \
             there is nothing to act on. Name the applications explicitly."
        ));
    }
    Ok(allowlist)
}

/// Name fragments whose matching elements are offered no action at all. Unlike the allowlist,
/// an empty deny list is the normal case: it removes nothing from scope, it only narrows offers.
fn deny_from(args: &Value) -> Vec<String> {
    args.get("deny")
        .and_then(|v| v.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// A tool's result on the happy path is arbitrary JSON. A recoverable failure — one an agent
/// can act on by re-observing and retrying, rather than one that means the server itself is
/// broken — carries a machine-checkable `code` plus a human `hint`, and is still reported as
/// an MCP tool result (`isError: true`) rather than as a JSON-RPC transport error: the caller
/// asked a well-formed question and got a well-formed "not right now, try this" answer, not a
/// protocol fault.
enum ToolOutcome {
    Ok(Value),
    Error {
        code: &'static str,
        message: String,
        hint: String,
    },
}

impl ToolOutcome {
    fn from_perception_error(err: PerceptionError) -> Result<Self> {
        match err {
            PerceptionError::StaleRef { handle } => Ok(ToolOutcome::Error {
                code: "stale_ref",
                message: format!("{handle} no longer matches the element it was observed on"),
                hint: "re-observe via get_ui_tree or find_elements, then retry with the new handle"
                    .to_string(),
            }),
            PerceptionError::UnknownRef(handle) => Ok(ToolOutcome::Error {
                code: "unknown_ref",
                message: format!("{handle} was never returned by an observation, or has expired"),
                hint: "call get_ui_tree or find_elements to obtain a valid handle".to_string(),
            }),
            other => Err(other.into()),
        }
    }

    fn from_act_error(err: ActError) -> Self {
        ToolOutcome::Error {
            code: err.code.as_str(),
            message: err.message,
            hint: err.hint,
        }
    }
}

fn no_session() -> ToolOutcome {
    ToolOutcome::Error {
        code: "no_session",
        message: "no desktop session exists; call observe_desktop first".to_string(),
        hint: "act is only defined against an observation this server actually made".to_string(),
    }
}

/// Lock order, everywhere: the desktop session first, then the uinput bridge. Holding both is
/// only ever done by an act, and every other path takes one of them.
pub struct Toolbox {
    perception: Perception,
    /// Set when the toolbox serves one sandbox Computer's private accessibility bus instead of the
    /// local desktop (see [`Toolbox::for_bus`]).
    target: Option<BusTarget>,
    /// Opened at construction when `/dev/uinput` is writable, and absent otherwise. Only the
    /// session's `key`/`scroll`/`drag` acts use it: the MCP face has no other path that synthesizes
    /// input, so every synthesized event passes the session's policy and gates. An unavailable mechanism is reported per tool, where an agent can act on it,
    /// rather than stopping the server; the accessibility-only tools need no HID synthesis.
    uinput: Mutex<Option<Box<dyn UinputActuator + Send>>>,
    /// The one desktop session the server currently holds. Created by `observe_desktop`, keyed by
    /// its own `session_id`; every `act_on_desktop` is checked against it before anything is
    /// touched. `None` means no observation has happened yet, which is itself an explicit refusal.
    desktop: Mutex<Option<DesktopSession>>,
}

/// One sandbox Computer's accessibility bus, as the embedder that owns the Computer hands it over.
///
/// The embedder (not this crate) authenticated the caller and decided what the caller may do: it
/// passes a `gate` only to a caller that may act, and the gate is the Computer's takeover arbiter,
/// so every act is still fenced. With no gate the toolbox is read-only: observation tools work and
/// every act is refused before it reaches the bus.
pub struct BusBinding {
    /// The Computer's id, for logs.
    pub label: String,
    /// The accessibility bus address.
    pub address: String,
    /// Upper bound on every D-Bus call, so an application that stops answering cannot hang a tool.
    pub method_timeout: std::time::Duration,
    /// Fences every act; `None` makes the toolbox read-only.
    pub gate: Option<std::sync::Arc<dyn atspi_perception::ActGate>>,
    /// Synthesizes keys, wheel and drags on the Computer's display (for example an `atspi-perception::x11`
    /// bridge carrying the same gate). `None`: those kinds are offered as unsupported.
    pub actuator: Option<Box<dyn UinputActuator + Send>>,
}

struct BusTarget {
    label: String,
    address: String,
    method_timeout: std::time::Duration,
    gate: Option<std::sync::Arc<dyn atspi_perception::ActGate>>,
}

impl Toolbox {
    /// A toolbox on one Computer's private accessibility bus instead of the local desktop.
    pub async fn for_bus(binding: BusBinding) -> Result<Self> {
        let perception = Perception::connect_address(&binding.address, binding.method_timeout)
            .await
            .context("connecting to the Computer's accessibility bus")?;
        tracing::info!(computer = %binding.label, can_act = binding.gate.is_some(), "computer toolbox ready");
        Ok(Self {
            perception,
            target: Some(BusTarget {
                label: binding.label,
                address: binding.address,
                method_timeout: binding.method_timeout,
                gate: binding.gate,
            }),
            uinput: Mutex::new(binding.actuator),
            desktop: Mutex::new(None),
        })
    }

    /// True when acts are refused because this toolbox serves a Computer without a gate.
    fn read_only(&self) -> bool {
        self.target.as_ref().is_some_and(|t| t.gate.is_none())
    }

    fn read_only_refusal() -> ToolOutcome {
        ToolOutcome::from_act_error(ActError::new(
            atspi_perception::ActErrorCode::SafetyGate,
            "this session is read-only: its token does not allow the agent to act",
            "observe only; acting needs the operator scope",
        ))
    }

    pub async fn new() -> Result<Self> {
        let perception = Perception::connect()
            .await
            .context("connecting to org.a11y.Bus")?;
        let uinput_available = uinput_available();
        tracing::info!(uinput_available, "at-spi toolbox ready");
        let uinput: Option<Box<dyn UinputActuator + Send>> = if uinput_available {
            Some(Box::new(
                UinputBridge::open().context("opening uinput devices")?,
            ))
        } else {
            None
        };
        Ok(Self {
            perception,
            target: None,
            uinput: Mutex::new(uinput),
            desktop: Mutex::new(None),
        })
    }

    pub fn descriptors(&self) -> Value {
        descriptors()
    }

    pub async fn call(&self, params: Value) -> Result<Value> {
        #[derive(Deserialize)]
        struct CallParams {
            name: String,
            #[serde(default)]
            arguments: Value,
        }
        let CallParams { name, arguments } = serde_json::from_value(params)?;

        let outcome = match name.as_str() {
            "get_ui_tree" => self.get_ui_tree(arguments).await?,
            "find_elements" => self.find_elements(arguments).await?,
            "expand_element" => self.expand_element(arguments).await?,
            "observe_desktop" => self.observe_desktop(arguments).await?,
            "act_on_desktop" => self.act_on_desktop(arguments).await?,
            "act_burst" => self.act_burst(arguments).await?,
            "session_log" => self.session_log().await?,
            other => return Err(anyhow!("unknown tool: {other}")),
        };

        let (text, is_error) = match outcome {
            ToolOutcome::Ok(v) => (v.to_string(), false),
            ToolOutcome::Error {
                code,
                message,
                hint,
            } => (
                json!({ "error_code": code, "message": message, "hint": hint }).to_string(),
                true,
            ),
        };

        Ok(json!({
            "content": [{ "type": "text", "text": text }],
            "isError": is_error
        }))
    }

    async fn get_ui_tree(&self, args: Value) -> Result<ToolOutcome> {
        let max_depth = args.get("max_depth").and_then(|v| v.as_u64()).unwrap_or(3) as usize;
        let tree = self.perception.snapshot(max_depth).await?;
        Ok(ToolOutcome::Ok(serde_json::to_value(tree)?))
    }

    async fn find_elements(&self, args: Value) -> Result<ToolOutcome> {
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("missing name"))?;
        let role = args.get("role").and_then(|v| v.as_str());
        let nodes = self.perception.find_by_name(name, role).await?;
        Ok(ToolOutcome::Ok(serde_json::to_value(nodes)?))
    }

    async fn expand_element(&self, args: Value) -> Result<ToolOutcome> {
        let handle = args
            .get("handle")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("missing handle"))?;
        let max_depth = args.get("max_depth").and_then(|v| v.as_u64()).unwrap_or(3) as usize;
        match self.perception.expand(handle, max_depth).await {
            Ok(node) => Ok(ToolOutcome::Ok(serde_json::to_value(node)?)),
            Err(e) => ToolOutcome::from_perception_error(e),
        }
    }

    /// Observe the allowlisted applications and mint a session. Every handle in the response is
    /// session-scoped and revision-pinned: the same handle presented with an older revision is
    /// refused by `act_on_desktop` before anything on the desktop is touched.
    ///
    /// Called again with the same allowlist and deny list it refreshes the existing session
    /// (advancing its revision and invalidating its handles), which is what an agent means by
    /// "look again". `new_session: true` starts a distinct session; handles from the previous one
    /// are then refused as cross-session rather than silently accepted.
    async fn observe_desktop(&self, args: Value) -> Result<ToolOutcome> {
        let allowlist = allowlist_from(&args)?;
        let deny = deny_from(&args);
        let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(8) as usize;
        let fresh = args
            .get("new_session")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let uinput = match &self.target {
            Some(_) => self.uinput.lock().await.is_some(),
            None => uinput_available(),
        };

        let mut guard = self.desktop.lock().await;
        let replace = match guard.as_ref() {
            None => true,
            Some(existing) => fresh || existing.guard().allowlist() != allowlist.as_slice(),
        };
        let replace = replace
            || guard
                .as_ref()
                .is_some_and(|existing| existing.guard().deny() != deny.as_slice());
        if replace {
            let session = match &self.target {
                None => DesktopSession::connect(allowlist, depth, uinput)
                    .await
                    .context("opening a desktop session on org.a11y.Bus")?,
                Some(t) => {
                    let session = DesktopSession::connect_address(
                        &t.address,
                        t.method_timeout,
                        allowlist,
                        depth,
                        uinput,
                    )
                    .await
                    .with_context(|| {
                        format!(
                            "opening a session on Computer {}'s accessibility bus",
                            t.label
                        )
                    })?;
                    match &t.gate {
                        Some(gate) => session.with_gate(gate.clone()),
                        None => session,
                    }
                }
            }
            .with_deny(deny);
            *guard = Some(session);
        }
        let session = guard.as_mut().expect("just installed");
        let observation = session
            .observe()
            .await
            .map_err(|e| anyhow!("observation failed: {e}"))?;
        Ok(ToolOutcome::Ok(serde_json::to_value(&observation)?))
    }

    /// Act on exactly one offered handle, then observe at a new revision. The refusal taxonomy is
    /// the desktop session's own: a stale revision, a handle from another session, an action kind
    /// the handle was never offered, an out-of-scope application, a safety-gate refusal and an
    /// unsupported mechanism each arrive as their own `error_code`.
    async fn act_on_desktop(&self, args: Value) -> Result<ToolOutcome> {
        let session_id = args
            .get("session_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("missing session_id"))?;
        let revision = args
            .get("revision")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| anyhow!("missing revision"))?;
        let handle = args
            .get("handle")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("missing handle"))?;
        let kind = match ActionKind::parse(
            args.get("kind")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("missing kind"))?,
        ) {
            Ok(kind) => kind,
            Err(e) => return Ok(ToolOutcome::from_act_error(e)),
        };
        let verify = match verify_from_json(args.get("verify")) {
            Ok(verify) => verify,
            Err(e) => return Ok(ToolOutcome::from_act_error(e)),
        };
        let request = ActRequest {
            session_id: session_id.to_string(),
            revision,
            handle: handle.to_string(),
            action: Action {
                kind,
                data: args.get("data").cloned(),
                verify,
            },
        };
        if self.read_only() {
            return Ok(Self::read_only_refusal());
        }

        let mut guard = self.desktop.lock().await;
        let Some(session) = guard.as_mut() else {
            return Ok(ToolOutcome::Error {
                code: "no_session",
                message: "no desktop session exists; call observe_desktop first".to_string(),
                hint: "act is only defined against an observation this server actually made"
                    .to_string(),
            });
        };
        let mut uinput = self.uinput.lock().await;
        let actuator = uinput
            .as_mut()
            .map(|b| b.as_mut() as &mut dyn UinputActuator);
        match session.act(&request, actuator).await {
            Ok(response) => Ok(ToolOutcome::Ok(serde_json::to_value(&response)?)),
            Err(err) => Ok(ToolOutcome::from_act_error(err)),
        }
    }

    /// Several acts back to back on one observation: every step pinned to the same revision and
    /// each passing every per-step check. `stop_on_failure` (default true) ends the burst at the
    /// first refusal. One observation is returned at the end.
    async fn act_burst(&self, args: Value) -> Result<ToolOutcome> {
        let (requests, stop_on_failure) = match burst_requests_from_json(&args) {
            Ok(parsed) => parsed,
            Err(e) => return Ok(ToolOutcome::from_act_error(e)),
        };
        if self.read_only() {
            return Ok(Self::read_only_refusal());
        }

        let mut desktop = self.desktop.lock().await;
        let Some(session) = desktop.as_mut() else {
            return Ok(no_session());
        };
        let mut uinput = self.uinput.lock().await;
        let actuator = uinput
            .as_mut()
            .map(|b| b.as_mut() as &mut dyn UinputActuator);
        match session
            .act_burst(&requests, actuator, stop_on_failure)
            .await
        {
            Ok(response) => Ok(ToolOutcome::Ok(serde_json::to_value(&response)?)),
            Err(err) => Ok(ToolOutcome::from_act_error(err)),
        }
    }

    /// The session's audit trail: the newest entries, every open incident, and the revision. An
    /// agent reads this after a refusal to see what it has already tried and what is still open.
    async fn session_log(&self) -> Result<ToolOutcome> {
        let desktop = self.desktop.lock().await;
        let Some(session) = desktop.as_ref() else {
            return Ok(no_session());
        };
        let log = session.audit();
        let entries: Vec<_> = log.entries().collect();
        let tail = entries.len().saturating_sub(SESSION_LOG_TAIL);
        Ok(ToolOutcome::Ok(json!({
            "session_id": session.session_id(),
            "revision": session.guard().revision(),
            "capacity": AUDIT_CAPACITY,
            "retained": entries.len(),
            "entries": entries[tail..],
            "open_incidents": log.open_incidents(),
        })))
    }
}

pub fn descriptors() -> Value {
    json!([
        {
            "name": "get_ui_tree",
            "description": "Snapshot the AT-SPI accessibility tree of the current desktop as a skeleton — depth-limited by default (3), with `truncated: true` on any node that has more children than were walked. Every node carries a `handle`; drill into a truncated one with expand_element rather than requesting a large max_depth up front.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max_depth": { "type": "integer", "minimum": 1, "default": 3 }
                }
            }
        },
        {
            "name": "find_elements",
            "description": "Look up nodes by name (and optional role) in the accessibility tree. Returns full matches (not skeletons), each with a handle.",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string" },
                    "role": { "type": "string" }
                }
            }
        },
        {
            "name": "expand_element",
            "description": "Drill into a node returned by get_ui_tree or find_elements, by its handle, walking up to max_depth further from there. Fails with error_code stale_ref/unknown_ref if the handle no longer matches a live element.",
            "inputSchema": {
                "type": "object",
                "required": ["handle"],
                "properties": {
                    "handle": { "type": "string" },
                    "max_depth": { "type": "integer", "minimum": 1, "default": 3 }
                }
            }
        },
        {
            "name": "observe_desktop",
            "description": "Observe the allowlisted desktop applications over AT-SPI2 and return the shared-contract Observation: backend identity, session_id, revision, page identity, flattened text, and one typed ActionOffer per observed element (click/fill/setvalue/select/perform/key/scroll/drag/expand) with an opaque handle, role, label, value/state, real geometry when the object implements Component, and supported/unsupported_reason. An application that is not on the allowlist is never observed. Elements whose name matches a `deny` fragment are offered no action, each marked unsupported with the reason. Handles are session-scoped and revision-pinned: re-observing advances the revision and invalidates the previous handles. Called again with the same allowlist and deny list it refreshes the session; new_session=true starts a distinct one.",
            "inputSchema": {
                "type": "object",
                "required": ["allowlist"],
                "properties": {
                    "allowlist": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                        "description": "Application-name fragments (case-insensitive substrings). Required and non-empty: an empty allowlist observes nothing, and there is no implicit whole-desktop mode."
                    },
                    "deny": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Element-name fragments (case-insensitive substrings) that must never be acted on. Matching elements stay visible but are offered no action. Optional; an empty or absent list denies nothing."
                    },
                    "depth": { "type": "integer", "minimum": 1, "default": 8 },
                    "new_session": { "type": "boolean", "default": false }
                }
            }
        },
        {
            "name": "act_on_desktop",
            "description": "Act on exactly one handle offered by observe_desktop, using accessibility interfaces (Action, EditableText, Selection, Value) where they exist, and synthesized HID events only for key, scroll and drag. Never a substitute action. Takes the session_id, the revision of the observation the handle came from, the handle, the chosen kind, that kind's data, and an optional verify level. Every check happens before the side effect: wrong session (cross_session), superseded revision (revision_mismatch), a kind the handle was not offered or this host cannot perform (unsupported_action), an application outside the allowlist (out_of_scope), a disabled element (disabled_element), and the safety gate (safety_gate: the element is not showing, a key target is not focused, or the application has no active window to receive synthesized input). A refusal returns isError with that code and nothing on the desktop changed. On success it returns the effect (interface, index, evidence read back from the bus, and the verification result at the requested level) plus a fresh observation at a new revision.",
            "inputSchema": {
                "type": "object",
                "required": ["session_id", "revision", "handle", "kind"],
                "properties": {
                    "session_id": { "type": "string" },
                    "revision": { "type": "integer", "minimum": 0 },
                    "handle": { "type": "string" },
                    "kind": { "type": "string", "enum": ["click", "fill", "setvalue", "select", "perform", "key", "scroll", "drag", "expand", "focus"] },
                    "data": {
                        "type": "object",
                        "description": "fill/setvalue: {\"text\": string}; select: {\"child_index\": int} or {\"value\": number} (as offered); scroll: {\"delta_y\": int} and/or {\"delta_x\": int}, in wheel notches (|n| <= 50, positive is up/right); key: {\"keys\": [names]}, e.g. [\"ctrl\", \"s\"] or [\"enter\"] (at most 8; names: a-z, 0-9, ctrl, shift, alt, super, enter, tab, esc, space, backspace, delete, insert, home, end, pageup, pagedown, up, down, left, right, f1-f12); drag: {\"to_handle\": handle of a destination element from the same observation}; click/perform/expand/focus: none. focus moves keyboard focus onto a focusable element (Component.grab_focus); key reaches only the element that already has focus, so focus first."
                    },
                    "verify": {
                        "type": "string",
                        "enum": ["none", "final", "strict"],
                        "default": "final",
                        "description": "none: no check. final: read fill/setvalue text back; other kinds are reported as unverified, never as success. strict: as final, and every other kind must change its target element's states, text, value or selection, or the result is passed:false."
                    }
                }
            }
        },
        {
            "name": "act_burst",
            "description": "Run up to 8 acts back to back on ONE observation, with no re-observation between them, for transient UI where a round trip per step would miss the moment. Every step is pinned to the same revision and passes every per-step check, including live re-identification, so a step whose element changed is refused rather than run blind. Steps stop at the first refusal unless stop_on_failure is false; later steps are reported skipped. Returns each step's status (performed | refused | failed | skipped), its effect or error — refused means stopped before any side effect, failed means the actuator failed and may have acted — and one fresh observation at the end. Prefer act_on_desktop unless the steps genuinely must not wait for each other.",
            "inputSchema": {
                "type": "object",
                "required": ["session_id", "revision", "actions"],
                "properties": {
                    "session_id": { "type": "string" },
                    "revision": { "type": "integer", "minimum": 0 },
                    "stop_on_failure": { "type": "boolean", "default": true },
                    "actions": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 8,
                        "items": {
                            "type": "object",
                            "required": ["handle", "kind"],
                            "properties": {
                                "handle": { "type": "string" },
                                "kind": { "type": "string", "enum": ["click", "fill", "setvalue", "select", "perform", "key", "scroll", "drag", "expand", "focus"] },
                                "data": { "type": "object", "description": "As for act_on_desktop." },
                                "verify": { "type": "string", "enum": ["none", "final", "strict"], "default": "final" }
                            }
                        }
                    }
                }
            }
        },
        {
            "name": "session_log",
            "description": "The desktop session's audit trail: the newest acts (performed, refused or failed, each with its code, message and mechanism), every open incident (a refusal or failure not yet followed by a performed act), and the current revision. An incident is closed by the performed act that resolves it, which is named in resolved_by. Read this after a refusal before deciding what to try next. Returns no_session before the first observe_desktop.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptors_lists_seven_tools_with_required_fields() {
        let v = descriptors();
        let arr = v.as_array().expect("descriptors is array");
        assert_eq!(arr.len(), 7);

        let mut names: Vec<&str> = arr.iter().map(|t| t["name"].as_str().unwrap()).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "act_burst",
                "act_on_desktop",
                "expand_element",
                "find_elements",
                "get_ui_tree",
                "observe_desktop",
                "session_log",
            ]
        );

        for tool in arr {
            assert!(
                tool["description"].as_str().is_some(),
                "missing description"
            );
            assert_eq!(tool["inputSchema"]["type"], "object");
        }
    }

    #[test]
    fn the_desktop_tools_cannot_be_called_without_an_explicit_allowlist() {
        let v = descriptors();
        let arr = v.as_array().unwrap();

        let observe = arr.iter().find(|t| t["name"] == "observe_desktop").unwrap();
        let req = observe["inputSchema"]["required"].as_array().unwrap();
        assert!(req.iter().any(|r| r == "allowlist"));
        assert_eq!(
            observe["inputSchema"]["properties"]["allowlist"]["minItems"], 1,
            "an empty allowlist must not be expressible in the schema"
        );

        let act = arr.iter().find(|t| t["name"] == "act_on_desktop").unwrap();
        let req = act["inputSchema"]["required"].as_array().unwrap();
        for field in ["session_id", "revision", "handle", "kind"] {
            assert!(
                req.iter().any(|r| r == field),
                "act_on_desktop must require {field}"
            );
        }
    }

    #[test]
    fn every_kind_the_schema_offers_is_one_the_session_parses_and_none_is_missing() {
        let v = descriptors();
        let arr = v.as_array().unwrap();
        let expected = [
            "click", "fill", "setvalue", "select", "perform", "key", "scroll", "drag", "expand",
            "focus",
        ];
        let act = arr.iter().find(|t| t["name"] == "act_on_desktop").unwrap();
        let act_kinds: Vec<&str> = act["inputSchema"]["properties"]["kind"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap())
            .collect();
        assert_eq!(act_kinds, expected);
        for wire in act_kinds {
            let kind = ActionKind::parse(wire).expect("schema kind must parse");
            assert_eq!(kind.as_str(), wire);
        }
        let batch = arr.iter().find(|t| t["name"] == "act_burst").unwrap();
        let batch_kinds: Vec<&str> = batch["inputSchema"]["properties"]["actions"]["items"]
            ["properties"]["kind"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap())
            .collect();
        assert_eq!(batch_kinds, expected, "burst steps take the same kinds");
    }

    #[test]
    fn a_burst_is_schema_bounded_to_the_session_maximum() {
        let v = descriptors();
        let batch = v
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "act_burst")
            .unwrap();
        assert_eq!(
            batch["inputSchema"]["properties"]["actions"]["maxItems"],
            atspi_perception::BURST_MAX_STEPS as u64
        );
    }

    #[test]
    fn an_empty_or_absent_allowlist_is_refused_rather_than_read_as_everything() {
        assert!(allowlist_from(&json!({})).is_err());
        assert!(allowlist_from(&json!({ "allowlist": [] })).is_err());
        assert!(allowlist_from(&json!({ "allowlist": ["", "  "] })).is_err());
        let ok = allowlist_from(&json!({ "allowlist": ["fixture_window.py", 7] })).unwrap();
        assert_eq!(ok, vec!["fixture_window.py".to_string()]);
    }

    #[test]
    fn deny_is_optional_and_drops_blank_fragments() {
        assert!(deny_from(&json!({})).is_empty());
        assert_eq!(
            deny_from(&json!({ "deny": ["Quit", "  ", "", 3] })),
            vec!["Quit".to_string()]
        );
    }

    #[test]
    fn expand_element_schema_requires_handle() {
        let v = descriptors();
        let expand = v
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "expand_element")
            .unwrap();
        let req = expand["inputSchema"]["required"].as_array().unwrap();
        assert!(req.iter().any(|r| r == "handle"));
    }

    #[test]
    fn get_ui_tree_default_depth_is_a_shallow_skeleton() {
        let v = descriptors();
        let tree = v
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "get_ui_tree")
            .unwrap();
        assert_eq!(tree["inputSchema"]["properties"]["max_depth"]["default"], 3);
    }

    // ---- Live MCP layer --------------------------------------------------------------
    //
    // These drive the real `tools/call` entry point against the real accessibility bus, not the
    // internal methods, because the guard that matters to an MCP client is the one on the path it
    // actually takes. Without them the `no_session` refusal had no test at all and therefore no
    // mutation control: `atspi-controls` could remove it and nothing would notice.
    //
    // They skip unless ATSPI_LIVE_FIXTURE=1, and they need the one fixture window, exactly like
    // `atspi-perception`'s live suite.
    mod live {
        use super::*;

        /// The one application this module is allowed to observe or act on. Hard-coded rather than
        /// configurable: an MCP test that could be pointed at another window is an MCP test that
        /// can be pointed at someone's mail.
        const FIXTURE: &str = "fixture_window.py";

        fn live() -> bool {
            std::env::var("ATSPI_LIVE_FIXTURE").is_ok_and(|v| v == "1")
        }

        /// Calls a tool through the MCP entry point and returns `(isError, parsed content)`.
        async fn tool(toolbox: &Toolbox, name: &str, arguments: Value) -> (bool, Value) {
            let response = toolbox
                .call(json!({ "name": name, "arguments": arguments }))
                .await
                .expect("tools/call");
            let is_error = response["isError"].as_bool().expect("isError is a bool");
            let text = response["content"][0]["text"]
                .as_str()
                .expect("text content");
            let parsed = serde_json::from_str(text).unwrap_or_else(|_| json!({ "raw": text }));
            (is_error, parsed)
        }

        #[tokio::test]
        async fn an_act_before_any_observation_is_refused_rather_than_guessed_at() {
            if !live() {
                eprintln!("SKIPPED: set ATSPI_LIVE_FIXTURE=1 to run the live MCP tests");
                return;
            }
            let toolbox = Toolbox::new().await.expect("connect to org.a11y.Bus");
            // No observe_desktop has happened: there is no session, no revision and no offer to
            // act against. Inventing one would be exactly the "act on whatever is focused" mode this
            // adapter does not have.
            let (is_error, body) = tool(
                &toolbox,
                "act_on_desktop",
                json!({ "session_id": "whatever", "revision": 0, "handle": "e0", "kind": "click" }),
            )
            .await;
            assert!(is_error, "an act with no session must not succeed: {body}");
            assert_eq!(body["error_code"], "no_session");
        }

        #[tokio::test]
        async fn a_superseded_revision_is_refused_through_the_mcp_layer_with_no_effect() {
            if !live() {
                return;
            }
            let toolbox = Toolbox::new().await.expect("connect to org.a11y.Bus");
            let (is_error, observation) = tool(
                &toolbox,
                "observe_desktop",
                json!({ "allowlist": [FIXTURE], "depth": 8 }),
            )
            .await;
            assert!(!is_error, "observe_desktop failed: {observation}");
            let session_id = observation["session_id"]
                .as_str()
                .expect("session_id")
                .to_string();
            let revision = observation["revision"].as_u64().expect("revision");
            let handle = observation["actions"]
                .as_array()
                .expect("actions")
                .iter()
                .find(|a| a["supported"] == json!(true) && a["kind"] == "click")
                .and_then(|a| a["handle"].as_str())
                .expect("a supported click offer")
                .to_string();

            let request = json!({
                "session_id": session_id, "revision": revision, "handle": handle, "kind": "click"
            });
            let (ok, acted) = tool(&toolbox, "act_on_desktop", request.clone()).await;
            assert!(!ok, "the legitimate act should succeed: {acted}");

            // Re-observe advances the revision, so the first act's revision is now superseded.
            let (_, refreshed) = tool(
                &toolbox,
                "observe_desktop",
                json!({ "allowlist": [FIXTURE], "depth": 8 }),
            )
            .await;
            let before = refreshed["text"].as_str().unwrap_or_default().to_string();

            let (is_error, body) = tool(&toolbox, "act_on_desktop", request).await;
            assert!(is_error, "a superseded act must not succeed: {body}");
            assert_eq!(body["error_code"], "revision_mismatch");

            let (_, after) = tool(
                &toolbox,
                "observe_desktop",
                json!({ "allowlist": [FIXTURE], "depth": 8 }),
            )
            .await;
            assert_eq!(
                after["text"].as_str().unwrap_or_default(),
                before,
                "a refused act still changed the desktop"
            );
        }

        #[tokio::test]
        async fn observing_a_different_application_set_starts_a_new_session() {
            if !live() {
                return;
            }
            let toolbox = Toolbox::new().await.expect("connect to org.a11y.Bus");
            let (_, first) = tool(
                &toolbox,
                "observe_desktop",
                json!({ "allowlist": [FIXTURE], "depth": 8 }),
            )
            .await;
            let first_session = first["session_id"]
                .as_str()
                .expect("session_id")
                .to_string();
            assert!(
                !first["page"]["applications"]
                    .as_array()
                    .expect("apps")
                    .is_empty(),
                "the fixture window should be in scope for the first observation"
            );

            // Asking for a different application set is a different scope, so it must mint a
            // different session. Reusing the old one would leave the server holding a session whose
            // allowlist is not the one the caller just asked for — and every handle in it would
            // still resolve, against an application the caller did not name.
            let (_, second) = tool(
                &toolbox,
                "observe_desktop",
                json!({ "allowlist": ["no-such-application-xyz"], "depth": 8 }),
            )
            .await;
            let second_session = second["session_id"].as_str().expect("session_id");
            assert_ne!(
                second_session, first_session,
                "a different allowlist must not reuse the previous session"
            );
            assert!(
                second["page"]["applications"]
                    .as_array()
                    .expect("apps")
                    .is_empty(),
                "an allowlist matching nothing must observe nothing, not keep the old scope"
            );

            // The superseded session's id is refused, not quietly honoured.
            let (is_error, body) = tool(
                &toolbox,
                "act_on_desktop",
                json!({ "session_id": first_session, "revision": 1, "handle": "e0", "kind": "click" }),
            )
            .await;
            assert!(is_error, "the superseded session must not act: {body}");
            assert_eq!(body["error_code"], "cross_session");
        }

        #[tokio::test]
        async fn observe_desktop_reports_backend_identity_and_stays_inside_the_allowlist() {
            if !live() {
                return;
            }
            let toolbox = Toolbox::new().await.expect("connect to org.a11y.Bus");
            let (is_error, observation) = tool(
                &toolbox,
                "observe_desktop",
                json!({ "allowlist": [FIXTURE], "depth": 8 }),
            )
            .await;
            assert!(!is_error, "observe_desktop failed: {observation}");
            assert_eq!(observation["backend"]["identity"], "atspi2-cua");
            assert_eq!(observation["backend"]["protocol"], "at-spi2");
            assert_eq!(observation["page"]["kind"], "desktop-root");
            assert!(
                observation["backend"]["uinput_available"].is_boolean(),
                "uinput availability must be reported, not omitted"
            );
            let apps = observation["page"]["applications"]
                .as_array()
                .expect("applications");
            assert!(!apps.is_empty(), "the fixture window should be in scope");
            for app in apps {
                let name = app["name"].as_str().unwrap_or_default();
                assert!(
                    name.contains(FIXTURE),
                    "an out-of-allowlist application leaked in: {name}"
                );
            }
        }

        #[tokio::test]
        async fn session_log_is_refused_before_any_observation() {
            if !live() {
                return;
            }
            let toolbox = Toolbox::new().await.expect("connect to org.a11y.Bus");
            let (is_error, body) = tool(&toolbox, "session_log", json!({})).await;
            assert!(
                is_error,
                "a log with no session must not invent one: {body}"
            );
            assert_eq!(body["error_code"], "no_session");
        }
    }
}
