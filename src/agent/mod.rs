//! agent — the native agent browser: observe, choose a typed action, act.
//!
//! This is webfold's own agent-browser surface. It is **not** a CDP client, not a
//! `Runtime.evaluate(snapshot.js)` wrapper, and it never injects script. An agent observes the
//! real [`crate::dom::Document`] the native parser produced, chooses one typed
//! [`ActionKind`] against one opaque handle from one observation, and the backend performs the
//! corresponding web semantics itself:
//!
//! | kind | real semantics performed |
//! |---|---|
//! | `click` | follow `<a href>` (same-document fragment or a real navigation through webfold's transport), toggle `checkbox`, select `radio` within its group, submit the enclosing `<form>` (GET and POST, with the serialized successful controls as evidence), or report `ButtonActivated { submitted: false }` when a `<button type=button>` has no native semantics |
//! | `fill` | set the `value` of a text input, or the text content of a `textarea` |
//! | `select` | choose an `<option>` by value (label fallback), clearing the previous selection |
//! | `key` | `Tab`/`Shift+Tab` move focus along `a11y::focusable_elements`' real tab order, `Enter` activates a submit control, `ArrowDown`/`ArrowUp` move a `<select>` selection |
//! | `scroll` | move the scroll offset, clamped to `[0, document_height − viewport_height]` |
//!
//! **Reused primitives, not reimplemented:** [`crate::headless::Page`] for the document and its
//! transport, [`crate::layout::layout_page_with_geometry`] for real rects, [`crate::a11y`] for
//! role / accessible name / focus order / selectors, [`crate::css`] for the cascade.
//!
//! **Guards, in this order, before any side effect:** session exists → revision matches → handle
//! is offered *at that revision* → kind matches (or the target is focusable for `key`) → not
//! disabled → not readonly → payload is exactly the one the kind needs. Every rejection is an
//! [`ActError`] with a stable code; nothing is silently dropped and no partially-applied act is
//! reported as success. A successful act bumps the session revision, which invalidates every
//! handle issued by the previous observation — staleness is structural, not advisory.
//!
//! Scope honesty (mirrored in [`crate::agent::protocol::UNSUPPORTED_NOTE`]): behavior that only
//! exists because a JavaScript handler ran is **not** observed or emulated. This backend labels
//! it rather than faking it.
//!
//! ```no_run
//! use webfold::agent::{ActRequest, ActionKind, ActionPayload, AgentBrowser};
//!
//! let mut browser = AgentBrowser::new();
//! let obs = browser.open("s1", "https://example.com/").unwrap();
//! let link = obs.actions.iter().find(|a| a.role == "link").unwrap();
//! let act = browser.act(&ActRequest {
//!     session_id: "s1".into(),
//!     revision: obs.revision,
//!     handle: link.handle.clone(),
//!     action: ActionKind::Click,
//!     payload: ActionPayload::default(),
//! }).unwrap();
//! println!("{:?}", act.effect);
//! ```

use crate::a11y;
use crate::agent::protocol::{
    ActError, ActRequest, ActResponse, ActionKind, ActionPayload, BackendIdentity, Capabilities,
    Effect, ElementState, Observation, OfferedAction, Rect, MAX_ACTIONS, MAX_TEXT_BYTES,
};
use crate::dom::Document;
use crate::headless::{Browser, BrowserConfig, Page};
use crate::layout::{self, ElementRect};
use std::collections::HashMap;

pub mod protocol;

/// One live session: a page inside this browser plus the agent-visible state (revision, focus,
/// scroll) and the handle→node table the guards resolve against.
struct Session {
    id: String,
    ctx_id: String,
    page_id: u64,
    revision: u64,
    focus: Option<usize>,
    scroll_y: i64,
    /// Handles issued by the *current* revision, mapped to the node they address. Rebuilt on
    /// every successful act; a handle absent from here is stale, unknown, or another session's.
    handles: HashMap<String, usize>,
}

/// An observation plus the node index behind each offered action. The node index is internal:
/// it never crosses the wire, which is what keeps the handle opaque.
struct Snapshot {
    observation: Observation,
    nodes: Vec<usize>,
}

/// The agent browser. Owns one webfold [`Browser`] and a session table over it.
pub struct AgentBrowser {
    browser: Browser,
    sessions: HashMap<String, Session>,
    viewport_w: i64,
    viewport_h: i64,
}

impl Default for AgentBrowser {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentBrowser {
    /// Default 1280×720 viewport, webfold's default HTTP configuration.
    pub fn new() -> Self {
        Self {
            browser: Browser::new(BrowserConfig::new()),
            sessions: HashMap::new(),
            viewport_w: 1280,
            viewport_h: 720,
        }
    }

    /// Same, with an explicit viewport (geometry and scroll clamping follow it).
    pub fn with_viewport(viewport_w: i64, viewport_h: i64) -> Self {
        let mut b = Self::new();
        b.viewport_w = viewport_w;
        b.viewport_h = viewport_h;
        b
    }

    /// This backend's identity — the thing a remote viewer asserts on.
    pub fn backend(&self) -> BackendIdentity {
        BackendIdentity::default()
    }

