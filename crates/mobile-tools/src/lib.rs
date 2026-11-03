//! Tools for a touch device, with the same shape as `atspi-perception`'s: a tool name, a JSON
//! argument object, and a JSON result or a typed error the agent can act on.
//!
//! * `get_ui_tree` returns the screen as nodes (role, label, identifier, frames, state).
//! * `find_elements` returns the nodes that match a selector.
//! * `tap_element` taps the centre of a node found by a selector: one match, or an error that says
//!   how many there were. Not one tap is sent unless the selector names exactly one element.
//! * `wait_for` polls the tree until a selector matches, or a bounded timeout passes.
//!
//! Every touch goes through the [`TouchSink`] the caller passes: in a Computer that is the agent's
//! fenced sink, so a tap made while a human holds the device is refused like any other agent input.
//! The tools never run a shell command and never accept free text as a command.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use computer_mobile_core::{Node, Role, Selector, TreeError, UiTree, UiTreeSource};
use computer_takeover::input::TouchSink;
use mobile_action::{ActionError, Actor, NoPacer, Report};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Longest a `wait_for` may run.
pub const MAX_WAIT_MS: u64 = 30_000;
/// Gap between two tree reads while waiting.
pub const POLL_MS: u64 = 250;

/// The tool names, in the order they are offered.
pub const TOOLS: [&str; 4] = ["get_ui_tree", "find_elements", "tap_element", "wait_for"];

/// Why a tool call failed. Each variant is a result the agent should read and act on, never a
/// silent empty answer.
#[derive(Debug, PartialEq, Eq)]
pub enum ToolError {
    /// The arguments are not what the tool takes.
    BadArguments(String),
    /// No such tool.
    UnknownTool(String),
    /// The screen could not be read.
    Tree(TreeError),
    /// The tap was not made (the gate refused it, the channel is down, ...).
    Tap(ActionError),
    /// The tap was sent but did not complete; the report says how far it got.
    NotCompleted(Report),
    /// The selector matched nothing.
    NoMatch,
    /// The selector matched more than one element; say which one, or narrow the selector.
    Ambiguous(usize),
    /// `wait_for` gave up.
    Timeout,
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolError::BadArguments(m) => write!(f, "bad arguments: {m}"),
            ToolError::UnknownTool(n) => write!(f, "unknown tool: {n}"),
            ToolError::Tree(e) => write!(f, "{e}"),
            ToolError::Tap(e) => write!(f, "{e}"),
            ToolError::NotCompleted(r) => write!(f, "the tap did not complete: {:?}", r.outcome),
            ToolError::NoMatch => f.write_str("no element matches the selector"),
            ToolError::Ambiguous(n) => write!(f, "{n} elements match the selector; narrow it"),
            ToolError::Timeout => f.write_str("the element did not appear in time"),
        }
    }
}

impl std::error::Error for ToolError {}

/// What a tool call may use: the screen reader and the touch sink of one device.
pub struct Device<'a> {
    /// The screen reader.
    pub tree: &'a dyn UiTreeSource,
    /// Where taps go. In a Computer this is the agent's fenced sink.
    pub sink: &'a mut dyn TouchSink,
    /// Waits between reads: [`real_sleep`] in production, [`no_sleep`] in tests.
    pub sleep: &'a mut dyn FnMut(Duration),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectorArgs {
    role: Option<Role>,
    label: Option<String>,
    label_contains: Option<String>,
    identifier: Option<String>,
    clickable: Option<bool>,
    enabled: Option<bool>,
}

impl From<SelectorArgs> for Selector {
    fn from(a: SelectorArgs) -> Self {
        Selector {
            role: a.role,
            label: a.label,
            label_contains: a.label_contains,
            identifier: a.identifier,
            clickable: a.clickable,
            enabled: a.enabled,
        }
    }
}

fn selector_from(args: &Value) -> Result<Selector, ToolError> {
    let a: SelectorArgs =
        serde_json::from_value(args.clone()).map_err(|e| ToolError::BadArguments(e.to_string()))?;
    let sel: Selector = a.into();
    if sel.is_empty() {
        return Err(ToolError::BadArguments(
            "a selector needs at least one field (role, label, label_contains, identifier, ...)"
                .into(),
        ));
    }
    Ok(sel)
}

fn read(dev: &Device<'_>) -> Result<UiTree, ToolError> {
    dev.tree.dump().map_err(ToolError::Tree)
}

fn node_json(n: &Node) -> Value {
    serde_json::to_value(n).unwrap_or(Value::Null)
}

