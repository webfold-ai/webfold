use serde_json::{json, Value};

use crate::agent::{ActResult, ActionKind};
use crate::error::ActError;
use crate::node::NodeRef;
use crate::tree::Perception;

/// Action names, in preference order, that all mean "activate this element" in the AT-SPI2
/// `Action` interface. GTK buttons say `click`, check boxes say `toggle` or `click`, combo boxes
/// say `press`, menu entries say `activate`. Index 0 is the documented fallback for a single-action
/// object whose name we do not recognise — we act, and we report which name we acted through, so
/// a surprising effect is visible in the evidence rather than silently attributed.
const CLICK_ACTION_NAMES: &[&str] = &["click", "toggle", "press", "activate", "jump", "switch"];

/// How many action indices [`probe`] will ask about before giving up. AT-SPI2's `NActions` is a
/// D-Bus *property*, and the atk-bridge on this host does not serve `Properties.Get` at all
/// ("Invalid member name"), so the count cannot be read — it is discovered by asking for names by
/// index until one is refused. Eight is far above any real toolkit's action count and bounds the
/// scan on a pathologically chatty object.
const MAX_ACTION_SCAN: i32 = 8;

/// What one observed element can actually be asked to do, read from the interfaces it really
/// implements (`Accessible.GetInterfaces`) rather than guessed from its role name. A role called
/// "button" with no `Action` interface is a real case on the bus, and the offers say so.
#[derive(Debug, Clone, Default)]
pub struct NodeCaps {
    /// `Action` interface action names, in the object's own index order.
    pub actions: Vec<String>,
    pub has_text: bool,
    pub editable: bool,
    pub has_selection: bool,
    /// Selection children as `(child_index, name)` — the real index space of `Selection.select_child`.
    pub selection_children: Vec<(i32, String)>,
    pub value: Option<f64>,
    pub value_range: Option<(f64, f64)>,
    pub text: Option<String>,
}

impl NodeCaps {
    /// Index of the action to use for [`ActionKind::Click`], if any action exists at all.
    pub fn click_index(&self) -> Option<usize> {
        if self.actions.is_empty() {
            return None;
        }
        CLICK_ACTION_NAMES
            .iter()
            .find_map(|wanted| {
                self.actions
                    .iter()
                    .position(|a| a.eq_ignore_ascii_case(wanted))
            })
            .or(Some(0))
    }

    pub fn can_click(&self) -> bool {
        self.click_index().is_some()
    }
}

