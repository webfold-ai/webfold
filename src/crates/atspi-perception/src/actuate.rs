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
    /// The names of the children `IsChildSelected` reports as selected. This, not every child, is
    /// what a selection changes, so it is what a before/after snapshot must compare.
    pub selected_children: Vec<String>,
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
            // An object whose single action has a name we do not recognise: act, and report the
            // name used. With several unrecognised actions there is nothing to guess from (a GTK 4
            // label offers `clipboard.copy`, `menu.popup`, …; none of them is "click").
            .or((self.actions.len() == 1).then_some(0))
    }

    pub fn can_click(&self) -> bool {
        self.click_index().is_some()
    }
}

/// Reads an element's interfaces. Every probe is allowed to fail: an object that does not
/// implement `Text` or `Selection` is ordinary tree shape, not an error, so an absent interface
/// is recorded as absence rather than propagated as a fault.
pub async fn probe(perception: &Perception, node: &NodeRef) -> NodeCaps {
    probe_with(perception, node, true).await
}

/// [`probe`] with the choice of reading `GetInterfaces` first (`true`, what [`probe`] does) or
/// asking every interface (`false`). Exposed so a test can check, against a real toolkit, that the
/// shortcut loses nothing.
pub async fn probe_with(perception: &Perception, node: &NodeRef, use_listing: bool) -> NodeCaps {
    let mut caps = NodeCaps::default();
    // An application that just stopped answering is not asked again element by element.
    if perception.is_hung(&node.bus_name) {
        return caps;
    }
    let Some(proxy) = perception.accessible_of(node).await else {
        return caps;
    };

    // Presence is proven by making the interface's own (non-destructive) call and seeing whether
    // it answers, NOT by trusting `Accessible.GetInterfaces`. That is a measured decision, not a
    // style one: on this host a live GTK3 window reported `GetInterfaces` without `Action` for
    // every button in it, while `Action.do_action` on the same objects worked fine. Asking the
    // interface is the only answer that cannot under-report. Every probe below is read-only or
    // an explicitly empty write, so probing never changes what the user sees.
    //
    // `GetInterfaces` is trusted only for what it names, never for what it leaves out of `Action`
    // (the measured under-reporter above): an interface it does not list is not probed, which
    // spares a leaf label or panel six calls. If it cannot be read, everything is probed. The
    // interfaces are independent of each other, so they are asked together.
    let listed = if use_listing {
        proxy.get_interfaces().await.ok()
    } else {
        None
    };
    let wants = |i: atspi::Interface| listed.is_none_or(|set| set.contains(i));
    let (actions, text, selection, value) = tokio::join!(
        probe_actions(perception, node),
        async {
            if wants(atspi::Interface::Text) || wants(atspi::Interface::EditableText) {
                probe_text(perception, node).await
            } else {
                (false, None, false)
            }
        },
        async {
            if wants(atspi::Interface::Selection) {
                probe_selection(perception, node, &proxy).await
            } else {
                None
            }
        },
        async {
            if wants(atspi::Interface::Value) {
                probe_value(perception, node).await
            } else {
                None
            }
        },
    );
    caps.actions = actions;
    (caps.has_text, caps.text, caps.editable) = text;
    if let Some((children, selected)) = selection {
        caps.has_selection = true;
        caps.selection_children = children;
        caps.selected_children = selected;
    }
    if let Some((v, range)) = value {
        caps.value = Some(v);
        caps.value_range = range;
    }
    caps
}

async fn probe_actions(perception: &Perception, node: &NodeRef) -> Vec<String> {
    let mut actions = Vec::new();
    if let Some(action) = perception.action_of(node).await {
        for i in 0..MAX_ACTION_SCAN {
            match action.get_name(i).await {
                Ok(name) => actions.push(name),
                // Out of range: the count is the first index that refuses.
                Err(e) => {
                    perception.note_if_unresponsive(&node.bus_name, &e);
                    break;
                }
            }
        }
    }
    actions
}

/// `(has_text, text, editable)`.
async fn probe_text(perception: &Perception, node: &NodeRef) -> (bool, Option<String>, bool) {
    let mut has_text = false;
    let mut text_value = None;
    let mut caret = 0;
    if let Some(text) = perception.text_of(node).await {
        match text.character_count().await {
            Ok(count) if count >= 0 => {
                has_text = true;
                caret = count;
                // Bounded read: a document widget's full text is not what an agent needs to
                // choose a target, and an unbounded `GetText(0,-1)` on a large buffer is a real
                // cost on the bus. 200 characters is the observation window.
                let limit = count.min(200);
                text_value = text.get_text(0, limit).await.ok();
            }
            Ok(_) => {}
            Err(e) => perception.note_if_unresponsive(&node.bus_name, &e),
        }
    }
    if perception.is_hung(&node.bus_name) {
        return (has_text, text_value, false);
    }

    // `EditableText` has no read-only probe: inserting an empty string at the current caret is a
    // documented no-op that still answers "is this interface implemented?". Nothing is typed,
    // nothing moves.
    let editable = match perception.editable_text_of(node).await {
        Some(et) => et.insert_text(caret.max(0), "", 0).await.unwrap_or(false),
        None => false,
    };
    (has_text, text_value, editable)
}

