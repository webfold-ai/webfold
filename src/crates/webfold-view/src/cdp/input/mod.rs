//! The Input domain: mouse, wheel, touch and keyboard events delivered to the page through the
//! engine, with real focus, hover, scroll, form-control and navigation side effects.
//!
//! Events reach page JS: inline `on<event>` handlers and `addEventListener` listeners run via
//! `Engine::dispatch_dom_event`, with bubbling and an event object (`event.key`, `clientX`, ...).
//! The engine has no `preventDefault`, so default actions (click navigation, checkbox toggle,
//! form submission, text insertion) always run after the listeners.

use super::*;
use crate::dom::Document;

mod forms;
pub(super) use forms::select_option;
pub(super) use keyboard::move_focus;
mod keyboard;

pub(super) use forms::{
    ancestors_or_self, click_default_action, download_attr_honoured, implicit_submit, resolve_url,
};
pub use forms::{
    click_default, parse_postback, plan_postback, plan_submission, postback_form, ClickDefault,
    Submission,
};
pub(in crate::cdp) use forms::{form_controls, is_submit_control, owner_form, send_form};
pub(super) use keyboard::{
    input_dispatch_key_event, input_insert_text, insert_into, set_control_value,
};

type R = Result<Value, (i64, String)>;

pub(super) fn bad(msg: &str) -> (i64, String) {
    (-32000, msg.to_string())
}

pub(super) async fn read_doc<T>(
    session: &Session,
    id: u64,
    f: impl FnOnce(&Document) -> T,
) -> Result<T, (i64, String)> {
    session
        .engine
        .lock()
        .await
        .with_document(id, f)
        .ok_or_else(|| bad("no document"))
}

pub(super) async fn write_doc<T>(
    session: &Session,
    id: u64,
    f: impl FnOnce(&mut Document) -> T,
) -> Result<T, (i64, String)> {
    session
        .engine
        .lock()
        .await
        .with_document_mut(id, f)
        .ok_or_else(|| bad("no document"))
}

pub(super) fn num(n: f64) -> SgValue {
    SgValue::Num(n as i64)
}

/// Dispatch a DOM event at `idx` through the engine.
pub(in crate::cdp) async fn fire(
    session: &Session,
    id: u64,
    idx: usize,
    name: &str,
    bubbles: bool,
    fields: Vec<(String, SgValue)>,
) -> Result<(), (i64, String)> {
    session
        .engine
        .lock()
        .await
        .dispatch_dom_event(id, idx, name, bubbles, fields)
        .map_err(|e| bad(&e))
}

/// Modifier bitmask (1 alt, 2 ctrl, 4 meta, 8 shift) as event fields.
pub(super) fn modifier_fields(mods: i64) -> Vec<(String, SgValue)> {
    vec![
        ("altKey".into(), SgValue::Bool(mods & 1 != 0)),
        ("ctrlKey".into(), SgValue::Bool(mods & 2 != 0)),
        ("metaKey".into(), SgValue::Bool(mods & 4 != 0)),
        ("shiftKey".into(), SgValue::Bool(mods & 8 != 0)),
    ]
}

struct Pointer {
    x: f64,
    y: f64,
    button: i64,
    buttons: i64,
    detail: i64,
    mods: i64,
}

fn button_index(name: &str) -> i64 {
    match name {
        "middle" => 1,
        "right" => 2,
        "back" => 3,
        "forward" => 4,
        _ => 0,
    }
}

fn button_mask(index: i64) -> i64 {
    match index {
        0 => 1,
        1 => 4,
        2 => 2,
        3 => 8,
        _ => 16,
    }
}

fn pointer_fields(p: &Pointer) -> Vec<(String, SgValue)> {
    let mut f = vec![
        ("clientX".to_string(), num(p.x)),
        ("clientY".to_string(), num(p.y)),
        ("screenX".to_string(), num(p.x)),
        ("screenY".to_string(), num(p.y)),
        ("pageX".to_string(), num(p.x)),
        ("pageY".to_string(), num(p.y)),
        ("button".to_string(), SgValue::Num(p.button)),
        ("buttons".to_string(), SgValue::Num(p.buttons)),
        ("detail".to_string(), SgValue::Num(p.detail)),
    ];
    f.extend(modifier_fields(p.mods));
    f
}

/// Element under the viewport point, via layout hit testing.
async fn element_at(
    session: &mut Session,
    id: u64,
    x: f64,
    y: f64,
) -> Result<Option<usize>, (i64, String)> {
    let v = view(session, id).await?;
    read_doc(session, id, |doc| hit_test(doc, &v, x, y)).await
}

