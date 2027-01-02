//! Keyboard input: key events to the focused element, text insertion into editable controls,
//! Tab / Shift+Tab traversal (the Tab order of `a11y::focusable_elements`, minus elements that
//! are not rendered), Enter and Space activation.

use super::forms::{ancestors_or_self, implicit_submit, select_option};
use super::*;

/// Move focus to `to` (`None` = nothing focused), committing a pending `change` on the element
/// that loses it.
pub(in crate::cdp) async fn move_focus(
    session: &mut Session,
    id: u64,
    to: Option<usize>,
) -> Result<(), (i64, String)> {
    let old = session.engine.lock().await.focused_element(id);
    if old == to {
        return Ok(());
    }
    if let Some(o) = old {
        commit_change(session, id, o).await?;
    }
    let mut engine = session.engine.lock().await;
    match to {
        Some(t) => {
            engine.focus_element(id, t).map_err(|e| bad(&e))?;
        }
        None => {
            if let Some(o) = old {
                engine.blur_element(id, o).map_err(|e| bad(&e))?;
            }
        }
    }
    Ok(())
}

/// Fire `change` on `idx` if its value differs from what it was before the first edit.
async fn commit_change(session: &mut Session, id: u64, idx: usize) -> Result<(), (i64, String)> {
    let baseline = session.page_state(id).change_baseline.clone();
    let Some((b_idx, before)) = baseline else {
        return Ok(());
    };
    if b_idx != idx {
        return Ok(());
    }
    session.page_state(id).change_baseline = None;
    let now = read_doc(session, id, |d| control_value(d, idx)).await?;
    if now != before {
        fire(session, id, idx, "change", true, Vec::new()).await?;
    }
    Ok(())
}

fn tag_of(doc: &Document, idx: usize) -> String {
    doc.elements
        .get(idx)
        .map(|e| e.tag_name.to_ascii_lowercase())
        .unwrap_or_default()
}

fn control_value(doc: &Document, idx: usize) -> String {
    match doc.elements.get(idx) {
        Some(e) if tag_of(doc, idx) == "textarea" => e
            .attr("value")
            .map(str::to_string)
            .unwrap_or_else(|| doc.inner_text(idx)),
        Some(e) => e.attr("value").unwrap_or("").to_string(),
        None => String::new(),
    }
}

const TEXT_TYPES: [&str; 8] = [
    "text", "search", "email", "url", "tel", "password", "number", "",
];

/// Can `idx` take typed text, and is it not disabled / read-only?
fn is_text_editable(doc: &Document, idx: usize) -> bool {
    let Some(e) = doc.elements.get(idx) else {
        return false;
    };
    if e.attr("disabled").is_some() || e.attr("readonly").is_some() {
        return false;
    }
    match tag_of(doc, idx).as_str() {
        "textarea" => true,
        "input" => {
            let t = e.attr("type").unwrap_or("text").to_ascii_lowercase();
            TEXT_TYPES.contains(&t.as_str())
        }
        _ => e
            .attr("contenteditable")
            .is_some_and(|v| !v.eq_ignore_ascii_case("false")),
    }
}

pub(in crate::cdp) fn set_control_value(doc: &mut Document, idx: usize, value: &str) {
    let is_ce = tag_of(doc, idx) != "input" && tag_of(doc, idx) != "textarea";
    if is_ce {
        doc.set_text_content(idx, value);
    } else if let Some(e) = doc.elements.get_mut(idx) {
        e.set_control_value(value);
    }
}

fn editable_text(doc: &Document, idx: usize) -> String {
    if matches!(tag_of(doc, idx).as_str(), "input" | "textarea") {
        control_value(doc, idx)
    } else {
        doc.inner_text(idx)
    }
}

