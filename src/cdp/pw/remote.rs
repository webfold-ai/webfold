//! Frames: the windows, documents and elements of other pages (the documents of `<iframe>`s, and the page that holds
//! them) reached from script. A value from another page is a [`Host::Remote`]: reading it, writing it and calling it
//! run in that page's interpreter, and what comes back is wrapped again.

use super::eval::*;
use super::value::*;
use std::rc::Rc;

/// The scheme, host and port of `url`.
pub(super) fn origin_of(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    if scheme.is_empty() || matches!(scheme, "about" | "data" | "blob") {
        return "null".into();
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        rest[..end].to_ascii_lowercase()
    )
}

/// Window properties a cross-origin frame still answers.
const CROSS_ORIGIN_WINDOW: &[&str] = &[
    "postMessage",
    "frames",
    "length",
    "parent",
    "top",
    "self",
    "window",
    "closed",
    "opener",
    "close",
    "focus",
    "blur",
    "location",
];

impl Interp<'_> {
    pub(super) fn page_origin(&self, page: u64) -> String {
        if page == self.env.page {
            return origin_of(&self.env.url);
        }
        origin_of(self.engine.page_url(page).unwrap_or(""))
    }

    pub(super) fn same_origin_as(&self, page: u64) -> bool {
        let mine = origin_of(&self.env.url);
        let theirs = self.page_origin(page);
        // an `about:blank` or `srcdoc` document takes its creator's origin
        theirs == "null" && mine != "null" || mine == theirs
    }

    fn security_error<T>(&self) -> R<T> {
        let origin = origin_of(&self.env.url);
        throw(
            self,
            "SecurityError",
            &format!(
                "Blocked a frame with origin \"{origin}\" from accessing a cross-origin frame."
            ),
        )
    }

    /// The environment page `page` runs with: this page's, with the document that is its own.
    fn page_env_for(&self, page: u64) -> Env {
        Env {
            page,
            viewport: self.env.viewport,
            scroll: (0, 0),
            media: self.env.media.clone(),
            url: self
                .engine
                .page_url(page)
                .unwrap_or("about:blank")
                .to_string(),
            device_scale_factor: self.env.device_scale_factor,
            user_agent: self.env.user_agent.clone(),
            has_focus: false,
        }
    }

    /// Run `f` in an interpreter for `page`. `None` when the page is gone.
    pub(super) fn with_page<T>(
        &mut self,
        page: u64,
        f: impl FnOnce(&mut Interp<'_>) -> T,
    ) -> Option<T> {
        self.engine.page_document(page)?;
        let env = self.page_env_for(page);
        let mut it = Interp::new(&mut *self.engine, env);
        Some(f(&mut it))
    }

    pub(super) fn remote(page: u64, h: Host) -> V {
        V::host(Host::Remote(page, Rc::new(h)))
    }

    /// Wrap a value that came out of `page`'s interpreter for use in this one.
    pub(super) fn remote_wrap(&mut self, page: u64, v: V) -> V {
        // a value that is this page's own, coming back
        if let Some(Host::Remote(p, h)) = v.host_kind() {
            if p == self.env.page {
                return V::host((*h).clone());
            }
            return v;
        }
        if page == self.env.page {
            return v;
        }
        if let Some(h) = v.host_kind() {
            return match h {
                Host::Element(_)
                | Host::TextNode(_)
                | Host::Document
                | Host::Window
                | Host::Style(_)
                | Host::ClassList(_)
                | Host::Location
                | Host::Storage(_)
                | Host::History
                | Host::Dataset(_)
                | Host::Navigator
                | Host::Performance
                | Host::Selection => Self::remote(page, h),
                _ => v,
            };
        }
        if v.is_array() {
            let items = v.array_items().unwrap_or_default();
            let wrapped: Vec<V> = items
                .into_iter()
                .map(|x| self.remote_wrap(page, x))
                .collect();
            return V::array(wrapped);
        }
        v
    }

    /// A value passed to `page`'s interpreter: its own hosts lose their wrapper.
    pub(super) fn remote_unwrap(&self, page: u64, v: &V) -> V {
        match v.host_kind() {
            Some(Host::Remote(p, h)) if p == page => V::host((*h).clone()),
            _ => v.clone(),
        }
    }

    /// May this page reach `key` of `inner` in `page`?
    fn remote_guard(&mut self, page: u64, inner: &Host, key: &str) -> R<()> {
        if page == self.env.page || self.same_origin_as(page) {
            return Ok(());
        }
        let ok = matches!(inner, Host::Window)
            && (CROSS_ORIGIN_WINDOW.contains(&key) || key.parse::<usize>().is_ok())
            || matches!(inner, Host::Location) && matches!(key, "href" | "replace" | "assign");
        if ok {
            Ok(())
        } else {
            self.security_error()
        }
    }

    pub(super) fn remote_get(&mut self, page: u64, inner: &Host, key: &str) -> R {
        self.remote_guard(page, inner, key)?;
        if matches!(inner, Host::Location) && !self.same_origin_as(page) {
            return Ok(V::Undef);
        }
        let hv = V::host(inner.clone());
        let k = key.to_string();
        let got = self.with_page(page, move |it| it.get_member(&hv, &k));
        match got {
            Some(Ok(v)) => Ok(self.remote_wrap(page, v)),
            Some(Err(e)) => Err(e),
            None => Ok(V::Undef),
        }
    }

    pub(super) fn remote_set(&mut self, page: u64, inner: &Host, key: &str, v: V) -> R<()> {
        self.remote_guard(page, inner, key)?;
        let hv = V::host(inner.clone());
        let k = key.to_string();
        let value = self.remote_unwrap(page, &v);
        match self.with_page(page, move |it| it.set_member(&hv, &k, value)) {
            Some(r) => r,
            None => Ok(()),
        }
    }

    pub(super) fn remote_call(
        &mut self,
        page: u64,
        inner: &Host,
        name: &str,
        args: &[V],
    ) -> R<Option<V>> {
        self.remote_guard(page, inner, name)?;
        if matches!(inner, Host::Window) && name == "postMessage" {
            self.post_message_to(page, args)?;
            return Ok(Some(V::Undef));
        }
        let hv = V::host(inner.clone());
        let n = name.to_string();
        let argv: Vec<V> = args.iter().map(|a| self.remote_unwrap(page, a)).collect();
        match self.with_page(page, move |it| it.call_method(&hv, &n, argv)) {
            Some(Ok(v)) => Ok(Some(self.remote_wrap(page, v))),
            Some(Err(e)) => Err(e),
            None => Ok(Some(V::Undef)),
        }
    }

    pub(super) fn remote_to_string(&mut self, page: u64, inner: &Host) -> String {
        let h = inner.clone();
        self.with_page(page, move |it| it.host_to_string(&h))
            .unwrap_or_default()
    }

    pub(super) fn remote_iterate(&mut self, page: u64, inner: &Host) -> R<Vec<V>> {
        let h = inner.clone();
        match self.with_page(page, move |it| it.host_iterate(&h)) {
            Some(Ok(items)) => Ok(items
                .into_iter()
                .map(|x| self.remote_wrap(page, x))
                .collect()),
            Some(Err(e)) => Err(e),
            None => Ok(Vec::new()),
        }
    }

    // ───────────── window.frames, parent, top ─────────────

    pub(super) fn frame_windows(&mut self) -> Vec<(usize, u64)> {
        let page = self.env.page;
        self.engine.sync_frames(page)
    }

    /// `window.parent`, `window.top` and `window.frameElement` of this page.
    pub(super) fn frame_relative(&mut self, key: &str) -> V {
        let page = self.env.page;
        match key {
            "parent" => match self.engine.frame_parent(page) {
                Some((p, _)) => Self::remote(p, Host::Window),
                None => V::host(Host::Window),
            },
            "top" => {
                let root = self.engine.frame_root(page);
                if root == page {
                    V::host(Host::Window)
                } else {
                    Self::remote(root, Host::Window)
                }
            }
            "frameElement" => match self.engine.frame_parent(page) {
                Some((p, el)) if self.same_origin_as(p) => Self::remote(p, Host::Element(el)),
                _ => V::Null,
            },
            _ => V::Undef,
        }
    }

    /// `iframe.contentWindow` / `iframe.contentDocument` of iframe element `el` of this page.
    pub(super) fn iframe_content(&mut self, el: usize, document: bool) -> V {
        let page = self.env.page;
        let Some((_, child)) = self
            .engine
            .sync_frames(page)
            .into_iter()
            .find(|(e, _)| *e == el)
        else {
            return V::Null;
        };
        if document {
            if self.same_origin_as(child) {
                Self::remote(child, Host::Document)
            } else {
                V::Null
            }
        } else {
            Self::remote(child, Host::Window)
        }
    }

    // ───────────── postMessage ─────────────

    /// `target.postMessage(data, targetOrigin)`: queued, delivered as a `message` event on the target window's turn.
    pub(super) fn post_message_to(&mut self, target: u64, args: &[V]) -> R<()> {
        let data = match args.first() {
            Some(d) => {
                let mut seen = Vec::new();
                self.structured_clone_value(d, &mut seen)?
            }
            None => V::Undef,
        };
        let origin = origin_of(&self.env.url);
        let source = self.env.page;
        self.engine.queue_message(
            target,
            super::world::PendingMessage {
                data,
                origin,
                source,
            },
        );
        Ok(())
    }

    /// Deliver the `message` events queued for `target`'s window.
    pub(super) fn deliver_message(&mut self, msg: super::world::PendingMessage) -> R<()> {
        let source = if msg.source == self.env.page {
            V::host(Host::Window)
        } else {
            Self::remote(msg.source, Host::Window)
        };
        let ev = self.make_event(
            "message",
            false,
            false,
            vec![
                ("data".into(), msg.data),
                ("origin".into(), V::str(&msg.origin)),
                ("lastEventId".into(), V::str("")),
                ("source".into(), source),
                ("ports".into(), V::array(vec![])),
            ],
        );
        ev.set_own("isTrusted", V::Bool(true));
        self.dispatch_event_world(super::world::Tgt::Window, &ev)?;
        self.drain_jobs()
    }
}

/// Deliver queued `postMessage` calls to their windows. `env_for` builds the environment of a target page.
pub(in crate::cdp) fn deliver_messages(
    engine: &mut crate::engine::Engine,
    env_for: &dyn Fn(&crate::engine::Engine, u64) -> Option<Env>,
) -> bool {
    super::stack::on_big_stack(|| {
        let queued = engine.take_messages();
        let any = !queued.is_empty();
        for (target, msg) in queued {
            let Some(env) = env_for(engine, target) else {
                continue;
            };
            let mut it = Interp::new(engine, env);
            if let Err(Ctl::Throw(e)) = it.deliver_message(msg) {
                it.report_uncaught(&e);
            }
        }
        any
    })
}
