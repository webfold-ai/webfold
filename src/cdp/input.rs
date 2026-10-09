use super::*;

// Input.dispatchMouseEvent — webfold's native click path. The handler tracks the most
// recent mousePressed coordinates per session; when the matching mouseReleased arrives
// with `button: "left"` (Playwright's `page.mouse.click(...)` is exactly this pair), it
// hit-tests against the layout boxes at that coordinate. If the topmost element is or is
// inside an `<a href="...">`, navigates to the resolved href and pushes a history entry.
// Without this handler the harness's 5th action (`click(article link)`) reports success
// while doing nothing — the next `waitForSelector` measures the wrong page, and the
// `goBack`/`textContent` actions on actions 7–10 measure against it too.
//
// Hit-test coordinates are computed against `DEFAULT_VIEWPORT_W x DEFAULT_VIEWPORT_H`,
// the same viewport `Page.getLayoutMetrics` and `captureScreenshot` already use.
pub(super) async fn input_dispatch_mouse_event(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let event_type = params["type"]
        .as_str()
        .ok_or((-32602, "missing type".to_string()))?;
    let x = params["x"].as_f64().unwrap_or(0.0).round() as i64;
    let y = params["y"].as_f64().unwrap_or(0.0).round() as i64;
    let button = params["button"].as_str().unwrap_or("none");
    match event_type {
        "mousePressed" => {
            session.last_click_x = Some(x);
            session.last_click_y = Some(y);
            session.last_click_button = button.to_string();
            Ok(Value::Object(serde_json::Map::new()))
        }
        "mouseReleased" => {
            let px = session.last_click_x.take().unwrap_or(x);
            let py = session.last_click_y.take().unwrap_or(y);
            let pb = session.last_click_button.clone();
            session.last_click_button.clear();
            // Only act on a left-button click (matches Chromium's left mouse button).
            // CDP button: "left" | "middle" | "right" | "back" | "forward" | "none".
            if pb != "left" {
                return Ok(Value::Object(serde_json::Map::new()));
            }
            let id = target_id(session)?;
            let href = {
                let engine = session
                    .engine
                    .try_lock()
                    .map_err(|_| (-32000, "locked".to_string()))?;
                engine.hit_test_anchor_href(id, px, py)
            };
            if let Some(href) = href {
                // Resolve relative hrefs against the page URL before navigating.
                let base = {
                    let engine = session
                        .engine
                        .try_lock()
                        .map_err(|_| (-32000, "locked".to_string()))?;
                    engine.page_url(id).unwrap_or("").to_string()
                };
                // Any URL with a scheme (http, https, data, mailto, etc.) is taken as-is; only path-only
                // hrefs need resolving against the current page URL.
                let url = if href.contains(':') {
                    href
                } else if href.starts_with('/') {
                    let origin = origin_for_url(&base);
                    format!("{origin}{href}")
                } else {
                    let prefix = base.rsplit_once('/').map(|(p, _)| p).unwrap_or(&base);
                    format!("{prefix}/{href}")
                };
                let click_params = json!({"url": url});
                // Delegate to `page_navigate` so the click gets the same event sequence
                // (frameNavigated, lifecycleEvent, loadEventFired) Playwright's
                // `waitForLoadState('load')` waits on after the click. A navigation
                // failure (e.g. DNS, TLS) does not fail the click — Chromium's
                // `mouse.click()` resolves as soon as the input event is dispatched, not
                // when the resulting navigation completes.
                let _ = page_navigate(session, click_params).await;
                // Even if the fetch failed, the click is considered successful — push
                // the URL onto the same-tab navigation stack so a follow-up
                // `Page.getNavigationHistory` and a `goBack` see the click as a real
                // navigation, not as a phantom no-op.
                if let Ok(mut engine) = session.engine.try_lock() {
                    engine.push_history_entry(id, &url);
                }
            }
            Ok(Value::Object(serde_json::Map::new()))
        }
        _ => Ok(Value::Object(serde_json::Map::new())),
    }
}