/// Reads an element's interfaces. Every probe is allowed to fail: an object that does not
/// implement `Text` or `Selection` is ordinary tree shape, not an error, so an absent interface
/// is recorded as absence rather than propagated as a fault.
pub async fn probe(perception: &Perception, node: &NodeRef) -> NodeCaps {
    let mut caps = NodeCaps::default();
    let Some(proxy) = perception.accessible_of(node).await else {
        return caps;
    };

    // Presence is proven by making the interface's own (non-destructive) call and seeing whether
    // it answers, NOT by trusting `Accessible.GetInterfaces`. That is a measured decision, not a
    // style one: on this host a live GTK3 window reported `GetInterfaces` without `Action` for
    // every button in it, while `Action.do_action` on the same objects worked fine. Asking the
    // interface is the only answer that cannot under-report. Every probe below is read-only or
    // an explicitly empty write, so probing never changes what the user sees.
    if let Some(action) = perception.action_of(node).await {
        for i in 0..MAX_ACTION_SCAN {
            match action.get_name(i).await {
                Ok(name) => caps.actions.push(name),
                // Out of range: the count is the first index that refuses.
                Err(_) => break,
            }
        }
    }

    if let Some(text) = perception.text_of(node).await {
        if let Ok(count) = text.character_count().await {
            if count >= 0 {
                caps.has_text = true;
                // Bounded read: a document widget's full text is not what an agent needs to
                // choose a target, and an unbounded `GetText(0,-1)` on a large buffer is a real
                // cost on the bus. 200 characters is the observation window.
                let limit = count.min(200);
                caps.text = text.get_text(0, limit).await.ok();
            }
        }
    }

    // `EditableText` has no read-only probe: inserting an empty string at the current caret is a
    // documented no-op that still answers "is this interface implemented?". Nothing is typed,
    // nothing moves.
    if let Some(et) = perception.editable_text_of(node).await {
        let caret = match perception.text_of(node).await {
            Some(text) => text.character_count().await.unwrap_or(0).max(0),
            None => 0,
        };
        caps.editable = et.insert_text(caret, "", 0).await.unwrap_or(false);
    }

    // `NSelectedChildren` is a property too, so presence is proven by a real read:
    // `IsChildSelected(0)` on an object that has at least one child. Non-destructive.
    let child_count = proxy.child_count().await.unwrap_or(0);
    let mut has_selection = false;
    if child_count > 0 {
        if let Some(selection) = perception.selection_of(node).await {
            has_selection = selection.is_child_selected(0).await.is_ok();
        }
    }
    if has_selection {
        caps.has_selection = true;
        for i in 0..child_count {
            let Ok(child) = proxy.get_child_at_index(i).await else {
                continue;
            };
            // `ObjectPath`'s owned-string form is what this API takes; the allocation is per
            // child of a bounded list.
            #[allow(clippy::unnecessary_to_owned)]
            let name = perception
                .node_name_at(&child.name.to_string(), &child.path.to_string())
                .await
                .unwrap_or_default();
            caps.selection_children.push((i, name));
        }
    }

    if let Some(value) = perception.value_of(node).await {
        if let Ok(v) = value.current_value().await {
            caps.value = Some(v);
            caps.value_range = match (value.minimum_value().await, value.maximum_value().await) {
                (Ok(min), Ok(max)) => Some((min, max)),
                _ => None,
            };
        }
    }

    caps
}

/// What actually carried an action out, reported in the response so an effect can be attributed
/// to a real interface call rather than to "the adapter did something".
#[derive(Debug, Clone)]
pub struct Performed {
    pub mechanism: String,
    pub accepted: bool,
    pub detail: Value,
}

/// Outcome of an action that this crate can carry out itself, or that needs synthesized HID
/// events. `key`/`scroll` have no accessibility-interface equivalent — synthesizing them is
/// genuinely `/dev/uinput` work, owned by `uinput-action` — so instead of pretending (or
/// quietly substituting a centre-click, which is a different act) this hands the request up to
/// the layer that owns a pointer/keyboard. When that layer has none, the caller turns it into an
/// explicit `actuation_failed`.
#[derive(Debug, Clone)]
pub enum Actuation {
    Done(Performed),
    NeedsUinput {
        kind: ActionKind,
        data: Option<Value>,
    },
}