    pub fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    /// Session ids currently open.
    pub fn sessions(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.sessions.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// Navigate `session_id` to `url` through webfold's own transport, then observe it.
    pub fn open(&mut self, session_id: &str, url: &str) -> Result<Observation, ActError> {
        let page_id = self.ensure_session(session_id);
        {
            let page = self.page_mut(page_id)?;
            page.goto(url)
                .map_err(|reason| ActError::NavigationFailed {
                    url: url.to_string(),
                    reason,
                })?;
        }
        self.commit(session_id)
    }

    /// Parse `html` with the native parser and observe it as `session_id`'s document. No network
    /// and no script — the same `headless::build_dom_tree` a fetched page goes through.
    pub fn load_html(
        &mut self,
        session_id: &str,
        url: &str,
        html: &str,
    ) -> Result<Observation, ActError> {
        let page_id = self.ensure_session(session_id);
        {
            let page = self.page_mut(page_id)?;
            page.url = url.to_string();
            page.document = Some(crate::headless::build_dom_tree(html, url));
            page.status = 0;
            page.blocks = crate::to_blocks(html, url);
            let (md, _, _) = crate::render(&page.blocks, None, 1);
            page.markdown = md;
        }
        self.commit(session_id)
    }

    /// The session's current document, serialized (for a viewer that renders real markup).
    pub fn page_html(&self, session_id: &str) -> Option<String> {
        let page = self.page(self.session(session_id).ok()?.page_id).ok()?;
        page.document
            .as_ref()
            .map(crate::dom::Document::serialize_html)
    }

    /// Read-only access to the real DOM of a session.
    pub fn document(&self, session_id: &str) -> Option<&Document> {
        let page = self.page(self.session(session_id).ok()?.page_id).ok()?;
        page.document.as_ref()
    }

    /// Observe the session's current document. The returned handles are valid *only* for this
    /// `revision`; the next successful act retires all of them.
    pub fn observe(&self, session_id: &str) -> Result<Observation, ActError> {
        Ok(self.snapshot(session_id)?.observation)
    }

    /// Drop a session and its page.
    pub fn close(&mut self, session_id: &str) -> Result<(), ActError> {
        let Some(session) = self.sessions.remove(session_id) else {
            return Err(ActError::UnknownSession {
                session_id: session_id.to_string(),
            });
        };
        if let Some(ctx) = self.browser.context_mut(&session.ctx_id) {
            ctx.close_page(session.page_id);
        }
        Ok(())
    }

    // ── guards ─────────────────────────────────────────────────────────────────────────────

    /// Perform one typed action. Every guard runs before the first mutation; the returned
    /// [`ActResponse`] carries the effect that happened and a fresh observation.
    pub fn act(&mut self, req: &ActRequest) -> Result<ActResponse, ActError> {
        let snapshot = self.snapshot(&req.session_id)?;
        if snapshot.observation.revision != req.revision {
            return Err(ActError::StaleRevision {
                expected: snapshot.observation.revision,
                received: req.revision,
            });
        }
        let Some(pos) = snapshot
            .observation
            .actions
            .iter()
            .position(|a| a.handle == req.handle)
        else {
            return Err(self.classify_unknown_handle(&req.session_id, &req.handle));
        };
        let offered = snapshot.observation.actions[pos].clone();
        let node = snapshot.nodes[pos];

        // Kind check. `key` is the one kind accepted on a focusable target that was offered for
        // another kind, because "press Tab here" is a property of the element, not a second
        // independent affordance; anything else mismatched is `unsupported`.
        let key_on_focusable = req.action == ActionKind::Key && offered.focusable;
        if offered.kind != req.action && !key_on_focusable {
            return Err(ActError::Unsupported {
                kind: req.action.as_str().to_string(),
                reason: format!(
                    "handle {} is offered as {} on role={} ({})",
                    offered.handle, offered.kind, offered.role, offered.label
                ),
            });
        }
        if offered.state.disabled {
            return Err(ActError::Disabled {
                label: offered.label.clone(),
            });
        }
        if req.action == ActionKind::Fill {
            if offered.state.readonly {
                return Err(ActError::ReadOnly {
                    label: offered.label.clone(),
                });
            }
        }
        if req.action == ActionKind::Key && req.payload.key.is_none() {
            return Err(ActError::InvalidPayload {
                reason: "key action requires payload.key".to_string(),
            });
        }
        if req.action == ActionKind::Scroll && req.payload.delta.is_none() {
            return Err(ActError::InvalidPayload {
                reason: "scroll action requires payload.delta".to_string(),
            });
        }
        if req.action == ActionKind::Fill && req.payload.text.is_none() {
            return Err(ActError::InvalidPayload {
                reason: "fill action requires payload.text".to_string(),
            });
        }

        let effect = self.perform(&req.session_id, req.action, node, &req.payload)?;
        let observation = self.commit(&req.session_id)?;
        Ok(ActResponse {
            effect,
            observation,
        })
    }

    // ── side effects ───────────────────────────────────────────────────────────────────────

    fn perform(
        &mut self,
        session_id: &str,
        kind: ActionKind,
        node: usize,
        payload: &ActionPayload,
    ) -> Result<Effect, ActError> {
        let page_id = self.session(session_id)?.page_id;
        match kind {
            ActionKind::Click => self.perform_click(page_id, node),
            ActionKind::Fill => self.perform_fill(page_id, node, payload),
            ActionKind::Select => self.perform_select(page_id, node, payload),
            ActionKind::Key => self.perform_key(session_id, page_id, node, payload),
            ActionKind::Scroll => self.perform_scroll(session_id, payload),
        }
    }

    fn perform_click(&mut self, page_id: u64, node: usize) -> Result<Effect, ActError> {
        let page = self.page_mut(page_id)?;
        let doc = page.document.as_ref().ok_or(ActError::NoDocument)?;
        let info = element_info(doc, node);
        let label = action_label(doc, node);

        if info.tag == "a" {
            if let Some(href) = info.href.clone() {
                let base = page.url.clone();
                let target = resolve_url(&base, &href);
                // Same-document fragment: the resolved reference differs from the base only in
                // its fragment, so no network request happens and the URL is the evidence.
                let target_no_fragment = target.split('#').next().unwrap_or("");
                let base_no_fragment = base.split('#').next().unwrap_or("");
                if target.contains('#') && target_no_fragment == base_no_fragment {
                    // Same-document fragment: real web semantics, no network, and the URL is the
                    // evidence.
                    let from = page.url.clone();
                    page.url = target.clone();
                    return Ok(Effect::FragmentNavigated {
                        from_url: from,
                        to_url: target,
                    });
                }
                let from = page.url.clone();
                page.goto(&target)
                    .map_err(|reason| ActError::NavigationFailed {
                        url: target.clone(),
                        reason,
                    })?;
                let status = page.status;
                return Ok(Effect::Navigated {
                    from_url: from,
                    to_url: target,
                    status,
                });
            }
        }
        if info.tag == "input" && matches!(info.input_type.as_deref(), Some("checkbox")) {
            let from = info.checked.unwrap_or(false);
            let to = !from;
            let doc = page.document_mut();
            set_checked(doc, node, to);
            return Ok(Effect::CheckboxToggled { label, from, to });
        }
        if info.tag == "input" && matches!(info.input_type.as_deref(), Some("radio")) {
            let group = info.name.clone().unwrap_or_default();
            let from = info.checked;
            let doc = page.document_mut();
            uncheck_radio_group(doc, node, &group);
            set_checked(doc, node, true);
            return Ok(Effect::RadioSelected {
                label,
                group,
                from,
                to: true,
            });
        }
        if is_submit_control(doc, node) {
            if enclosing_form(doc, node).is_none() {
                return Ok(Effect::ButtonActivated {
                    label,
                    submitted: false,
                    note: crate::agent::protocol::UNSUPPORTED_NOTE.to_string(),
                });
            }
            let form = enclosing_form(doc, node).unwrap_or(node);
            // End the immutable borrow of the page before the submission needs `&mut self`.
            let _ = doc;
            return self.submit_form(page_id, form, node);
        }
        // A control with no native semantics: report exactly that instead of pretending.
        Ok(Effect::ButtonActivated {
            label,
            submitted: false,
            note: crate::agent::protocol::UNSUPPORTED_NOTE.to_string(),
        })
    }

    /// Serialize `form`'s successful controls and perform its submission for real: GET becomes a
    /// navigation with the query string on the wire, POST a real `application/x-www-form-urlencoded`
    /// body. `submitter` is the control that triggered it (its own name/value participates, as a
    /// browser's does); pass the form index itself when the trigger was a key press.
    fn submit_form(
        &mut self,
        page_id: u64,
        form: usize,
        submitter: usize,
    ) -> Result<Effect, ActError> {
        let page = self.page_mut(page_id)?;
        let doc = page.document.as_ref().ok_or(ActError::NoDocument)?;
        let (form_label, method, action, mut fields) = collect_form(doc, submitter);
        if let Some(el) = doc.elements.get(submitter) {
            if let Some(name) = el.attr("name").filter(|n| !n.is_empty()) {
                let value = el.attr("value").unwrap_or("").to_string();
                if let Some(slot) = fields.iter_mut().find(|(k, _)| k == name) {
                    slot.1 = value;
                } else {
                    fields.push((name.to_string(), value));
                }
            }
        }
        let base = page.url.clone();
        let target = resolve_url(&base, &action);
        let status = if method.eq_ignore_ascii_case("post") {
            let body = url_encode_pairs(&fields);
            goto_post(page, &target, &body).map_err(|reason| ActError::NavigationFailed {
                url: target.clone(),
                reason,
            })?
        } else {
            let query = url_encode_pairs(&fields);
            page.goto(&append_query(&target, &query))
                .map_err(|reason| ActError::NavigationFailed {
                    url: target.clone(),
                    reason,
                })?;
            page.status
        };
        Ok(Effect::FormSubmitted {
            form_label,
            method,
            action: target,
            fields,
            submitted: true,
            status,
        })
    }

    fn perform_fill(
        &mut self,
        page_id: u64,
        node: usize,
        payload: &ActionPayload,
    ) -> Result<Effect, ActError> {
        let text = payload.text.clone().unwrap_or_default();
        let page = self.page_mut(page_id)?;
        let doc = page.document.as_ref().ok_or(ActError::NoDocument)?;
        let info = element_info(doc, node);
        let label = action_label(doc, node);
        let from = info.value.clone();
        let doc = page.document_mut();
        match info.tag.as_str() {
            "textarea" => doc.set_text_content(node, &text),
            _ => {
                if let Some(el) = doc.elements.get_mut(node) {
                    el.set_attr("value", &text);
                    // A text input's `value` is a property, not content; keeping the node's text
                    // in sync is what makes a viewer (and `serialize_html`) show the new value.
                    doc.set_text_content(node, &text);
                }
            }
        }
        Ok(Effect::ValueFilled {
            label,
            from,
            to: text,
        })
    }

    fn perform_select(
        &mut self,
        page_id: u64,
        node: usize,
        payload: &ActionPayload,
    ) -> Result<Effect, ActError> {
        let wanted = payload
            .value
            .clone()
            .or_else(|| payload.text.clone())
            .ok_or_else(|| ActError::InvalidPayload {
                reason: "select action requires payload.value".to_string(),
            })?;
        let page = self.page_mut(page_id)?;
        let doc = page.document.as_ref().ok_or(ActError::NoDocument)?;
        let from = selected_option_value(doc, node);
        let label = action_label(doc, node);
        let doc = page.document_mut();
        let (options, hit) =
            find_option(doc, node, &wanted).ok_or_else(|| ActError::InvalidPayload {
                reason: format!("no <option> matches {wanted:?} in select {label:?}"),
            })?;
        let value = option_value(doc, options[hit]);
        // `hit` is a position in `options`, not an element index — comparing the two would write
        // the selection onto whichever element happened to sit at that index.
        for (i, opt) in options.iter().enumerate() {
            if let Some(el) = doc.elements.get_mut(*opt) {
                if i == hit {
                    el.set_attr("selected", "");
                } else {
                    el.attributes.remove(&"selected".to_string());
                }
            }
        }
        Ok(Effect::SelectionChanged {
            label,
            from,
            to: value,
        })
    }

    fn perform_key(
        &mut self,
        session_id: &str,
        page_id: u64,
        node: usize,
        payload: &ActionPayload,
    ) -> Result<Effect, ActError> {
        let key = payload.key.clone().unwrap_or_default();
        // Phase 1 — read everything the key needs out of the DOM. The immutable borrow of the
        // page ends with this block, so the session-state mutations below are not fighting it.
        let (focusable, options, selected_at, submitter) = {
            let page = self.page(page_id)?;
            let doc = page.document.as_ref().ok_or(ActError::NoDocument)?;
            let (options, selected_at) = select_options(doc, node).unwrap_or((Vec::new(), None));
            (
                a11y::is_focusable(doc, node),
                options,
                selected_at,
                is_submit_control(doc, node) || form_submitter_context(doc, node),
            )
        };
        if !focusable {
            return Err(ActError::Unsupported {
                kind: ActionKind::Key.as_str().to_string(),
                reason: "target is not focusable, so a key press has no target".to_string(),
            });
        }
        // Phase 2 — move focus / decide activation. Focus is session state, kept out of the DOM:
        // the real DOM has no focus concept in this engine (see `a11y`'s module note on Tab order).
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.focus = Some(node);
        }
        let mut moved_focus = false;
        let mut activated = false;
        match key.as_str() {
            "Tab" | "Shift+Tab" => {
                let order = {
                    let page = self.page(page_id)?;
                    a11y::focusable_elements(page.document.as_ref().ok_or(ActError::NoDocument)?)
                };
                if order.is_empty() {
                    return Err(ActError::Unsupported {
                        kind: ActionKind::Key.as_str().to_string(),
                        reason: "document has no focusable elements".to_string(),
                    });
                }
                let backward = key == "Shift+Tab";
                let at = order.iter().position(|&i| i == node).unwrap_or(0);
                let next = if backward {
                    (at + order.len() - 1) % order.len()
                } else {
                    (at + 1) % order.len()
                };
                let target = order[next];
                if let Some(session) = self.sessions.get_mut(session_id) {
                    session.focus = Some(target);
                }
                moved_focus = target != node;
            }
            "Enter" => activated = submitter,
            "ArrowDown" | "ArrowUp" => {
                if !options.is_empty() {
                    let at = selected_at.unwrap_or(0);
                    let next = if key == "ArrowDown" {
                        (at + 1) % options.len()
                    } else {
                        (at + options.len() - 1) % options.len()
                    };
                    let page = self.page_mut(page_id)?;
                    let doc = page.document.as_mut().ok_or(ActError::NoDocument)?;
                    for (i, opt) in options.iter().enumerate() {
                        if let Some(el) = doc.elements.get_mut(*opt) {
                            if i == next {
                                el.set_attr("selected", "");
                            } else {
                                el.attributes.remove(&"selected".to_string());
                            }
                        }
                    }
                    activated = true;
                    moved_focus = true;
                }
            }
            "Escape" => {}
            other => {
                return Err(ActError::Unsupported {
                    kind: ActionKind::Key.as_str().to_string(),
                    reason: format!("key {other:?} is not implemented by this backend"),
                })
            }
        }
        // Enter activates the form: on a submit control that is a click; inside a form it is the
        // form's own submission. Both are the real native semantics, performed once.
        if activated {
            let form = {
                let page = self.page(page_id)?;
                let doc = page.document.as_ref().ok_or(ActError::NoDocument)?;
                enclosing_form(doc, node)
            };
            match form {
                Some(form) => {
                    self.submit_form(page_id, form, node)?;
                }
                None => {
                    self.perform_click(page_id, node)?;
                }
            }
        }
        Ok(Effect::KeyPressed {
            key,
            moved_focus,
            activated,
        })
    }