/// Calls `name` with `args` on `dev`.
pub fn call(name: &str, args: &Value, dev: &mut Device<'_>) -> Result<Value, ToolError> {
    match name {
        "get_ui_tree" => {
            let t = read(dev)?;
            serde_json::to_value(&t).map_err(|e| ToolError::BadArguments(e.to_string()))
        }
        "find_elements" => {
            let sel = selector_from(args)?;
            let t = read(dev)?;
            let found: Vec<Value> = t.find(&sel).map(node_json).collect();
            Ok(json!({ "count": found.len(), "elements": found }))
        }
        "tap_element" => {
            let sel = selector_from(args)?;
            let t = read(dev)?;
            let node = unique(&t, &sel)?.clone();
            let report = Actor::new(dev.sink, &mut NoPacer)
                .tap_node(&node)
                .map_err(ToolError::Tap)?;
            if report.completed() {
                Ok(json!({ "tapped": node_json(&node), "frames": report.frames_total }))
            } else {
                Err(ToolError::NotCompleted(report))
            }
        }
        "wait_for" => {
            let mut sel_args = args.clone();
            if let Some(o) = sel_args.as_object_mut() {
                o.remove("timeout_ms");
            }
            let sel = selector_from(&sel_args)?;
            let timeout = args
                .get("timeout_ms")
                .and_then(Value::as_u64)
                .unwrap_or(5_000)
                .min(MAX_WAIT_MS);
            let end = Instant::now() + Duration::from_millis(timeout);
            loop {
                let t = read(dev)?;
                let found: Vec<Value> = t.find(&sel).map(node_json).collect();
                if !found.is_empty() {
                    return Ok(json!({ "count": found.len(), "elements": found }));
                }
                if Instant::now() >= end {
                    return Err(ToolError::Timeout);
                }
                (dev.sleep)(Duration::from_millis(POLL_MS));
            }
        }
        other => Err(ToolError::UnknownTool(other.to_string())),
    }
}

/// The one node a selector names, or why it does not name one.
fn unique<'a>(t: &'a UiTree, sel: &'a Selector) -> Result<&'a Node, ToolError> {
    let mut it = t.find(sel);
    match (it.next(), it.next()) {
        (None, _) => Err(ToolError::NoMatch),
        (Some(n), None) => Ok(n),
        (Some(_), Some(_)) => Err(ToolError::Ambiguous(t.find(sel).count())),
    }
}