/// Carries out one action against one element, having already been handed a revalidated,
/// in-scope element by [`crate::session::DesktopSession`]. This function does no freshness or
/// scoping checks of its own — deliberately, so there is exactly one place those checks live.
pub async fn perform(
    perception: &Perception,
    node: &NodeRef,
    kind: ActionKind,
    data: Option<&Value>,
    uinput_available: bool,
) -> ActResult<Actuation> {
    let proxy = perception.accessible_of(node).await.ok_or_else(|| {
        ActError::actuation_failed(
            "actuation",
            "element became unreachable between revalidation and actuation",
        )
    })?;

    match kind {
        ActionKind::Click => {
            let action = perception.action_of(node).await.ok_or_else(|| {
                ActError::actuation_failed(
                    "click",
                    "element does not implement org.a11y.atspi.Action",
                )
            })?;
            let mut names = Vec::new();
            for i in 0..MAX_ACTION_SCAN {
                match action.get_name(i).await {
                    Ok(name) => names.push(name),
                    Err(_) => break,
                }
            }
            let caps = NodeCaps {
                actions: names,
                ..NodeCaps::default()
            };
            let index = caps.click_index().ok_or_else(|| {
                ActError::actuation_failed(
                    "click",
                    "element implements Action but exposes no action",
                )
            })?;
            let name = caps.actions.get(index).cloned().unwrap_or_default();
            let accepted = action.do_action(index as i32).await.map_err(|e| {
                ActError::actuation_failed("click", format!("do_action({index}) failed: {e}"))
            })?;
            if !accepted {
                return Err(ActError::actuation_failed(
                    "click",
                    format!("the application refused do_action({index}) for {name}"),
                ));
            }
            Ok(Actuation::Done(Performed {
                mechanism: format!("org.a11y.atspi.Action#do_action({index} {name:?})"),
                accepted,
                detail: json!({ "action_index": index, "action_name": name }),
            }))
        }
        ActionKind::Fill => {
            let text = data
                .and_then(|d| d.get("text"))
                .and_then(|t| t.as_str())
                .ok_or_else(|| ActError::unsupported_action("fill", "no data.text supplied"))?;
            let et = perception.editable_text_of(node).await.ok_or_else(|| {
                ActError::actuation_failed(
                    "fill",
                    "element does not implement org.a11y.atspi.EditableText",
                )
            })?;
            let accepted = et.set_text_contents(text).await.map_err(|e| {
                ActError::actuation_failed("fill", format!("set_text_contents failed: {e}"))
            })?;
            if !accepted {
                return Err(ActError::actuation_failed(
                    "fill",
                    "the application refused set_text_contents",
                ));
            }
            Ok(Actuation::Done(Performed {
                mechanism: "org.a11y.atspi.EditableText#set_text_contents".to_string(),
                accepted,
                detail: json!({ "chars": text.chars().count() }),
            }))
        }
        ActionKind::Select => {
            let selection_index = data
                .and_then(|d| d.get("child_index"))
                .and_then(|i| i.as_i64());
            if let Some(index) = selection_index {
                let selection = perception.selection_of(node).await.ok_or_else(|| {
                    ActError::actuation_failed(
                        "select",
                        "element does not implement org.a11y.atspi.Selection",
                    )
                })?;
                let accepted = selection.select_child(index as i32).await.map_err(|e| {
                    ActError::actuation_failed(
                        "select",
                        format!("select_child({index}) failed: {e}"),
                    )
                })?;
                if !accepted {
                    return Err(ActError::actuation_failed(
                        "select",
                        format!("the application refused select_child({index})"),
                    ));
                }
                return Ok(Actuation::Done(Performed {
                    mechanism: format!("org.a11y.atspi.Selection#select_child({index})"),
                    accepted,
                    detail: json!({ "child_index": index }),
                }));
            }
            let wanted = data
                .and_then(|d| d.get("value"))
                .and_then(|v| v.as_f64())
                .ok_or_else(|| {
                    ActError::unsupported_action(
                        "select",
                        "no data.child_index or data.value supplied",
                    )
                })?;
            let value = perception.value_of(node).await.ok_or_else(|| {
                ActError::actuation_failed(
                    "select",
                    "element does not implement org.a11y.atspi.Value",
                )
            })?;
            value.set_current_value(wanted).await.map_err(|e| {
                ActError::actuation_failed(
                    "select",
                    format!("set_current_value({wanted}) failed: {e}"),
                )
            })?;
            Ok(Actuation::Done(Performed {
                mechanism: format!("org.a11y.atspi.Value#set_current_value({wanted})"),
                accepted: true,
                detail: json!({ "value": wanted }),
            }))
        }
        ActionKind::Key | ActionKind::Scroll => {
            // `uinput_available` is informational here: the real question is whether the caller
            // owns an actuator, which it answers by implementing `UinputActuator`. This crate
            // deliberately holds no pointer/keyboard of its own.
            let _ = uinput_available;
            let _ = &proxy;
            Ok(Actuation::NeedsUinput {
                kind,
                data: data.cloned(),
            })
        }
        ActionKind::Expand => Err(ActError::unsupported_action(
            "expand",
            "expansion is an observation operation (expand_element), not a side effect",
        )),
    }
}