    fn perform_scroll(
        &mut self,
        session_id: &str,
        payload: &ActionPayload,
    ) -> Result<Effect, ActError> {
        let delta = payload.delta.unwrap_or(0);
        let page_id = self.session(session_id)?.page_id;
        let height = {
            let page = self.page(page_id)?;
            let doc = page.document.as_ref().ok_or(ActError::NoDocument)?;
            doc_metrics(doc, self.viewport_w).1
        };
        let max_scroll = (height - self.viewport_h).max(0);
        let session =
            self.sessions
                .get_mut(session_id)
                .ok_or_else(|| ActError::UnknownSession {
                    session_id: session_id.to_string(),
                })?;
        let from = session.scroll_y;
        let to = (from + delta).clamp(0, max_scroll);
        session.scroll_y = to;
        Ok(Effect::Scrolled {
            from,
            to,
            document_height: height,
        })
    }

    // ── observation ────────────────────────────────────────────────────────────────────────

    fn snapshot(&self, session_id: &str) -> Result<Snapshot, ActError> {
        let session = self.session(session_id)?;
        let page = self.page(session.page_id)?;
        let doc = page.document.as_ref().ok_or(ActError::NoDocument)?;
        let (_, rects) = layout::layout_page_with_geometry(doc, self.viewport_w, self.viewport_h);
        let (_, document_height) = doc_metrics(doc, self.viewport_w);

        let full_text = doc
            .document_element
            .map(|root| doc.inner_text(root))
            .unwrap_or_default();
        let (text, text_truncated) = truncate(&full_text, MAX_TEXT_BYTES);

        let mut actions: Vec<OfferedAction> = Vec::new();
        let mut nodes: Vec<usize> = Vec::new();
        let mut actions_truncated = false;
        if !is_hidden(doc, doc.document_element.unwrap_or(0)) {
            push_action(
                doc,
                &rects,
                session_id,
                session,
                OfferActionInput {
                    node: doc.document_element.unwrap_or(0),
                    kind: ActionKind::Scroll,
                },
                session.scroll_y,
                &mut actions,
                &mut nodes,
                &mut actions_truncated,
            );
        }
        for node in 0..doc.elements.len() {
            if actions_truncated {
                break;
            }
            if is_hidden(doc, node) {
                continue;
            }
            if let Some(kind) = clickable_kind(doc, node) {
                push_action(
                    doc,
                    &rects,
                    session_id,
                    session,
                    OfferActionInput { node, kind },
                    session.scroll_y,
                    &mut actions,
                    &mut nodes,
                    &mut actions_truncated,
                );
            }
            // Editable and choice controls are offered under their own kinds — an agent needs to
            // know that this element can be typed into or chosen from, not only that it can be
            // clicked.
            for kind in [ActionKind::Fill, ActionKind::Select] {
                if !offer_kind_applies(doc, node, kind) || actions_truncated {
                    continue;
                }
                push_action(
                    doc,
                    &rects,
                    session_id,
                    session,
                    OfferActionInput { node, kind },
                    session.scroll_y,
                    &mut actions,
                    &mut nodes,
                    &mut actions_truncated,
                );
            }
        }

        let focused_handle = session
            .focus
            .and_then(|focus| nodes.iter().position(|n| *n == focus))
            .map(|i| actions[i].handle.clone());

        Ok(Snapshot {
            observation: Observation {
                backend: BackendIdentity::default(),
                session_id: session_id.to_string(),
                page_id: session.page_id,
                revision: session.revision,
                url: page.url.clone(),
                title: doc.title.clone(),
                text,
                text_truncated,
                actions,
                actions_truncated,
                capabilities: Capabilities::default(),
                scroll_y: session.scroll_y,
                document_height,
                focused_handle,
                status: page.status,
            },
            nodes,
        })
    }