/// `(children as (index, name), the names of those selected)` when the element is a selection.
#[allow(clippy::type_complexity)]
async fn probe_selection(
    perception: &Perception,
    node: &NodeRef,
    proxy: &atspi::proxy::accessible::AccessibleProxy<'_>,
) -> Option<(Vec<(i32, String)>, Vec<String>)> {
    // `NSelectedChildren` is a property too, so presence is proven by a real read:
    // `IsChildSelected(0)` on an object that has at least one child. Non-destructive.
    let child_count = proxy.child_count().await.unwrap_or(0);
    if child_count == 0 {
        return None;
    }
    let selection = perception.selection_of(node).await?;
    selection.is_child_selected(0).await.ok()?;
    let mut children = Vec::new();
    let mut selected = Vec::new();
    for i in 0..child_count {
        let Ok(child) = proxy.get_child_at_index(i).await else {
            continue;
        };
        // A child with no bus name cannot be addressed; it keeps its index in the list (the
        // index is part of the offer) with an empty name.
        let name = match crate::tree::ref_parts(&child) {
            Some((bus_name, object_path)) => perception
                .node_name_at(&bus_name, &object_path)
                .await
                .unwrap_or_default(),
            None => String::new(),
        };
        if selection.is_child_selected(i).await.unwrap_or(false) {
            selected.push(name.clone());
        }
        children.push((i, name));
    }
    Some((children, selected))
}

