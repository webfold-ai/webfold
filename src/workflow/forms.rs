//! Workflow actions on form controls: set a field, choose an option, tick a box, submit a form with a chosen button.
//!
//! The values are written to the page's DOM, where the form submission reads them (`cdp::plan_submission`): a text control's
//! `value` attribute, an option's `selected`, a box's `checked`. A `select` with an `onchange` that calls `__doPostBack` (ASP.NET
//! auto-postback) posts back as a browser does after the change event.

use super::Run;
use crate::engine::{select_options, Engine};
use serde_json::Value as JsonValue;

/// The selector of an action (`selector`, else `args[0]`) and which match of it (`nth`, a number or a numeric string; default 0).
pub(super) fn target(action: &JsonValue) -> Result<(String, usize), String> {
    let selector = action
        .get("selector")
        .and_then(JsonValue::as_str)
        .or_else(|| {
            action
                .get("args")
                .and_then(JsonValue::as_array)
                .and_then(|a| a.first())
                .and_then(JsonValue::as_str)
        })
        .ok_or_else(|| format!("{} action requires selector", action_name(action)))?;
    let nth = match action.get("nth") {
        None | Some(JsonValue::Null) => 0,
        Some(v) => v
            .as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
            .ok_or_else(|| format!("nth must be a number, got {v}"))? as usize,
    };
    Ok((selector.to_string(), nth))
}

fn action_name(action: &JsonValue) -> &str {
    action
        .get("action")
        .and_then(JsonValue::as_str)
        .unwrap_or("workflow")
}

pub(super) fn nth_element(engine: &Engine, page: u64, selector: &str, nth: usize) -> Option<usize> {
    engine
        .page_document(page)
        .and_then(|doc| crate::css::select_all(doc, selector).get(nth).copied())
}