    // ── session plumbing ──────────────────────────────────────────────────────────────────

    fn ensure_session(&mut self, session_id: &str) -> u64 {
        if let Some(session) = self.sessions.get(session_id) {
            return session.page_id;
        }
        let ctx = self.browser.new_context(format!("agent-{session_id}"));
        let page_id = ctx.new_page();
        self.sessions.insert(
            session_id.to_string(),
            Session {
                id: session_id.to_string(),
                ctx_id: format!("agent-{session_id}"),
                page_id,
                revision: 1,
                focus: None,
                scroll_y: 0,
                handles: HashMap::new(),
            },
        );
        page_id
    }

    /// Recompute the observation after a side effect and retire the previous handles: the
    /// revision increments first, so every handle from the previous observation is dead.
    fn commit(&mut self, session_id: &str) -> Result<Observation, ActError> {
        let session =
            self.sessions
                .get_mut(session_id)
                .ok_or_else(|| ActError::UnknownSession {
                    session_id: session_id.to_string(),
                })?;
        // Retire every handle issued by the previous observation *before* the new one is built,
        // so the handles the caller receives are the ones that resolve.
        session.revision += 1;
        let snapshot = self.snapshot(session_id)?;
        let session =
            self.sessions
                .get_mut(session_id)
                .ok_or_else(|| ActError::UnknownSession {
                    session_id: session_id.to_string(),
                })?;
        session.handles = snapshot
            .observation
            .actions
            .iter()
            .zip(snapshot.nodes.iter())
            .map(|(a, n)| (a.handle.clone(), *n))
            .collect();
        Ok(snapshot.observation)
    }