/// Replace the selection (the whole value when selected, else the end) with `text` in the
/// focused editable element and fire `input`.
pub(in crate::cdp) async fn insert_into(
    session: &mut Session,
    id: u64,
    idx: usize,
    text: &str,
    input_type: &str,
) -> Result<(), (i64, String)> {
    let (cur, kind, maxlen) = read_doc(session, id, |d| {
        let e = d.elements.get(idx);
        (
            editable_text(d, idx),
            e.and_then(|e| e.attr("type"))
                .unwrap_or("text")
                .to_ascii_lowercase(),
            e.and_then(|e| e.attr("maxlength"))
                .and_then(|m| m.parse::<usize>().ok()),
        )
    })
    .await?;
    let replace_all = session.page_state(id).selected_all == Some(idx);
    let mut inserted: String = if kind == "number" {
        text.chars()
            .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
            .collect()
    } else {
        text.to_string()
    };
    let mut next = if replace_all {
        String::new()
    } else {
        cur.clone()
    };
    if let Some(m) = maxlen {
        let room = m.saturating_sub(next.chars().count());
        inserted = inserted.chars().take(room).collect();
    }
    next.push_str(&inserted);
    if next == cur && !replace_all {
        return Ok(());
    }
    if session.page_state(id).change_baseline.as_ref().map(|b| b.0) != Some(idx) {
        session.page_state(id).change_baseline = Some((idx, cur));
    }
    session.page_state(id).selected_all = None;
    write_doc(session, id, |d| set_control_value(d, idx, &next)).await?;
    fire(
        session,
        id,
        idx,
        "input",
        true,
        vec![
            ("data".into(), SgValue::Str(inserted)),
            ("inputType".into(), SgValue::Str(input_type.into())),
        ],
    )
    .await
}

/// `Input.insertText`: text into the focused editable element, as a paste/IME commit would.
pub(in crate::cdp) async fn input_insert_text(session: &mut Session, params: &Value) -> R {
    let text = params["text"]
        .as_str()
        .ok_or((-32602, "missing text".to_string()))?
        .to_string();
    let id = target_id(session)?;
    let focused = session.engine.lock().await.focused_element(id);
    if let Some(f) = focused {
        if read_doc(session, id, |d| is_text_editable(d, f)).await? {
            insert_into(session, id, f, &text, "insertText").await?;
        }
    }
    flush_page_events(session, id).await;
    Ok(empty())
}

/// Elements Tab visits, in order: `a11y::focusable_elements` limited to rendered, enabled ones.
fn tab_order(doc: &Document) -> Vec<usize> {
    crate::a11y::focusable_elements(doc)
        .into_iter()
        .filter(|&i| {
            styled_visible(doc, i)
                && !doc
                    .elements
                    .get(i)
                    .is_some_and(|e| e.attr("disabled").is_some())
        })
        .collect()
}

async fn tab(session: &mut Session, id: u64, backwards: bool) -> Result<(), (i64, String)> {
    let current = session.engine.lock().await.focused_element(id);
    let next = read_doc(session, id, |doc| {
        let order = tab_order(doc);
        if order.is_empty() {
            return None;
        }
        let pos = current.and_then(|c| order.iter().position(|&i| i == c));
        Some(match (pos, backwards) {
            (Some(p), false) => order[(p + 1) % order.len()],
            (Some(p), true) => order[(p + order.len() - 1) % order.len()],
            // focus is on an element outside the Tab order (or nowhere): continue from it
            (None, false) => current
                .and_then(|c| order.iter().copied().find(|&i| i > c))
                .unwrap_or(order[0]),
            (None, true) => current
                .and_then(|c| order.iter().rev().copied().find(|&i| i < c))
                .unwrap_or(order[order.len() - 1]),
        })
    })
    .await?;
    if let Some(n) = next {
        move_focus(session, id, Some(n)).await?;
        session.page_state(id).selected_all = None;
    }
    Ok(())
}

fn key_code(key: &str) -> i64 {
    match key {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" => 13,
        "Shift" => 16,
        "Control" => 17,
        "Alt" => 18,
        "Escape" => 27,
        " " => 32,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Delete" => 46,
        k if k.chars().count() == 1 => k
            .chars()
            .next()
            .map_or(0, |c| c.to_ascii_uppercase() as i64),
        _ => 0,
    }
}

fn key_fields(params: &Value, repeat: bool) -> Vec<(String, SgValue)> {
    let key = params["key"].as_str().unwrap_or("").to_string();
    let mut f = vec![
        (
            "code".to_string(),
            SgValue::Str(params["code"].as_str().unwrap_or("").to_string()),
        ),
        (
            "keyCode".to_string(),
            SgValue::Num(
                params["windowsVirtualKeyCode"]
                    .as_i64()
                    .unwrap_or_else(|| key_code(&key)),
            ),
        ),
        ("repeat".to_string(), SgValue::Bool(repeat)),
        ("key".to_string(), SgValue::Str(key)),
    ];
    f.extend(modifier_fields(params["modifiers"].as_i64().unwrap_or(0)));
    f
}

