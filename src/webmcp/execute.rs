//! Live execution of declarative WebMCP tools. A validated call is applied to the page's
//! document one control at a time; each control whose state changed fires `input` and
//! `change` in the page's JavaScript runtime before the next control is touched. A submitting
//! call then navigates: a `GET` form loads its submission URL, a `POST` form sends its
//! `application/x-www-form-urlencoded` body through the engine's fetch path and loads the
//! response as the new document.

use serde_json::{json, Value};

use crate::engine::Engine;

use super::imperative::invoke_imperative;
use super::submit::{apply_fill, form_body, form_entries, submission_url};
use super::tools::{declarative_tools, prepare_call};
use super::validity::submission_allowed;

/// Invoke the WebMCP tool `tool` on `page`: a declarative tool named by a `<form toolname>` runs
/// through [`invoke_declarative`] and honours `submit`; otherwise the page's imperative tool
/// (`navigator.modelContext`) is called with `input` and its awaited result returned, and
/// `submit` does not apply.
pub async fn invoke_tool(
    engine: &mut Engine,
    page: u64,
    tool: &str,
    input: &str,
    submit: bool,
) -> Result<Value, String> {
    let declarative = engine
        .with_document(page, |doc| {
            declarative_tools(doc)
                .iter()
                .any(|found| found.name == tool)
        })
        .ok_or("page has no document; navigate it first")?;
    if declarative {
        return invoke_declarative(engine, page, tool, input, submit).await;
    }
    let argument: Value =
        serde_json::from_str(input).map_err(|e| format!("input is not JSON: {e}"))?;
    let result = invoke_imperative(engine, page, tool, &argument)?;
    Ok(json!({"tool": tool, "kind": "imperative", "result": result}))
}

/// Apply the declarative tool `tool` with `input` (a JSON object) to `page`. When `submit` is
/// true the form is then submitted and the response becomes the page's document; when false the
/// controls are only updated and the events fired, which leaves the page in place.
///
/// Returns `{"tool", "method", "submitted", "dispatched": [{"control", "event"}], "url",
/// "status", "markdown"?}`. A `DIALOG` form is applied but never submitted, and submitting it is
/// an error.
pub async fn invoke_declarative(
    engine: &mut Engine,
    page: u64,
    tool: &str,
    input: &str,
    submit: bool,
) -> Result<Value, String> {
    let call = engine
        .with_document(page, |doc| prepare_call(doc, tool, input))
        .ok_or("page has no document; navigate it first")??;

    let mut dispatched = Vec::new();
    for fill in &call.fills {
        let changed = engine
            .with_document_mut(page, |doc| apply_fill(doc, fill))
            .flatten();
        let Some(handle) = changed else {
            continue;
        };
        let control = engine
            .with_document(page, |doc| {
                doc.elements
                    .get(handle)
                    .and_then(|el| el.attr("name"))
                    .unwrap_or_default()
                    .to_string()
            })
            .unwrap_or_default();
        for event in ["input", "change"] {
            engine.dispatch_dom_event(page, handle, event, true, Vec::new())?;
            dispatched.push(json!({"control": control, "event": event}));
        }
    }

    let mut result = json!({
        "tool": call.tool,
        "method": call.method,
        "submitted": false,
        "dispatched": dispatched,
    });
    if !submit {
        return Ok(finish(engine, page, result));
    }

    // Submission waits for the constraint validation the browser would run: a required control
    // that is missing after the updates and their events blocks the form unless it is novalidate.
    let (entries, allowed) = engine
        .with_document(page, |doc| {
            (
                form_entries(doc, call.form),
                submission_allowed(doc, call.form),
            )
        })
        .ok_or("page has no document")?;
    if !allowed {
        return Err(format!(
            "{:?} form is not submitted: a required control is missing",
            call.tool
        ));
    }
    let markdown = match call.method.as_str() {
        "GET" => {
            let url = submission_url(&call.action, &entries);
            engine.goto_async(page, &url).await?
        }
        "POST" => {
            let body = form_body(&entries);
            engine.goto_post_async(page, &call.action, &body).await?
        }
        _ => return Err(format!("{:?} form is applied but not submitted", call.tool)),
    };
    result["submitted"] = json!(true);
    result["markdown"] = json!(markdown);
    Ok(finish(engine, page, result))
}

/// Add the page's final URL and HTTP status to a result.
fn finish(engine: &Engine, page: u64, mut result: Value) -> Value {
    result["url"] = json!(engine.page_url(page).unwrap_or_default());
    result["status"] = json!(engine.page_status(page).unwrap_or(0));
    result
}