    fn session(&self, session_id: &str) -> Result<&Session, ActError> {
        self.sessions
            .get(session_id)
            .ok_or_else(|| ActError::UnknownSession {
                session_id: session_id.to_string(),
            })
    }

    fn page(&self, page_id: u64) -> Result<&Page, ActError> {
        self.page_session(page_id).ok_or(ActError::NoDocument)
    }

    fn page_mut(&mut self, page_id: u64) -> Result<&mut Page, ActError> {
        let ctx_id = self
            .sessions
            .values()
            .find(|s| s.page_id == page_id)
            .map(|s| s.ctx_id.clone())
            .ok_or(ActError::NoDocument)?;
        self.browser
            .context_mut(&ctx_id)
            .and_then(|ctx| ctx.page_mut(page_id))
            .ok_or(ActError::NoDocument)
    }

    fn page_session(&self, page_id: u64) -> Option<&Page> {
        let ctx_id = self
            .sessions
            .values()
            .find(|s| s.page_id == page_id)
            .map(|s| s.ctx_id.as_str())?;
        self.browser
            .context(ctx_id)
            .and_then(|ctx| ctx.page(page_id))
    }

    /// Distinguish "this handle is live in another session" from "this handle does not exist".
    /// Cross-session use is a caller bug worth seeing in the log, so it is not folded into the
    /// generic unknown-handle error.
    fn classify_unknown_handle(&self, session_id: &str, handle: &str) -> ActError {
        for (id, session) in &self.sessions {
            if id == session_id {
                continue;
            }
            if session.handles.contains_key(handle) {
                return ActError::CrossSession {
                    owner_session: id.clone(),
                };
            }
        }
        ActError::UnknownHandle {
            handle: handle.to_string(),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────────────────────
// §2 · ELEMENT FACTS — read straight off the real DOM, no heuristics beyond what is written here
// ─────────────────────────────────────────────────────────────────────────────────────────────

struct ElementInfo {
    tag: String,
    input_type: Option<String>,
    disabled: bool,
    readonly: bool,
    required: bool,
    checked: Option<bool>,
    name: Option<String>,
    value: Option<String>,
    href: Option<String>,
    action: Option<String>,
    method: Option<String>,
}

fn element_info(doc: &Document, node: usize) -> ElementInfo {
    let Some(el) = doc.elements.get(node) else {
        return ElementInfo {
            tag: String::new(),
            input_type: None,
            disabled: false,
            readonly: false,
            required: false,
            checked: None,
            name: None,
            value: None,
            href: None,
            action: None,
            method: None,
        };
    };
    let tag = el.tag_name.to_ascii_lowercase();
    let input_type = if tag == "input" {
        Some(el.attr("type").unwrap_or("text").to_ascii_lowercase())
    } else {
        None
    };
    ElementInfo {
        tag,
        input_type,
        disabled: is_disabled(doc, node),
        readonly: el.attr("readonly").is_some(),
        required: el.attr("required").is_some(),
        checked: el.attr("checked").map(|v| !v.eq_ignore_ascii_case("false")),
        name: el.attr("name").map(str::to_string),
        value: el.attr("value").map(str::to_string),
        href: el.attr("href").map(str::to_string),
        action: el.attr("action").map(str::to_string),
        method: el.attr("method").map(str::to_string),
    }
}

/// `disabled` on the element, `aria-disabled="true"`, or an ancestor `<fieldset disabled>` —
/// the three ways HTML actually disables a control.
fn is_disabled(doc: &Document, node: usize) -> bool {
    let Some(el) = doc.elements.get(node) else {
        return false;
    };
    if el.attr("disabled").is_some() {
        return true;
    }
    if el
        .attr("aria-disabled")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    {
        return true;
    }
    let mut cursor = el.node.parent;
    while let Some(idx) = cursor {
        let Some(parent) = doc.elements.get(idx) else {
            break;
        };
        if parent.tag_name.eq_ignore_ascii_case("fieldset") && parent.attr("disabled").is_some() {
            return true;
        }
        cursor = parent.node.parent;
    }
    false
}

/// `hidden` / `aria-hidden="true"` on the element or an ancestor, plus the elements that are
/// never observable anyway (`script`, `style`, `head`, `noscript`).
fn is_hidden(doc: &Document, node: usize) -> bool {
    let Some(el) = doc.elements.get(node) else {
        return true;
    };
    let tag = el.tag_name.to_ascii_lowercase();
    if matches!(
        tag.as_str(),
        "script" | "style" | "head" | "noscript" | "template"
    ) {
        return true;
    }
    if el.attr("hidden").is_some() {
        return true;
    }
    if el
        .attr("aria-hidden")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    {
        return true;
    }
    if el
        .attr("style")
        .is_some_and(|s| s.replace(' ', "").contains("display:none"))
    {
        return true;
    }
    let mut cursor = el.node.parent;
    while let Some(idx) = cursor {
        let Some(parent) = doc.elements.get(idx) else {
            break;
        };
        if parent.attr("hidden").is_some()
            || parent
                .attr("aria-hidden")
                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
            || parent
                .attr("style")
                .is_some_and(|s| s.replace(' ', "").contains("display:none"))
        {
            return true;
        }
        cursor = parent.node.parent;
    }
    false
}

/// Which click semantics apply to this element, if any. `None` = not offered at all.
fn clickable_kind(doc: &Document, node: usize) -> Option<ActionKind> {
    let info = element_info(doc, node);
    match info.tag.as_str() {
        "a" | "area" if info.href.is_some() => Some(ActionKind::Click),
        "button" => Some(ActionKind::Click),
        "summary" => Some(ActionKind::Click),
        "input" => match info.input_type.as_deref() {
            Some("checkbox") | Some("radio") | Some("submit") | Some("button") | Some("image")
            | Some("reset") => Some(ActionKind::Click),
            _ => None,
        },
        _ => None,
    }
}

/// Whether this element carries `fill` / `select` semantics. Checkboxes, radios, buttons, files
/// and hidden inputs are excluded: they are click targets, not text entry.
fn offer_kind_applies(doc: &Document, node: usize, kind: ActionKind) -> bool {
    let info = element_info(doc, node);
    match kind {
        ActionKind::Fill => match info.tag.as_str() {
            "textarea" => true,
            "input" => matches!(
                info.input_type.as_deref(),
                Some("text")
                    | Some("search")
                    | Some("email")
                    | Some("url")
                    | Some("tel")
                    | Some("password")
                    | Some("number")
            ),
            _ => false,
        },
        ActionKind::Select => info.tag == "select",
        _ => false,
    }
}

fn is_submit_control(doc: &Document, node: usize) -> bool {
    let info = element_info(doc, node);
    if info.tag == "button" {
        return !info.input_type.as_deref().is_some_and(|t| t == "button");
    }
    info.tag == "input" && matches!(info.input_type.as_deref(), Some("submit") | Some("image"))
}

/// Enter pressed inside a form on a text control submits, exactly as a browser does.
fn form_submitter_context(doc: &Document, node: usize) -> bool {
    let info = element_info(doc, node);
    let editable = matches!(info.tag.as_str(), "input" | "textarea" | "select");
    editable && enclosing_form(doc, node).is_some()
}

fn enclosing_form(doc: &Document, node: usize) -> Option<usize> {
    let mut cursor = doc.elements.get(node)?.node.parent;
    while let Some(idx) = cursor {
        let el = doc.elements.get(idx)?;
        if el.tag_name.eq_ignore_ascii_case("form") {
            return Some(idx);
        }
        cursor = el.node.parent;
    }
    None
}

/// Serialize a form's successful controls exactly as `application/x-www-form-urlencoded` would:
/// disabled controls are not successful, unchecked checkboxes/radios are not successful, and a
/// `<select>` contributes its selected option (or its first option when none is selected).
fn collect_form(doc: &Document, node: usize) -> (String, String, String, Vec<(String, String)>) {
    let Some(form) = enclosing_form(doc, node) else {
        return (String::new(), "get".into(), String::new(), Vec::new());
    };
    let Some(el) = doc.elements.get(form) else {
        return (String::new(), "get".into(), String::new(), Vec::new());
    };
    let label = a11y::accessible_name(doc, form);
    let method = el.attr("method").unwrap_or("get").to_ascii_lowercase();
    let action = el.attr("action").unwrap_or("").to_string();
    let mut fields: Vec<(String, String)> = Vec::new();
    collect_controls(doc, form, node, &mut fields);
    (label, method, action, fields)
}

fn collect_controls(
    doc: &Document,
    root: usize,
    submitter: usize,
    fields: &mut Vec<(String, String)>,
) {
    doc.walk_children(root, &mut |idx, el| {
        if idx == submitter || is_disabled(doc, idx) {
            return;
        }
        let tag = el.tag_name.to_ascii_lowercase();
        let Some(name) = el.attr("name").filter(|n| !n.is_empty()) else {
            return;
        };
        match tag.as_str() {
            "input" => {
                let itype = el.attr("type").unwrap_or("text").to_ascii_lowercase();
                match itype.as_str() {
                    "checkbox" | "radio" => {
                        if el.attr("checked").is_some() {
                            fields
                                .push((name.to_string(), el.attr("value").unwrap_or("on").into()));
                        }
                    }
                    "submit" | "button" | "reset" | "image" => {}
                    _ => fields.push((name.to_string(), el.attr("value").unwrap_or("").into())),
                }
            }
            "textarea" => fields.push((name.to_string(), doc.inner_text(idx))),
            "select" => {
                let value = selected_option_value(doc, idx)
                    .unwrap_or_else(|| first_option_value(doc, idx).unwrap_or_default());
                fields.push((name.to_string(), value));
            }
            _ => {}
        }
    });
}

fn select_options(doc: &Document, node: usize) -> Option<(Vec<usize>, Option<usize>)> {
    let el = doc.elements.get(node)?;
    if !el.tag_name.eq_ignore_ascii_case("select") {
        return None;
    }
    let mut options = Vec::new();
    let mut selected = None;
    doc.walk_children(node, &mut |idx, child| {
        if child.tag_name.eq_ignore_ascii_case("option") {
            if child.attr("selected").is_some() && selected.is_none() {
                selected = Some(options.len());
            }
            options.push(idx);
        }
    });
    // A single-row `<select>` with no `selected` attribute still has a selection: the browser
    // defaults it to the first option, and reporting "none" would make a real form fill wrong.
    if selected.is_none() && !options.is_empty() && !is_multi_select(doc, node) {
        selected = Some(0);
    }
    Some((options, selected))
}

fn is_multi_select(doc: &Document, node: usize) -> bool {
    doc.elements
        .get(node)
        .and_then(|el| el.attr("multiple"))
        .is_some()
}

fn find_option(doc: &Document, node: usize, wanted: &str) -> Option<(Vec<usize>, usize)> {
    let (options, _) = select_options(doc, node)?;
    let by_value = options.iter().position(|&o| option_value(doc, o) == wanted);
    let hit = match by_value {
        Some(i) => i,
        None => {
            let by_label = options.iter().position(|&o| {
                doc.inner_text(o).trim().to_ascii_lowercase() == wanted.trim().to_ascii_lowercase()
            });
            by_label?
        }
    };
    Some((options, hit))
}

fn option_value(doc: &Document, node: usize) -> String {
    doc.elements
        .get(node)
        .and_then(|el| el.attr("value"))
        .map(str::to_string)
        .unwrap_or_else(|| doc.inner_text(node))
}

fn selected_option_value(doc: &Document, node: usize) -> Option<String> {
    let (options, selected) = select_options(doc, node)?;
    let at = selected?;
    options.get(at).map(|&o| option_value(doc, o))
}

fn first_option_value(doc: &Document, node: usize) -> Option<String> {
    let (options, _) = select_options(doc, node)?;
    options.first().map(|&o| option_value(doc, o))
}

fn set_checked(doc: &mut Document, node: usize, checked: bool) {
    if let Some(el) = doc.elements.get_mut(node) {
        if checked {
            el.set_attr("checked", "");
        } else {
            el.attributes.remove(&"checked".to_string());
        }
    }
}

/// Radio semantics: selecting one radio unselects the rest of its group (same `name`, same form).
fn uncheck_radio_group(doc: &mut Document, node: usize, group: &str) {
    let Some(info) = doc.elements.get(node) else {
        return;
    };
    let form = info.node.parent.and_then(|p| enclosing_form(doc, p));
    let same_form = |idx: usize| form.is_none() || enclosing_form(doc, idx) == form;
    let victims: Vec<usize> = doc
        .elements
        .iter()
        .enumerate()
        .filter(|(idx, el)| {
            el.tag_name.eq_ignore_ascii_case("input")
                && el.attr("type").unwrap_or("text").to_ascii_lowercase() == "radio"
                && el.attr("name").unwrap_or("") == group
                && same_form(*idx)
        })
        .map(|(idx, _)| idx)
        .collect();
    for idx in victims {
        set_checked(doc, idx, false);
    }
}

// ─────────────────────────────────────────────────────────────────────────────────────────────
// §3 · OFFERED-ACTION CONSTRUCTION
// ─────────────────────────────────────────────────────────────────────────────────────────────

struct OfferActionInput {
    node: usize,
    kind: ActionKind,
}

#[allow(clippy::too_many_arguments)]
fn push_action(
    doc: &Document,
    rects: &[ElementRect],
    session_id: &str,
    session: &Session,
    input: OfferActionInput,
    scroll_y: i64,
    actions: &mut Vec<OfferedAction>,
    nodes: &mut Vec<usize>,
    truncated: &mut bool,
) {
    if actions.len() >= MAX_ACTIONS {
        *truncated = true;
        return;
    }
    let node = input.node;
    let kind = input.kind;
    let info = element_info(doc, node);
    let geometry = a11y::element_rect(rects, node).map(|r| Rect {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
    });
    let label = action_label(doc, node);
    let mut value = match kind {
        ActionKind::Fill => Some(info.value.clone().unwrap_or_default()),
        ActionKind::Select => selected_option_value(doc, node),
        _ => info.value.clone(),
    };
    let mut state = ElementState {
        disabled: info.disabled,
        checked: if matches!(info.input_type.as_deref(), Some("checkbox") | Some("radio")) {
            // An unchecked box is a known state, not an unknown one: only non-checkable elements
            // report `None`.
            Some(info.checked.unwrap_or(false))
        } else {
            None
        },
        selected: selected_option_value(doc, node),
        focused: session.focus == Some(node),
        required: info.required,
        readonly: info.readonly,
    };
    // An input with no `value` attribute is not empty-valued; it is unknown until filled. That
    // distinction is reported rather than flattened to `Some("")`.
    if kind == ActionKind::Fill && info.value.is_none() {
        value = None;
    }
    if state.selected.as_deref() == Some("") {
        state.selected = None;
    }
    let href = match (&info.href, info.action.as_deref()) {
        (Some(href), _) => Some(href.clone()),
        (None, Some(action)) => Some(action.to_string()),
        (None, None) => None,
    };
    actions.push(OfferedAction {
        handle: handle_for(session_id, session.revision, node, kind),
        kind,
        role: if kind == ActionKind::Scroll {
            "document".to_string()
        } else {
            a11y::effective_role(doc, node)
        },
        label: if kind == ActionKind::Scroll {
            format!("page {}", doc.base_uri)
        } else {
            label
        },
        value,
        state,
        geometry,
        viewport_y: geometry.map(|g| g.y - scroll_y),
        href,
        focusable: a11y::is_focusable(doc, node),
        description: if kind == ActionKind::Scroll {
            ":root".to_string()
        } else {
            a11y::describe_selector(doc, node)
        },
    });
    nodes.push(node);
}

/// Accessible name first, then visible text, then the identifying attributes an agent can still
/// act on. The order is fixed and documented so a consumer can trust the label as a key.
fn action_label(doc: &Document, node: usize) -> String {
    let name = a11y::accessible_name(doc, node);
    if !name.trim().is_empty() {
        return name.trim().to_string();
    }
    let text = doc.inner_text(node);
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !collapsed.is_empty() {
        return collapsed;
    }
    if let Some(el) = doc.elements.get(node) {
        for key in ["value", "name", "id", "placeholder"] {
            if let Some(v) = el.attr(key).filter(|v| !v.trim().is_empty()) {
                return v.trim().to_string();
            }
        }
    }
    a11y::describe_selector(doc, node)
}

/// `(paint ops, document height)` — the height is the lowest bottom edge any painted box reaches,
/// so scroll clamping is bounded by real layout rather than a guess.
fn doc_metrics(doc: &Document, viewport_w: i64) -> (Vec<layout::PaintOp>, i64) {
    let (ops, rects) = layout::layout_page_with_geometry(doc, viewport_w, 0);
    let height = rects.iter().map(|r| r.y + r.h).max().unwrap_or(0);
    (ops, height)
}

fn truncate(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_string(), false);
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_string(), true)
}

/// Opaque handle: FNV-1a over `(session, revision, node, kind)`. Not reversible, not a selector,
/// and valid only for that one revision — which is what makes "stale" decidable.
fn handle_for(session: &str, revision: u64, node: usize, kind: ActionKind) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for b in bytes {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    mix(session.as_bytes());
    mix(b"\x1f");
    mix(revision.to_le_bytes().as_slice());
    mix(b"\x1f");
    mix(node.to_le_bytes().as_slice());
    mix(b"\x1f");
    mix(kind.as_str().as_bytes());
    format!("ab-{hash:016x}")
}

// ─────────────────────────────────────────────────────────────────────────────────────────────
// §4 · URL SEMANTICS — the minimum correct relative-reference resolution
// ─────────────────────────────────────────────────────────────────────────────────────────────

/// POST a form body through the page's own transport and return the real HTTP status. A native
/// `method="post"` submission is real web semantics, so it is performed rather than reported as
/// a no-op — and if the navigation fails, the caller gets the failure instead of a false success.
fn goto_post(page: &mut Page, url: &str, body: &str) -> Result<u16, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("build runtime for POST: {e}"))?;
    let outcome = runtime.block_on(async { page.navigate_async(url, None, Some(body)).await });
    match outcome {
        Ok(_) => Ok(page.status),
        Err(e) => Err(e.to_string()),
    }
}