pub(super) async fn input_dispatch_mouse_event(session: &mut Session, params: &Value) -> R {
    let event_type = params["type"]
        .as_str()
        .ok_or((-32602, "missing type".to_string()))?
        .to_string();
    let id = target_id(session)?;
    let x = params["x"].as_f64().unwrap_or(0.0);
    let y = params["y"].as_f64().unwrap_or(0.0);
    let button = button_index(params["button"].as_str().unwrap_or("none"));
    let mods = params["modifiers"].as_i64().unwrap_or(0);
    let click_count = params["clickCount"].as_i64().unwrap_or(0);
    {
        let st = session.page_state(id);
        st.mouse_x = x;
        st.mouse_y = y;
    }
    let target = element_at(session, id, x, y).await?;
    let result = match event_type.as_str() {
        "mouseMoved" => mouse_moved(session, id, target, x, y, mods).await,
        "mousePressed" => mouse_pressed(session, id, target, x, y, button, click_count, mods).await,
        "mouseReleased" => {
            mouse_released(session, id, target, x, y, button, click_count, mods).await
        }
        "mouseWheel" => {
            let dx = params["deltaX"].as_f64().unwrap_or(0.0);
            let dy = params["deltaY"].as_f64().unwrap_or(0.0);
            mouse_wheel(session, id, target, x, y, dx, dy, mods).await
        }
        other => Err((-32602, format!("Unknown mouse event type: {other}"))),
    };
    flush_page_events(session, id).await;
    result?;
    Ok(empty())
}