/// `(value, (minimum, maximum))`.
async fn probe_value(perception: &Perception, node: &NodeRef) -> Option<(f64, Option<(f64, f64)>)> {
    let value = perception.value_of(node).await?;
    let v = value.current_value().await.ok()?;
    let range = match (value.minimum_value().await, value.maximum_value().await) {
        (Ok(min), Ok(max)) => Some((min, max)),
        _ => None,
    };
    Some((v, range))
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
/// genuinely `/dev/uinput` work, owned by `atspi-perception::uinput` — so instead of pretending (or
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

/// What a [`crate::session::UinputActuator`] is asked to synthesize: the action, its data, and
/// the on-screen geometry it must aim at. The geometry is read from the live element, after
/// revalidation, so the actuator never aims at a stale rectangle. `to` is set only for `drag`.
#[derive(Debug, Clone)]
pub struct HidRequest {
    pub kind: ActionKind,
    pub data: Option<Value>,
    pub from: Option<crate::node::Bounds>,
    pub to: Option<crate::node::Bounds>,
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
        ActionKind::Key | ActionKind::Scroll | ActionKind::Drag => {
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
        // Focus is Component.grab_focus. The application decides whether it takes focus, so a
        // refusal is reported as one, never assumed to have moved focus.
        ActionKind::Focus => {
            let component = perception.component_of(node).await.ok_or_else(|| {
                ActError::actuation_failed(
                    "focus",
                    "element does not implement org.a11y.atspi.Component",
                )
            })?;
            // GTK 4 answers `NotSupported` and some toolkits refuse: where a pointer is available,
            // a click on the element is how a person would focus it.
            let accepted = match component.grab_focus().await {
                Ok(true) => true,
                Ok(false) if uinput_available => {
                    return Ok(Actuation::NeedsUinput { kind, data: None });
                }
                Err(e) if uinput_available && !crate::tree::is_unresponsive(&e) => {
                    return Ok(Actuation::NeedsUinput { kind, data: None });
                }
                Ok(false) => false,
                Err(e) => {
                    return Err(ActError::actuation_failed(
                        "focus",
                        format!("grab_focus failed: {e}"),
                    ));
                }
            };
            if !accepted {
                return Err(ActError::actuation_failed(
                    "focus",
                    "the application refused grab_focus",
                ));
            }
            Ok(Actuation::Done(Performed {
                mechanism: "org.a11y.atspi.Component#grab_focus".to_string(),
                accepted,
                detail: json!({}),
            }))
        }
        ActionKind::Expand => Err(ActError::unsupported_action(
            "expand",
            "expansion is an observation operation (expand_element), not a side effect",
        )),
        // SetValue is the semantic form of "set this element's value".
        // For an EditableText (text input, textarea, content-editable),
        // this is `set_text_contents` — the same primitive Fill uses;
        // the wire spelling is "setvalue" so the model can name it
        // explicitly without having to know that "fill" is also
        // value-setting. For non-EditableText the action name is
        // not universal (some toolkits expose "set-text", others
        // "set", others nothing), so we fail with the standard
        // unsupported-action error rather than guess.
        ActionKind::SetValue => {
            let text = data
                .and_then(|d| d.get("text"))
                .and_then(|t| t.as_str())
                .ok_or_else(|| ActError::unsupported_action("setvalue", "no data.text supplied"))?;
            let et = perception.editable_text_of(node).await.ok_or_else(|| {
                ActError::actuation_failed(
                    "setvalue",
                    "element does not implement org.a11y.atspi.EditableText",
                )
            })?;
            let accepted = et.set_text_contents(text).await.map_err(|e| {
                ActError::actuation_failed("setvalue", format!("set_text_contents failed: {e}"))
            })?;
            if !accepted {
                return Err(ActError::actuation_failed(
                    "setvalue",
                    "the application refused set_text_contents",
                ));
            }
            Ok(Actuation::Done(Performed {
                mechanism: "org.a11y.atspi.EditableText#set_text_contents".to_string(),
                accepted,
                detail: json!({ "chars": text.chars().count() }),
            }))
        }
        // PerformAction is "do the element's default action" — the one
        // a sighted user would trigger by pressing Enter. The priority
        // order matches the click-target heuristics: "click" first,
        // then "activate" / "press" / "jump" / "switch" / "toggle"
        // (in that order), and finally the element's first-listed
        // action as the fallback. This is the SWOT-identified
        // "performAction" gap; the implementation is just the click
        // path with a different default-action selection.
        ActionKind::Perform => {
            let action = perception.action_of(node).await.ok_or_else(|| {
                ActError::actuation_failed(
                    "perform",
                    "element does not implement org.a11y.atspi.Action",
                )
            })?;
            // Discover the available actions, then pick the default.
            // The action's `get_name(i)` is the only public way to
            // enumerate; we walk 0..MAX_ACTION_SCAN, taking the first
            // name that comes back, and pick the action matching the
            // priority list or the first-listed if no priority match.
            const PERFORM_PRIORITY: &[&str] =
                &["click", "activate", "press", "jump", "switch", "toggle"];
            let mut first_name: Option<String> = None;
            let mut first_index: i32 = 0;
            let mut chosen: Option<(i32, String)> = None;
            for i in 0..MAX_ACTION_SCAN {
                match action.get_name(i).await {
                    Ok(name) => {
                        if first_name.is_none() {
                            first_name = Some(name.clone());
                            first_index = i;
                        }
                        if chosen.is_none() {
                            let lower = name.to_ascii_lowercase();
                            if PERFORM_PRIORITY.iter().any(|w| *w == lower) {
                                chosen = Some((i, name));
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            let (index, name) = chosen.unwrap_or_else(|| {
                (
                    first_index,
                    first_name.unwrap_or_else(|| "<unknown>".to_string()),
                )
            });
            let accepted = action.do_action(index).await.map_err(|e| {
                ActError::actuation_failed(
                    "perform",
                    format!("do_action({index} {name:?}) failed: {e}"),
                )
            });
            match accepted {
                Ok(true) => Ok(Actuation::Done(Performed {
                    mechanism: format!("org.a11y.atspi.Action#do_action({index} {name:?})"),
                    accepted: true,
                    detail: json!({ "action_index": index, "action_name": name }),
                })),
                Ok(false) => Err(ActError::actuation_failed(
                    "perform",
                    format!("the application refused do_action({index}) for {name}"),
                )),
                Err(e) => Err(ActError::actuation_failed(
                    "perform",
                    format!("do_action({index}) failed: {e}"),
                )),
            }
        }
    }
}

#[cfg(test)]
mod setvalue_perform_tests {
    use super::*;

    #[test]
    fn setvalue_parse_round_trips() {
        // Wire spellings: "setvalue", "set_value", "set-value" all
        // map to ActionKind::SetValue. The canonical wire spelling
        // is "setvalue" (matches the SWOT doc's token name).
        for wire in ["setvalue", "set_value", "set-value"] {
            assert_eq!(ActionKind::parse(wire).unwrap(), ActionKind::SetValue);
        }
        // And the as_str round-trips.
        assert_eq!(ActionKind::SetValue.as_str(), "setvalue");
    }

    #[test]
    fn perform_parse_round_trips() {
        for wire in ["perform", "perform_action", "performaction"] {
            assert_eq!(ActionKind::parse(wire).unwrap(), ActionKind::Perform);
        }
        assert_eq!(ActionKind::Perform.as_str(), "perform");
    }

    #[test]
    fn setvalue_perform_serialize_to_wire_spelling() {
        // The serde rename_all = "lowercase" means SetValue →
        // "setvalue" and Perform → "perform" on the wire (the
        // PascalCase names map via the rename). The test pins that
        // mapping so a future serde rename change gets caught.
        assert_eq!(
            serde_json::to_value(ActionKind::SetValue).unwrap(),
            serde_json::json!("setvalue")
        );
        assert_eq!(
            serde_json::to_value(ActionKind::Perform).unwrap(),
            serde_json::json!("perform")
        );
    }
}