/// Resolve `href` against `base`. Handles absolute URLs, protocol-relative URLs, absolute
/// paths, query-only and fragment-only references, and plain relative paths. Returns `href`
/// unchanged when it is not resolvable, so a caller sees the literal reference rather than a
/// silently rewritten one.
pub fn resolve_url(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty() {
        return base.to_string();
    }
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    let (scheme, rest) = match base.split_once("://") {
        Some((s, r)) => (s, r),
        None => return href.to_string(),
    };
    let (authority, path) = match rest.split_once('/') {
        Some((a, p)) => (a, p),
        None => (rest, ""),
    };
    if let Some(host) = href.strip_prefix("//") {
        return format!("{scheme}://{host}");
    }
    if href.starts_with('#') || href.starts_with('?') {
        let base_path = path.split(['#', '?']).next().unwrap_or("");
        return format!("{scheme}://{authority}/{base_path}{href}");
    }
    if href.starts_with('/') {
        return format!("{scheme}://{authority}{href}");
    }
    // Plain relative path: resolve against the base's directory. `dir` keeps the trailing slash
    // when there is one, so this cannot produce a doubled separator.
    let dir = match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "",
    };
    format!("{scheme}://{authority}/{dir}{href}")
}

fn append_query(url: &str, query: &str) -> String {
    if query.is_empty() {
        return url.to_string();
    }
    let sep = if url.contains('?') { '&' } else { '?' };
    format!("{url}{sep}{query}")
}

fn url_encode_pairs(fields: &[(String, String)]) -> String {
    fields
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