async fn mouse_moved(
    session: &mut Session,
    id: u64,
    target: Option<usize>,
    x: f64,
    y: f64,
    mods: i64,
) -> Result<(), (i64, String)> {
    let buttons = session.page_state(id).mouse_buttons;
    let p = Pointer {
        x,
        y,
        button: 0,
        buttons,
        detail: 0,
        mods,
    };
    let old = session.page_state(id).hover;
    if old != target {
        if let Some(o) = old {
            fire(session, id, o, "mouseout", true, pointer_fields(&p)).await?;
            fire(session, id, o, "mouseleave", false, pointer_fields(&p)).await?;
        }
        if let Some(t) = target {
            fire(session, id, t, "mouseover", true, pointer_fields(&p)).await?;
            fire(session, id, t, "mouseenter", false, pointer_fields(&p)).await?;
        }
        session.page_state(id).hover = target;
    }
    if let Some(t) = target {
        fire(session, id, t, "mousemove", true, pointer_fields(&p)).await?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn mouse_pressed(
    session: &mut Session,
    id: u64,
    target: Option<usize>,
    x: f64,
    y: f64,
    button: i64,
    count: i64,
    mods: i64,
) -> Result<(), (i64, String)> {
    // The pointer arrives at the press position first (a client that clicks without moving).
    if session.page_state(id).hover != target {
        mouse_moved(session, id, target, x, y, mods).await?;
    }
    let buttons = {
        let st = session.page_state(id);
        st.mouse_buttons |= button_mask(button);
        st.press_target = target;
        st.mouse_buttons
    };
    let p = Pointer {
        x,
        y,
        button,
        buttons,
        detail: count.max(1),
        mods,
    };
    let Some(t) = target else { return Ok(()) };
    fire(session, id, t, "mousedown", true, pointer_fields(&p)).await?;
    if button == 0 {
        // mousedown focuses the nearest focusable ancestor, or blurs the active element
        let focus_to = read_doc(session, id, |doc| {
            let mut cur = Some(t);
            while let Some(i) = cur {
                if crate::engine::can_receive_focus(doc, i) {
                    return Some(i);
                }
                cur = doc.elements.get(i).and_then(|e| e.node.parent);
            }
            None
        })
        .await?;
        keyboard::move_focus(session, id, focus_to).await?;
        session.page_state(id).selected_all = None;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn mouse_released(
    session: &mut Session,
    id: u64,
    target: Option<usize>,
    x: f64,
    y: f64,
    button: i64,
    count: i64,
    mods: i64,
) -> Result<(), (i64, String)> {
    let (buttons, pressed_on) = {
        let st = session.page_state(id);
        st.mouse_buttons &= !button_mask(button);
        (st.mouse_buttons, st.press_target.take())
    };
    let p = Pointer {
        x,
        y,
        button,
        buttons,
        detail: count.max(1),
        mods,
    };
    let Some(t) = target else { return Ok(()) };
    fire(session, id, t, "mouseup", true, pointer_fields(&p)).await?;
    // A click needs the press and release on the same element (or one containing the other).
    let same = match pressed_on {
        Some(p_idx) => {
            p_idx == t
                || read_doc(session, id, |doc| {
                    let contains = |outer: usize, inner: usize| {
                        let mut cur = Some(inner);
                        while let Some(i) = cur {
                            if i == outer {
                                return true;
                            }
                            cur = doc.elements.get(i).and_then(|e| e.node.parent);
                        }
                        false
                    };
                    contains(p_idx, t) || contains(t, p_idx)
                })
                .await?
        }
        None => false,
    };
    if !same {
        return Ok(());
    }
    let click_target = common_target(session, id, pressed_on.unwrap_or(t), t).await?;
    match button {
        0 => {
            fire(session, id, click_target, "click", true, pointer_fields(&p)).await?;
            if count >= 2 {
                fire(
                    session,
                    id,
                    click_target,
                    "dblclick",
                    true,
                    pointer_fields(&p),
                )
                .await?;
            }
            forms::click_default_action(session, id, click_target).await?;
        }
        2 => {
            fire(
                session,
                id,
                click_target,
                "contextmenu",
                true,
                pointer_fields(&p),
            )
            .await?;
        }
        _ => {
            fire(
                session,
                id,
                click_target,
                "auxclick",
                true,
                pointer_fields(&p),
            )
            .await?;
        }
    }
    Ok(())
}

/// The element that contains the other of `a` and `b` (the click target of a drag within it).
async fn common_target(
    session: &Session,
    id: u64,
    a: usize,
    b: usize,
) -> Result<usize, (i64, String)> {
    read_doc(session, id, |doc| {
        let mut cur = Some(b);
        while let Some(i) = cur {
            if i == a {
                return a;
            }
            cur = doc.elements.get(i).and_then(|e| e.node.parent);
        }
        b
    })
    .await
}

#[allow(clippy::too_many_arguments)]
async fn mouse_wheel(
    session: &mut Session,
    id: u64,
    target: Option<usize>,
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
    mods: i64,
) -> Result<(), (i64, String)> {
    let buttons = session.page_state(id).mouse_buttons;
    let p = Pointer {
        x,
        y,
        button: 0,
        buttons,
        detail: 0,
        mods,
    };
    if let Some(t) = target {
        let mut f = pointer_fields(&p);
        f.push(("deltaX".into(), num(dx)));
        f.push(("deltaY".into(), num(dy)));
        fire(session, id, t, "wheel", true, f).await?;
    }
    let v = view(session, id).await?;
    let (cw, ch) = v.content_size();
    let nx = (v.scroll_x + dx as i64).clamp(0, (cw - v.vw).max(0));
    let ny = (v.scroll_y + dy as i64).clamp(0, (ch - v.vh).max(0));
    if (nx, ny) != (v.scroll_x, v.scroll_y) {
        let st = session.page_state(id);
        st.scroll_x = nx;
        st.scroll_y = ny;
        push_env(session, id).await;
        let root = read_doc(session, id, |d| d.document_element).await?;
        if let Some(r) = root {
            fire(session, id, r, "scroll", false, Vec::new()).await?;
        }
    }
    Ok(())
}

/// `Input.dispatchTouchEvent`: touch events at the hit element; a short touch (start and end
/// within 10 CSS pixels) also produces the tap's mouse events and click, as browsers do.
pub(super) async fn input_dispatch_touch_event(session: &mut Session, params: &Value) -> R {
    let kind = params["type"]
        .as_str()
        .ok_or((-32602, "missing type".to_string()))?
        .to_string();
    let id = target_id(session)?;
    let points = params["touchPoints"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mods = params["modifiers"].as_i64().unwrap_or(0);
    let first = points.first();
    let (x, y) = first
        .map(|p| {
            (
                p["x"].as_f64().unwrap_or(0.0),
                p["y"].as_f64().unwrap_or(0.0),
            )
        })
        .unwrap_or((0.0, 0.0));
    let (event, tap_end) = match kind.as_str() {
        "touchStart" => ("touchstart", false),
        "touchMove" => ("touchmove", false),
        "touchEnd" => ("touchend", true),
        "touchCancel" => ("touchcancel", false),
        other => return Err((-32602, format!("Unknown touch event type: {other}"))),
    };
    let at = if points.is_empty() {
        session.page_state(id).touch_start.unwrap_or((x, y))
    } else {
        (x, y)
    };
    let target = element_at(session, id, at.0, at.1).await?;
    if let Some(t) = target {
        let mut f = vec![
            ("touches".to_string(), SgValue::Num(points.len() as i64)),
            ("clientX".to_string(), num(at.0)),
            ("clientY".to_string(), num(at.1)),
        ];
        f.extend(modifier_fields(mods));
        fire(session, id, t, event, true, f).await?;
    }
    if kind == "touchStart" {
        session.page_state(id).touch_start = Some((x, y));
    }
    if tap_end {
        let start = session.page_state(id).touch_start.take();
        if let Some((sx, sy)) = start {
            if (sx - at.0).abs() <= 10.0 && (sy - at.1).abs() <= 10.0 {
                mouse_moved(session, id, target, at.0, at.1, mods).await?;
                mouse_pressed(session, id, target, at.0, at.1, 0, 1, mods).await?;
                mouse_released(session, id, target, at.0, at.1, 0, 1, mods).await?;
            }
        }
    }
    flush_page_events(session, id).await;
    Ok(empty())
}