/// Descriptions of the tools, for a tool listing.
pub fn descriptors() -> Value {
    json!([
        { "name": "get_ui_tree", "description": "The whole screen as nodes: role, label, identifier, frame (0-1 and px), enabled, clickable, focused. Text typed into password fields is never returned.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "find_elements", "description": "Nodes matching a selector (at least one field: role, label, label_contains, identifier, clickable, enabled).", "inputSchema": selector_schema() },
        { "name": "tap_element", "description": "Tap the centre of the one node a selector names. Fails with the count when it names several.", "inputSchema": selector_schema() },
        { "name": "wait_for", "description": "Wait until a node matching the selector appears, up to timeout_ms (max 30000).", "inputSchema": { "type": "object", "properties": { "role": {"type": "string"}, "label": {"type": "string"}, "label_contains": {"type": "string"}, "identifier": {"type": "string"}, "clickable": {"type": "boolean"}, "enabled": {"type": "boolean"}, "timeout_ms": {"type": "integer", "minimum": 0, "maximum": 30000} }, "additionalProperties": false } }
    ])
}

fn selector_schema() -> Value {
    json!({ "type": "object", "properties": { "role": {"type": "string", "enum": ["input","checkbox","switch","slider","tab","button","image","list","text","other"]}, "label": {"type": "string"}, "label_contains": {"type": "string"}, "identifier": {"type": "string"}, "clickable": {"type": "boolean"}, "enabled": {"type": "boolean"} }, "additionalProperties": false })
}

/// Sleeps for real between reads: the pacer used by production callers.
pub fn real_sleep(d: Duration) {
    std::thread::sleep(d);
}

/// A pacer that never waits (tests).
pub fn no_sleep(_d: Duration) {}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    struct Recorder(std::cell::RefCell<Vec<computer_takeover::input::TouchFrame>>);
    impl TouchSink for Recorder {
        fn touch(
            &mut self,
            f: &computer_takeover::input::TouchFrame,
        ) -> Result<computer_takeover::input::InputOutcome, computer_takeover::input::SinkError> {
            self.0.borrow_mut().push(f.clone());
            Ok(computer_takeover::input::InputOutcome::Delivered)
        }
        fn release_all(&mut self) {}
    }

    struct Fixed(Vec<UiTree>, std::sync::atomic::AtomicUsize);
    impl UiTreeSource for Fixed {
        fn dump(&self) -> Result<UiTree, TreeError> {
            let i = self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let n = self.0.len();
            self.0
                .get(i.min(n - 1))
                .cloned()
                .ok_or(TreeError::NoUsableBounds)
        }
    }

    fn tree(labels: &[(&str, &str)]) -> UiTree {
        let xml = format!(
            "<?xml version='1.0'?><hierarchy rotation=\"0\"><node index=\"0\" text=\"\" resource-id=\"\" class=\"android.widget.FrameLayout\" package=\"p\" content-desc=\"\" checkable=\"false\" checked=\"false\" clickable=\"false\" enabled=\"true\" focusable=\"false\" focused=\"false\" long-clickable=\"false\" password=\"false\" scrollable=\"false\" selected=\"false\" bounds=\"[0,0][1000,2000]\">{}</node></hierarchy>",
            labels
                .iter()
                .enumerate()
                .map(|(i, (l, c))| format!(
                    "<node index=\"{i}\" text=\"{l}\" resource-id=\"\" class=\"{c}\" package=\"p\" content-desc=\"\" checkable=\"false\" checked=\"false\" clickable=\"true\" enabled=\"true\" focusable=\"true\" focused=\"false\" long-clickable=\"false\" password=\"false\" scrollable=\"false\" selected=\"false\" bounds=\"[0,{}][1000,{}]\" />",
                    i * 200,
                    i * 200 + 100
                ))
                .collect::<String>()
        );
        computer_mobile_core::UiTree {
            display: computer_mobile_core::DisplayInfo {
                width: 1000,
                height: 2000,
                rotation: Default::default(),
                dpi: 420,
            },
            nodes: mobile_perception::parse_uiautomator(
                &xml,
                420,
                computer_mobile_core::TreeOrigin::Fake,
            )
            .unwrap()
            .nodes,
            source: computer_mobile_core::TreeOrigin::Fake,
        }
    }

    #[test]
    fn a_selector_must_select_something() {
        let t = Fixed(vec![tree(&[])], Default::default());
        let mut rec = Recorder(Default::default());
        let mut s = no_sleep;
        let mut d = Device {
            tree: &t,
            sink: &mut rec,
            sleep: &mut s,
        };
        assert!(matches!(
            call("find_elements", &json!({}), &mut d),
            Err(ToolError::BadArguments(_))
        ));
        assert!(matches!(
            call("tap_element", &json!({"shell": "id"}), &mut d),
            Err(ToolError::BadArguments(_))
        ));
        assert!(matches!(
            call("nope", &json!({}), &mut d),
            Err(ToolError::UnknownTool(_))
        ));
    }

    #[test]
    fn find_and_tap_one_element() {
        let t = Fixed(
            vec![tree(&[
                ("Log in", "android.widget.Button"),
                ("Help", "android.widget.Button"),
            ])],
            Default::default(),
        );
        let mut rec = Recorder(Default::default());
        let mut s = no_sleep;
        let mut d = Device {
            tree: &t,
            sink: &mut rec,
            sleep: &mut s,
        };
        let v = call("find_elements", &json!({"label_contains": "log"}), &mut d).unwrap();
        assert_eq!(v["count"], 1);
        let tapped = call("tap_element", &json!({"label": "Log in"}), &mut d).unwrap();
        assert_eq!(tapped["tapped"]["label"], "Log in");
        // Two taps' worth of frames (down, up), at the centre of the first node.
        let frames = rec.0.borrow();
        assert_eq!(frames.len(), 2);
        let p = frames[0].pointers[0];
        assert!((p.x - 0.5).abs() < 0.01 && p.y > 0.0 && p.y < 0.1, "{p:?}");
    }

    #[test]
    fn an_ambiguous_selector_sends_nothing() {
        let t = Fixed(
            vec![tree(&[
                ("OK", "android.widget.Button"),
                ("OK", "android.widget.Button"),
            ])],
            Default::default(),
        );
        let mut rec = Recorder(Default::default());
        let mut s = no_sleep;
        let mut d = Device {
            tree: &t,
            sink: &mut rec,
            sleep: &mut s,
        };
        assert_eq!(
            call("tap_element", &json!({"label": "OK"}), &mut d),
            Err(ToolError::Ambiguous(2))
        );
        assert_eq!(
            call("tap_element", &json!({"label": "Nope"}), &mut d),
            Err(ToolError::NoMatch)
        );
        assert!(rec.0.borrow().is_empty());
    }

    #[test]
    fn wait_for_polls_until_the_element_appears_or_times_out() {
        let t = Fixed(
            vec![
                tree(&[]),
                tree(&[]),
                tree(&[("Done", "android.widget.TextView")]),
            ],
            Default::default(),
        );
        let mut rec = Recorder(Default::default());
        let slept = std::cell::Cell::new(0u32);
        let mut sleep = |_d: Duration| slept.set(slept.get() + 1);
        let mut d = Device {
            tree: &t,
            sink: &mut rec,
            sleep: &mut sleep,
        };
        let v = call(
            "wait_for",
            &json!({"label": "Done", "timeout_ms": 10_000}),
            &mut d,
        )
        .unwrap();
        assert_eq!(v["count"], 1);
        assert_eq!(slept.get(), 2);
        let never = Fixed(vec![tree(&[])], Default::default());
        let mut d = Device {
            tree: &never,
            sink: &mut rec,
            sleep: &mut sleep,
        };
        assert_eq!(
            call(
                "wait_for",
                &json!({"label": "Done", "timeout_ms": 0}),
                &mut d
            ),
            Err(ToolError::Timeout)
        );
    }

    #[test]
    fn the_tool_list_matches_the_dispatch() {
        let names: Vec<String> = descriptors()
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            TOOLS.iter().map(|s| s.to_string()).collect::<Vec<_>>()
        );
    }
}
