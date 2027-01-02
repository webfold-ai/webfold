//! Browser operations shared by local clients and the isolated stdio worker.
//! No JS strings or CDP method names come from tool arguments.
use super::*;

#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Interaction {
    Wait { selector: String, timeout_ms: u64 },
    Click { x: u16, y: u16 },
    ClickElement { selector: String },
    Fill { selector: String, value: String },
    Select { selector: String, value: String },
    Press { key: String },
    Scroll { delta_y: i32 },
    Viewport { width: u16, height: u16 },
    Screenshot,
}

fn message((_, text): (i64, String)) -> String {
    text
}

impl LivePage {
    pub(super) async fn pump(&mut self) {
        pw::glue::net_begin(&mut self.session, self.id).await;
        pw::glue::run_deferred(&mut self.session, self.id).await;
        pw::glue::net_end(&mut self.session, self.id).await;
    }

    /// Poll the active document while servicing its event queue, without navigating.
    pub async fn wait_visible(&mut self, selector: &str, timeout_ms: u64) -> Result<(), String> {
        if selector.trim().is_empty() || selector.len() > 256 || !(1..=10000).contains(&timeout_ms)
        {
            return Err("invalid selector or wait timeout".into());
        }
        let matcher = dom::selector::parse(selector).map_err(|e| e.0)?;
        timeout(Duration::from_millis(timeout_ms), async {
            loop {
                self.pump().await;
                let layout = dom::view(&mut self.session, self.id)
                    .await
                    .map_err(message)?;
                let engine = self.session.engine.lock().await;
                let doc = engine
                    .page_document(self.id)
                    .ok_or("document unavailable")?;
                let cx = dom::selector::Ctx {
                    doc,
                    focused: engine.focused_element(self.id),
                };
                if matcher
                    .select_all(cx, None)
                    .into_iter()
                    .any(|i| dom::is_rendered(doc, &layout, i))
                {
                    return Ok(());
                }
                drop(engine);
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .map_err(|_| "visible selector timed out".to_string())?
    }

    async fn unique(&mut self, selector: &str) -> Result<usize, String> {
        if selector.trim().is_empty() || selector.len() > 256 {
            return Err("invalid selector".into());
        }
        let layout = dom::view(&mut self.session, self.id)
            .await
            .map_err(message)?;
        let engine = self.session.engine.lock().await;
        let doc = engine
            .page_document(self.id)
            .ok_or("document unavailable")?;
        let cx = dom::selector::Ctx {
            doc,
            focused: engine.focused_element(self.id),
        };
        let hits = dom::selector::select_all(cx, None, selector).map_err(|e| e.0)?;
        let [idx] = hits.as_slice() else {
            return Err("expected exactly one target".into());
        };
        if !dom::is_rendered(doc, &layout, *idx) || doc.elements[*idx].attr("disabled").is_some() {
            return Err("target hidden or disabled".into());
        }
        Ok(*idx)
    }

    /// Convert a live element to viewport space and verify the actual mouse hit.
    pub async fn click_element(&mut self, idx: usize) -> Result<(), String> {
        let v = dom::view(&mut self.session, self.id)
            .await
            .map_err(message)?;
        let r = v.rect(idx).ok_or("no rendered box")?;
        let x = r.x + r.w / 2 - v.scroll_x;
        let y = r.y + r.h / 2 - v.scroll_y;
        let doc = self.document().await?;
        if !(0..v.vw).contains(&x)
            || !(0..v.vh).contains(&y)
            || !dom::hit_test(&doc, &v, x as f64, y as f64)
                .is_some_and(|i| input::ancestors_or_self(&doc, i).contains(&idx))
        {
            return Err("target outside viewport or obscured".into());
        }
        self.click(x as u16, y as u16).await
    }

    pub async fn interact(&mut self, op: Interaction) -> Result<Value, String> {
        // Direct DOM edits dispatch listeners which can also fetch resources.
        let direct = matches!(op, Interaction::Fill { .. } | Interaction::Select { .. });
        if direct {
            pw::glue::net_begin(&mut self.session, self.id).await;
        }
        let result = self.apply(op).await;
        if direct {
            pw::glue::net_end(&mut self.session, self.id).await;
        }
        result
    }
    async fn apply(&mut self, op: Interaction) -> Result<Value, String> {
        match op {
            Interaction::Wait {
                selector,
                timeout_ms,
            } => self.wait_visible(&selector, timeout_ms).await?,
            Interaction::Click { x, y } => self.click(x, y).await?,
            Interaction::ClickElement { selector } => {
                let idx = self.unique(&selector).await?;
                self.click_element(idx).await?;
            }
            Interaction::Fill { selector, value } => {
                if value.len() > 512 {
                    return Err("fill value too long".into());
                }
                let idx = self.unique(&selector).await?;
                let doc = self.document().await?;
                let e = &doc.elements[idx];
                let kind = e.attr("type").unwrap_or("text").to_ascii_lowercase();
                if e.attr("readonly").is_some()
                    || !(e.tag_name.eq_ignore_ascii_case("textarea")
                        || (e.tag_name.eq_ignore_ascii_case("input")
                            && matches!(
                                kind.as_str(),
                                "text" | "tel" | "email" | "url" | "search" | "number"
                            )))
                {
                    return Err("expected editable non-secret text field".into());
                }
                input::move_focus(&mut self.session, self.id, Some(idx))
                    .await
                    .map_err(message)?;
                if self.unique(&selector).await? != idx {
                    return Err("target changed on focus".into());
                }
                self.session.page_state(self.id).selected_all = Some(idx);
                input::insert_into(&mut self.session, self.id, idx, &value, "insertText")
                    .await
                    .map_err(message)?;
            }
            Interaction::Select { selector, value } => {
                let idx = self.unique(&selector).await?;
                let doc = self.document().await?;
                let e = &doc.elements[idx];
                if !e.tag_name.eq_ignore_ascii_case("select") || e.attr("multiple").is_some() {
                    return Err("expected single select".into());
                }
                let option = crate::engine::select_options(&doc, idx)
                    .into_iter()
                    .find(|&i| {
                        let o = &doc.elements[i];
                        o.attr("disabled").is_none()
                            && o.attr("value")
                                .map_or_else(|| doc.inner_text(i) == value, |s| s == value)
                    })
                    .ok_or("no enabled matching option")?;
                if input::select_option(&self.session, self.id, idx, option)
                    .await
                    .map_err(message)?
                {
                    for event in ["input", "change"] {
                        input::fire(&self.session, self.id, idx, event, true, vec![])
                            .await
                            .map_err(message)?;
                    }
                }
            }
            Interaction::Press { key } => {
                if !matches!(
                    key.as_str(),
                    "Tab"
                        | "Enter"
                        | "Escape"
                        | "Backspace"
                        | "ArrowDown"
                        | "ArrowUp"
                        | "ArrowLeft"
                        | "ArrowRight"
                        | " "
                ) {
                    return Err("unsupported key".into());
                }
                for kind in ["keyDown", "keyUp"] {
                    dispatch(
                        &mut self.session,
                        "Input.dispatchKeyEvent",
                        json!({"type":kind,"key":key}),
                    )
                    .await
                    .map_err(message)?;
                }
            }
            Interaction::Scroll { delta_y } => {
                if delta_y.unsigned_abs() > 10000 {
                    return Err("scroll exceeds limit".into());
                }
                dispatch(
                    &mut self.session,
                    "Input.dispatchMouseEvent",
                    json!({"type":"mouseWheel","x":1,"y":1,"deltaX":0,"deltaY":delta_y}),
                )
                .await
                .map_err(message)?;
            }
            Interaction::Viewport { width, height } => {
                if !(240..=2560).contains(&width) || !(240..=2560).contains(&height) {
                    return Err("viewport dimensions must be 240..2560".into());
                }
                dispatch(
                    &mut self.session,
                    "Emulation.setDeviceMetricsOverride",
                    json!({"width":width,"height":height,"deviceScaleFactor":1,"mobile":false}),
                )
                .await
                .map_err(message)?;
            }
            Interaction::Screenshot => {
                return dispatch(
                    &mut self.session,
                    "Page.captureScreenshot",
                    json!({"format":"png"}),
                )
                .await
                .map_err(message)
            }
        }
        self.session.push_shared().await;
        Ok(Value::Null)
    }

    /// Local operator only. The existing login driver checks the stored origin.
    #[cfg(feature = "secrets")]
    pub async fn login_here(
        &mut self,
        credential: &str,
        code: Option<&str>,
    ) -> Result<Value, String> {
        dispatch(
            &mut self.session,
            "webfold.login",
            json!({"credential":credential,"resume":true,"code":code}),
        )
        .await
        .map_err(message)
    }
}