fn text_of(v: &JsonValue) -> Option<String> {
    match v {
        JsonValue::String(s) => Some(s.clone()),
        JsonValue::Number(n) => Some(n.to_string()),
        JsonValue::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

impl Run {
    pub(super) fn form_action(&mut self, action: &str, spec: &JsonValue) -> Result<(), String> {
        if action == "submit" {
            return self.submit(spec);
        }
        let (selector, nth) = target(spec)?;
        let Some(idx) = nth_element(&self.engine, self.page_id, &selector, nth) else {
            return Err(format!("{action} selector not found: {selector}"));
        };
        let tag = self
            .engine
            .page_document(self.page_id)
            .and_then(|d| d.elements.get(idx))
            .map(|e| e.tag_name.to_ascii_lowercase())
            .unwrap_or_default();
        match (action, tag.as_str()) {
            ("check" | "uncheck", _) => self.set_checked(idx, action == "check", &selector),
            ("select", _) | ("fill" | "type", "select") => self.select(idx, spec, &selector),
            _ => {
                let value = spec
                    .get("value")
                    .or_else(|| spec.get("text"))
                    .and_then(text_of)
                    .ok_or_else(|| format!("{action} action requires value"))?;
                self.engine
                    .with_document_mut(self.page_id, |doc| {
                        if let Some(e) = doc.elements.get_mut(idx) {
                            e.set_attr("value", &value);
                        }
                    })
                    .ok_or_else(|| "no document".to_string())
            }
        }
    }

    fn set_checked(&mut self, idx: usize, on: bool, selector: &str) -> Result<(), String> {
        let found = self.engine.with_document_mut(self.page_id, |doc| {
            let Some(e) = doc.elements.get(idx) else {
                return false;
            };
            let radio = e
                .attr("type")
                .is_some_and(|t| t.eq_ignore_ascii_case("radio"));
            let name = e.attr("name").map(str::to_string);
            let form = crate::cdp::form_of(doc, idx);
            if radio && on {
                if let Some(name) = name.filter(|n| !n.is_empty()) {
                    let siblings: Vec<usize> = (0..doc.elements.len())
                        .filter(|&i| {
                            i != idx
                                && doc.elements[i].attr("name") == Some(name.as_str())
                                && doc.elements[i]
                                    .attr("type")
                                    .is_some_and(|t| t.eq_ignore_ascii_case("radio"))
                                && crate::cdp::form_of(doc, i) == form
                        })
                        .collect();
                    for i in siblings {
                        doc.elements[i].remove_attr("checked");
                    }
                }
            }
            if on {
                doc.elements[idx].set_attr("checked", "");
            } else {
                doc.elements[idx].remove_attr("checked");
            }
            true
        });
        if found == Some(true) {
            Ok(())
        } else {
            Err(format!("check selector not found: {selector}"))
        }
    }

    /// Choose the option of `<select>` `idx` by `value`, `label` or `index` (or several, `values`, for a multiple select).
    fn select(&mut self, idx: usize, spec: &JsonValue, selector: &str) -> Result<(), String> {
        let wanted: Vec<JsonValue> = match spec.get("values").and_then(JsonValue::as_array) {
            Some(list) => list.clone(),
            None => vec![spec.clone()],
        };
        let outcome = self
            .engine
            .with_document_mut(self.page_id, |doc| -> Result<Option<String>, String> {
                let options = select_options(doc, idx);
                let multiple = doc.elements[idx].attr("multiple").is_some();
                let mut chosen = Vec::new();
                for w in &wanted {
                    let (key, by) =
                        if let Some(v) = w.get("value").and_then(text_of).or_else(|| text_of(w)) {
                            (v, "value")
                        } else if let Some(v) = w.get("label").and_then(text_of) {
                            (v, "label")
                        } else if let Some(v) = w.get("index").and_then(|i| i.as_u64()) {
                            (v.to_string(), "index")
                        } else {
                            return Err(
                                "select action requires value, label, index or values".to_string()
                            );
                        };
                    let found = options.iter().copied().enumerate().find(|&(n, o)| {
                        let own = doc.elements[o].attr("value").map(str::to_string);
                        let label = doc.inner_text(o).trim().to_string();
                        match by {
                            "value" => own.clone().unwrap_or_else(|| label.clone()) == key,
                            "label" => label == key.trim(),
                            _ => n.to_string() == key,
                        }
                    });
                    match found {
                        Some((_, o)) => chosen.push(o),
                        None => {
                            return Err(format!("select option not found: {key} in {selector}"))
                        }
                    }
                }
                if !multiple && chosen.len() > 1 {
                    return Err("select with several values needs a multiple select".to_string());
                }
                for &o in &options {
                    if chosen.contains(&o) {
                        doc.elements[o].set_attr("selected", "");
                    } else {
                        doc.elements[o].remove_attr("selected");
                    }
                }
                Ok(doc.elements[idx].attr("onchange").map(str::to_string))
            })
            .ok_or_else(|| "no document".to_string())??;
        // an auto-postback list posts back when its value changes, as the browser's change event does
        if let Some((target, argument)) = outcome.as_deref().and_then(crate::cdp::find_postback) {
            if self.st.request_postback(
                &mut self.engine,
                self.page_id,
                &format!("__doPostBack('{target}','{argument}')"),
                Some(idx),
            ) {
                self.settle()?;
            }
        }
        Ok(())
    }

    /// Submit a form: `selector` is the form or a control in it (default: the page's form), `button` the submit control whose name
    /// and value are sent with it.
    fn submit(&mut self, spec: &JsonValue) -> Result<(), String> {
        let selector = spec
            .get("selector")
            .or_else(|| spec.get("form"))
            .and_then(JsonValue::as_str)
            .unwrap_or("form");
        let (form, submitter) = {
            let doc = self
                .engine
                .page_document(self.page_id)
                .ok_or_else(|| "no document".to_string())?;
            let at = crate::css::select_first(doc, selector)
                .ok_or_else(|| format!("submit selector not found: {selector}"))?;
            let form = crate::cdp::form_of(doc, at)
                .ok_or_else(|| format!("submit: {selector} is not in a form"))?;
            let submitter = match spec.get("button").and_then(JsonValue::as_str) {
                Some(b) => Some(
                    crate::css::select_first(doc, b)
                        .ok_or_else(|| format!("submit button not found: {b}"))?,
                ),
                None => None,
            };
            (form, submitter)
        };
        self.engine
            .request_form_submit(self.page_id, form, submitter);
        self.settle()
    }
}