/// Clients that type a control character send it as the `key` (`"\r"` for Enter, as rod does); the page sees the key's name.
fn normalized_key_params(params: &Value) -> Value {
    let mut p = params.clone();
    let named = match (
        params["key"].as_str().unwrap_or(""),
        params["windowsVirtualKeyCode"].as_i64().unwrap_or(0),
    ) {
        ("\r" | "\n", _) | ("", 13) => Some("Enter"),
        ("\t", _) | ("", 9) => Some("Tab"),
        ("\u{8}", _) | ("", 8) => Some("Backspace"),
        ("\u{1b}", _) | ("", 27) => Some("Escape"),
        ("\u{7f}", _) => Some("Delete"),
        _ => None,
    };
    if let Some(n) = named {
        p["key"] = json!(n);
    }
    p
}

pub(in crate::cdp) async fn input_dispatch_key_event(session: &mut Session, params: &Value) -> R {
    let normalized = normalized_key_params(params);
    let params = &normalized;
    let kind = params["type"]
        .as_str()
        .ok_or((-32602, "missing type".to_string()))?
        .to_string();
    let id = target_id(session)?;
    let key = params["key"].as_str().unwrap_or("").to_string();
    // a `rawKeyDown` carries `text` for the benefit of the `char` event that follows it; only `keyDown` types by itself
    let text = if kind == "rawKeyDown" {
        String::new()
    } else {
        params["text"].as_str().unwrap_or("").to_string()
    };
    let char_text = params["text"].as_str().unwrap_or("").to_string();
    let mods = params["modifiers"].as_i64().unwrap_or(0);
    let shift = mods & 8 != 0;
    let ctrl_or_meta = mods & 6 != 0;
    let repeat = params["autoRepeat"].as_bool().unwrap_or(false);
    let focused = session.engine.lock().await.focused_element(id);
    let target = match focused {
        Some(f) => Some(f),
        None => read_doc(session, id, |d| d.document_element).await?,
    };
    let result: Result<(), (i64, String)> = async {
        let fields = key_fields(params, repeat);
        match kind.as_str() {
            "keyDown" | "rawKeyDown" => {
                if let Some(t) = target {
                    fire(session, id, t, "keydown", true, fields.clone()).await?;
                }
                // `preventDefault()` on keydown cancels what the key would do: moving focus, activating, typing
                let allowed = session.engine.lock().await.last_dispatch_allowed(id);
                session.page_state(id).keydown_prevented = target.is_some() && !allowed;
                if session.page_state(id).keydown_prevented {
                    return Ok(());
                }
                if key == "Tab" && !ctrl_or_meta {
                    return tab(session, id, shift).await;
                }
                let Some(f) = focused else { return Ok(()) };
                let editable = read_doc(session, id, |d| is_text_editable(d, f)).await?;
                let tag = read_doc(session, id, |d| tag_of(d, f)).await?;
                match key.as_str() {
                    "Backspace" | "Delete" if editable => {
                        let (cur, _) = read_doc(session, id, |d| (editable_text(d, f), ())).await?;
                        let all = session.page_state(id).selected_all == Some(f);
                        let next: String = if all {
                            String::new()
                        } else if key == "Backspace" {
                            let mut chars: Vec<char> = cur.chars().collect();
                            chars.pop();
                            chars.into_iter().collect()
                        } else {
                            cur.clone()
                        };
                        if next != cur {
                            if session.page_state(id).change_baseline.as_ref().map(|b| b.0)
                                != Some(f)
                            {
                                session.page_state(id).change_baseline = Some((f, cur));
                            }
                            session.page_state(id).selected_all = None;
                            write_doc(session, id, |d| set_control_value(d, f, &next)).await?;
                            fire(
                                session,
                                id,
                                f,
                                "input",
                                true,
                                vec![(
                                    "inputType".into(),
                                    SgValue::Str("deleteContentBackward".into()),
                                )],
                            )
                            .await?;
                        }
                    }
                    "Enter" => {
                        if tag == "textarea" && editable {
                            insert_into(session, id, f, "\n", "insertLineBreak").await?;
                        } else if matches!(tag.as_str(), "button" | "a" | "summary") {
                            fire(session, id, f, "click", true, Vec::new()).await?;
                            super::forms::click_default_action(session, id, f).await?;
                        } else if editable {
                            commit_change(session, id, f).await?;
                            implicit_submit(session, id, f).await?;
                        }
                    }
                    "a" | "A" if ctrl_or_meta && editable => {
                        session.page_state(id).selected_all = Some(f);
                    }
                    "ArrowDown" | "ArrowUp" if tag == "select" => {
                        let opts = read_doc(session, id, |d| {
                            let o = crate::engine::select_options(d, f);
                            let cur = o
                                .iter()
                                .position(|&x| {
                                    d.elements
                                        .get(x)
                                        .is_some_and(|e| e.attr("selected").is_some())
                                })
                                .unwrap_or(0);
                            (o, cur)
                        })
                        .await?;
                        let (o, cur) = opts;
                        let nxt = if key == "ArrowDown" {
                            (cur + 1).min(o.len().saturating_sub(1))
                        } else {
                            cur.saturating_sub(1)
                        };
                        if let Some(&opt) = o.get(nxt) {
                            if nxt != cur && select_option(session, id, f, opt).await? {
                                fire(session, id, f, "input", true, Vec::new()).await?;
                                fire(session, id, f, "change", true, Vec::new()).await?;
                            }
                        }
                    }
                    _ => {}
                }
                // printable character (keyDown carries `text` when the key produces one)
                if !text.is_empty() && !ctrl_or_meta && key != "Enter" && key != "Tab" {
                    if let Some(t) = target {
                        fire(session, id, t, "keypress", true, fields.clone()).await?;
                    }
                    if editable {
                        insert_into(session, id, f, &text, "insertText").await?;
                    } else if tag == "select" {
                        type_ahead_select(session, id, f, &text).await?;
                    }
                }
                Ok(())
            }
            "char" => {
                if session.page_state(id).keydown_prevented {
                    return Ok(());
                }
                if let Some(t) = target {
                    if !char_text.is_empty() && !ctrl_or_meta && key != "Enter" && key != "Tab" {
                        fire(session, id, t, "keypress", true, fields.clone()).await?;
                    }
                }
                if let Some(f) = focused {
                    if read_doc(session, id, |d| is_text_editable(d, f)).await?
                        && !char_text.is_empty()
                    {
                        insert_into(session, id, f, &char_text, "insertText").await?;
                    }
                }
                Ok(())
            }
            "keyUp" => {
                if let Some(t) = target {
                    fire(session, id, t, "keyup", true, fields).await?;
                }
                // Space activates buttons and checkable inputs on release
                if key == " " {
                    if let Some(f) = focused {
                        let activates = read_doc(session, id, |d| {
                            let tag = tag_of(d, f);
                            tag == "button"
                                || (tag == "input"
                                    && matches!(
                                        d.elements
                                            .get(f)
                                            .and_then(|e| e.attr("type"))
                                            .unwrap_or("")
                                            .to_ascii_lowercase()
                                            .as_str(),
                                        "checkbox" | "radio" | "button" | "submit" | "reset"
                                    ))
                        })
                        .await?;
                        if activates {
                            fire(session, id, f, "click", true, Vec::new()).await?;
                            super::forms::click_default_action(session, id, f).await?;
                        }
                    }
                }
                Ok(())
            }
            other => Err((-32602, format!("Unknown key event type: {other}"))),
        }
    }
    .await;
    flush_page_events(session, id).await;
    result?;
    Ok(empty())
}

/// Typing a character on a focused `<select>` picks the first option starting with it.
async fn type_ahead_select(
    session: &mut Session,
    id: u64,
    select: usize,
    text: &str,
) -> Result<(), (i64, String)> {
    let lower = text.to_lowercase();
    let pick = read_doc(session, id, |d| {
        crate::engine::select_options(d, select)
            .into_iter()
            .find(|&o| {
                d.elements
                    .get(o)
                    .is_some_and(|e| e.attr("disabled").is_none())
                    && d.inner_text(o).to_lowercase().starts_with(&lower)
            })
    })
    .await?;
    if let Some(o) = pick {
        if select_option(session, id, select, o).await? {
            fire(session, id, select, "input", true, Vec::new()).await?;
            fire(session, id, select, "change", true, Vec::new()).await?;
        }
    }
    Ok(())
}

/// The nearest ancestor-or-self of `idx` that is itself focusable (used by label/summary).
#[allow(dead_code)]
pub(super) fn focus_ancestor(doc: &Document, idx: usize) -> Option<usize> {
    ancestors_or_self(doc, idx)
        .into_iter()
        .find(|&i| crate::engine::can_receive_focus(doc, i))
}
