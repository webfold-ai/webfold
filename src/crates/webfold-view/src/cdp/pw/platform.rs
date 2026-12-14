//! Smaller platform objects built on the marker-object pattern: `caches`, `navigator.clipboard`, constructable
//! stylesheets, `<dialog>`, `Intl.DurationFormat`, `computedStyleMap`, view transitions and `Element.animate`.

use super::eval::*;
use super::host::arg;
use super::value::*;
use super::world::Tgt;

/// Append the style sheet a document element contributes: a `<style>` element's text, or the fetched
/// text of a loaded `<link rel="stylesheet">`. The `bool` marks a `<style>` element, the only owner
/// whose `textContent` is its sheet's CSS.
fn push_style_sheet(
    d: &crate::dom::Document,
    idx: usize,
    e: &crate::dom::Element,
    out: &mut Vec<(usize, String, bool, bool)>,
) {
    if e.tag_name.eq_ignore_ascii_case("style") {
        out.push((idx, d.inner_text(idx), true, false));
    } else if let Some(s) = d.linked_style(idx) {
        out.push((idx, s.css.clone(), false, !s.meta.applies()));
    }
}

impl Interp<'_> {
    pub(super) fn window_singleton(&mut self, key: &str, mk: impl FnOnce() -> V) -> V {
        if let Some(v) = self.get_expando(&Tgt::Window, key) {
            return v;
        }
        let v = mk();
        self.set_expando(Tgt::Window, key, v.clone());
        v
    }

    pub(super) fn caches_object(&mut self) -> V {
        self.window_singleton("%caches", || {
            V::object(vec![
                ("%caches", V::Bool(true)),
                ("%store", V::array(vec![])),
            ])
        })
    }

    pub(super) fn clipboard_object(&mut self) -> V {
        self.window_singleton("%clipboard", || {
            V::object(vec![("%clip", V::Bool(true)), ("%text", V::str(""))])
        })
    }

    fn request_url(&mut self, v: &V) -> R<String> {
        if let Some(V::Str(u)) = v.own("url") {
            return Ok(u.to_string());
        }
        let r = self.construct_request(&[v.clone()])?;
        Ok(match r.own("url") {
            Some(V::Str(u)) => u.to_string(),
            _ => String::new(),
        })
    }

    pub(super) fn cache_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        if this.own("%caches").is_some() {
            let store = this.own("%store").unwrap_or(V::Undef);
            let named = |me: &mut Self, n: &str| -> Option<V> {
                store
                    .array_items()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|c| matches!(c.own("%name"), Some(V::Str(s)) if &*s == n))
                    .map(|c| {
                        let _ = me;
                        c
                    })
            };
            return Ok(Some(match name {
                "open" => {
                    let n = self.to_str(&a0)?;
                    let c = match named(self, &n) {
                        Some(c) => c,
                        None => {
                            let c = V::object(vec![
                                ("%cache", V::Bool(true)),
                                ("%name", V::str(&n)),
                                ("%entries", V::array(vec![])),
                            ]);
                            if let V::Obj(o) = &store {
                                if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                                    a.push(c.clone());
                                }
                            }
                            c
                        }
                    };
                    self.promise_resolved(c)
                }
                "has" => {
                    let n = self.to_str(&a0)?;
                    let h = named(self, &n).is_some();
                    self.promise_resolved(V::Bool(h))
                }
                "delete" => {
                    let n = self.to_str(&a0)?;
                    let mut found = false;
                    if let V::Obj(o) = &store {
                        if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                            let before = a.len();
                            a.retain(|c| !matches!(c.own("%name"), Some(V::Str(s)) if *s == *n));
                            found = a.len() != before;
                        }
                    }
                    self.promise_resolved(V::Bool(found))
                }
                "keys" => {
                    let names: Vec<V> = store
                        .array_items()
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|c| c.own("%name"))
                        .collect();
                    self.promise_resolved(V::array(names))
                }
                "match" => {
                    let mut hit = V::Undef;
                    for c in store.array_items().unwrap_or_default() {
                        if let Some(r) = self.cache_lookup(&c, &a0)? {
                            hit = r;
                            break;
                        }
                    }
                    self.promise_resolved(hit)
                }
                _ => return Ok(None),
            }));
        }
        if this.own("%cache").is_none() {
            return Ok(None);
        }
        let entries = this.own("%entries").unwrap_or(V::Undef);
        Ok(Some(match name {
            "put" => {
                let url = self.request_url(&a0)?;
                let res = arg(args, 1);
                if let V::Obj(o) = &entries {
                    if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                        a.retain(|e| !matches!(e.array_items().and_then(|v| v.into_iter().next()), Some(V::Str(u)) if *u == *url));
                        a.push(V::array(vec![V::str(&url), res]));
                    }
                }
                self.promise_resolved(V::Undef)
            }
            "match" => {
                let r = self.cache_lookup(this, &a0)?.unwrap_or(V::Undef);
                self.promise_resolved(r)
            }
            "matchAll" => {
                let r = self.cache_lookup(this, &a0)?;
                self.promise_resolved(V::array(r.into_iter().collect()))
            }
            "delete" => {
                let url = self.request_url(&a0)?;
                let mut found = false;
                if let V::Obj(o) = &entries {
                    if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                        let before = a.len();
                        a.retain(|e| !matches!(e.array_items().and_then(|v| v.into_iter().next()), Some(V::Str(u)) if *u == *url));
                        found = a.len() != before;
                    }
                }
                self.promise_resolved(V::Bool(found))
            }
            "keys" => {
                let mut reqs = Vec::new();
                for e in entries.array_items().unwrap_or_default() {
                    if let Some(u) = e.array_items().and_then(|v| v.into_iter().next()) {
                        reqs.push(self.construct_request(&[u])?);
                    }
                }
                self.promise_resolved(V::array(reqs))
            }
            _ => return Ok(None),
        }))
    }

    /// The stored response for `req`, as a fresh `Response` so each match can be read once.
    fn cache_lookup(&mut self, cache: &V, req: &V) -> R<Option<V>> {
        let url = self.request_url(req)?;
        let entries = cache.own("%entries").unwrap_or(V::Undef);
        for e in entries.array_items().unwrap_or_default() {
            let Some(items) = e.array_items() else {
                continue;
            };
            if matches!(items.first(), Some(V::Str(u)) if **u == *url) {
                let res = items.get(1).cloned().unwrap_or(V::Undef);
                let body = res.own("%body").unwrap_or_else(|| V::str(""));
                let status = res.own("status").unwrap_or(V::Num(200.0));
                let init = V::object(vec![("status", status)]);
                return Ok(Some(self.construct_response(&[body, init])?));
            }
        }
        Ok(None)
    }

    /// `navigator.permissions.query({name})`: the state the browser context gives the page's origin.
    /// The emulated `navigator.language` (`Emulation.setLocaleOverride`), else `en-US`.
    pub(super) fn page_locale(&self) -> String {
        self.engine
            .page_env(self.env.page)
            .and_then(|e| e.locale)
            .unwrap_or_else(|| "en-US".to_string())
    }

    /// `navigator.geolocation`: the emulated position when the permission is granted, else
    /// the error callback (`PERMISSION_DENIED`, or `POSITION_UNAVAILABLE` with no override).
    /// Callbacks run as a task, never synchronously.
    pub(super) fn geolocation_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        match name {
            "getCurrentPosition" | "watchPosition" => {
                let env = self.engine.page_env(self.env.page);
                let (allowed, position) =
                    env.map_or((false, None), |e| (e.geolocation_allowed, e.geolocation));
                let (cb, payload) = match (allowed, position) {
                    (true, Some((lat, lon, acc))) => {
                        let coords = V::object(vec![
                            ("latitude", V::Num(lat)),
                            ("longitude", V::Num(lon)),
                            ("accuracy", V::Num(acc)),
                            ("altitude", V::Null),
                            ("altitudeAccuracy", V::Null),
                            ("heading", V::Null),
                            ("speed", V::Null),
                        ]);
                        (
                            arg(args, 0),
                            V::object(vec![
                                ("coords", coords),
                                ("timestamp", V::Num(self.w().now())),
                            ]),
                        )
                    }
                    (allowed, _) => {
                        let (code, msg) = if allowed {
                            (2.0, "Position unavailable")
                        } else {
                            (1.0, "User denied Geolocation")
                        };
                        (
                            arg(args, 1),
                            V::object(vec![
                                ("code", V::Num(code)),
                                ("message", V::str(msg)),
                                ("PERMISSION_DENIED", V::Num(1.0)),
                                ("POSITION_UNAVAILABLE", V::Num(2.0)),
                                ("TIMEOUT", V::Num(3.0)),
                            ]),
                        )
                    }
                };
                let id = if matches!(cb, V::Undef | V::Null) {
                    0.0
                } else {
                    self.add_timer(cb, 0.0, vec![payload], false)
                };
                Ok(Some(V::Num(if name == "watchPosition" {
                    id.max(1.0)
                } else {
                    0.0
                })))
            }
            "clearWatch" => Ok(Some(V::Undef)),
            _ => Ok(None),
        }
    }

    pub(super) fn permissions_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        if name != "query" {
            return Ok(None);
        }
        let d = arg(args, 0);
        let Some(V::Str(permission)) = d.own("name") else {
            return self
                .type_error(
                    "Failed to execute 'query' on 'Permissions': Required member is undefined.",
                )
                .map(Some);
        };
        let state = self.engine.page_permission(self.env.page, &permission);
        let status = V::object(vec![
            ("name", V::Str(permission)),
            ("state", V::str(state)),
            ("onchange", V::Null),
        ]);
        Ok(Some(self.promise_resolved(status)))
    }

    pub(super) fn clipboard_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "writeText" => {
                let s = self.to_str(&arg(args, 0))?;
                this.set_own("%text", V::str(&s));
                self.promise_resolved(V::Undef)
            }
            "readText" => {
                let t = this.own("%text").unwrap_or_else(|| V::str(""));
                self.promise_resolved(t)
            }
            "read" => self.promise_resolved(V::array(vec![])),
            "write" => self.promise_resolved(V::Undef),
            "addEventListener" | "removeEventListener" => V::Undef,
            _ => return Ok(None),
        }))
    }

    // ───────────── constructable stylesheets ─────────────

    pub(super) fn construct_stylesheet(&mut self, args: &[V]) -> R {
        let s = V::object(vec![
            ("%sheet", V::Bool(true)),
            ("%css", V::str("")),
            ("disabled", V::Bool(false)),
            ("type", V::str("text/css")),
        ]);
        s.set_own("cssRules", V::array(vec![]));
        if let Some(init) = args.first().and_then(|o| o.own("media")) {
            s.set_own("media", init);
        }
        Ok(s)
    }

    fn sheet_set_css(&mut self, sheet: &V, css: String) {
        let rules = split_rules(&css);
        let rule_objs: Vec<V> = rules.iter().map(|r| css_rule_object(r)).collect();
        sheet.set_own("rules", V::array(rule_objs.clone()));
        sheet.set_own("cssRules", V::array(rule_objs));
        sheet.set_own("%css", V::str(&css));
        if let Some(V::Num(el)) = sheet.own("%style_el") {
            let text = match sheet.own("%scope") {
                Some(V::Num(h)) => scope_host(&css, h as usize),
                _ => css,
            };
            let _ = self.element_set(el as usize, "textContent", V::str(&text));
        }
    }

    /// `document.styleSheets`: one sheet per `<style>` element and per loaded
    /// `<link rel="stylesheet">`, in document order, parsed from their current text.
    pub(super) fn document_style_sheets(&mut self) -> V {
        let styles: Vec<(usize, String, bool, bool)> = self
            .with_doc(|d| {
                let mut out = Vec::new();
                if let Some(root) = d.document_element {
                    if let Some(e) = d.elements.get(root) {
                        push_style_sheet(d, root, e, &mut out);
                    }
                    d.walk_children(root, &mut |idx, e| push_style_sheet(d, idx, e, &mut out));
                }
                out
            })
            .unwrap_or_default();
        let sheets: Vec<V> = styles
            .into_iter()
            .map(|(idx, css, is_style, disabled)| {
                let s = V::object(vec![
                    ("%sheet", V::Bool(true)),
                    ("disabled", V::Bool(disabled)),
                    ("type", V::str("text/css")),
                    ("ownerNode", V::host(Host::Element(idx))),
                ]);
                self.sheet_set_css(&s, css);
                // Only a `<style>` element's textContent is the sheet's CSS; a link's is not.
                if is_style {
                    s.set_own("%style_el", V::Num(idx as f64));
                }
                s
            })
            .collect();
        V::array(sheets)
    }

    pub(super) fn sheet_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let css = match this.own("%css") {
            Some(V::Str(s)) => s.to_string(),
            _ => String::new(),
        };
        Ok(Some(match name {
            "replaceSync" => {
                let t = self.to_str(&arg(args, 0))?;
                self.sheet_set_css(this, t);
                V::Undef
            }
            "replace" => {
                let t = self.to_str(&arg(args, 0))?;
                self.sheet_set_css(this, t);
                self.promise_resolved(this.clone())
            }
            "insertRule" => {
                let r = self.to_str(&arg(args, 0))?;
                let idx = match arg(args, 1) {
                    V::Num(n) => n as usize,
                    _ => 0,
                };
                let mut rules = split_rules(&css);
                rules.insert(idx.min(rules.len()), r);
                self.sheet_set_css(this, rules.join("\n"));
                V::Num(idx as f64)
            }
            "deleteRule" => {
                let idx = self.to_num(&arg(args, 0))? as usize;
                let mut rules = split_rules(&css);
                if idx < rules.len() {
                    rules.remove(idx);
                }
                self.sheet_set_css(this, rules.join("\n"));
                V::Undef
            }
            _ => return Ok(None),
        }))
    }

    /// `document.adoptedStyleSheets = [...]`: each sheet is mirrored by a `<style>` in the head so the cascade sees it.
    pub(super) fn set_adopted_sheets(&mut self, owner: &Tgt, v: V) -> R<()> {
        let list = self.iterate(&v)?;
        let key = "%adopted_els";
        if let Some(old) = self.get_expando(owner, key) {
            for el in old.array_items().unwrap_or_default() {
                self.dom_remove_self(&el);
            }
        }
        // a shadow root's sheets live in the document head: the cascade only reads the document tree
        let host = self
            .with_doc(|d| {
                d.get_elements_by_tag_name("head")
                    .first()
                    .copied()
                    .or(d.document_element)
            })
            .flatten();
        let mut made = Vec::new();
        // for a shadow root, `:host` rules are retargeted at the host element
        let shadow_host = match owner {
            Tgt::Element(fi) => match self
                .get_expando(&Tgt::Element(*fi), "host")
                .and_then(|h| h.host_kind())
            {
                Some(Host::Element(h)) => Some(h),
                _ => None,
            },
            _ => None,
        };
        for sheet in &list {
            let mut css = match sheet.own("%css") {
                Some(V::Str(s)) => s.to_string(),
                _ => continue,
            };
            if let Some(h) = shadow_host {
                self.set_attr(h, "data-wf-sh", Some(h.to_string()));
                sheet.set_own("%scope", V::Num(h as f64));
                css = scope_host(&css, h);
            }
            let style = self.create_element_node("style");
            if let (Some(Host::Element(si)), Some(h)) = (style.host_kind(), host) {
                let _ = self.element_set(si, "textContent", V::str(&css));
                self.dom_insert(h, &style, None)?;
                sheet.set_own("%style_el", V::Num(si as f64));
            }
            made.push(style);
        }
        self.set_expando(owner.clone(), key, V::array(made));
        self.set_expando(owner.clone(), "adoptedStyleSheets", V::array(list));
        Ok(())
    }

    // ───────────── console ─────────────

    /// `console.<name>(...args)`: queued for `Runtime.consoleAPICalled` with the type Chromium reports.
    pub(super) fn console_call(&mut self, name: &str, args: &[V]) -> R<()> {
        let text = |me: &mut Self, v: Option<&V>| -> R<String> {
            Ok(match v {
                Some(v) => me.to_str(v)?,
                None => "default".into(),
            })
        };
        let (ty, out): (&str, Vec<V>) = match name {
            "log" => ("log", args.to_vec()),
            "debug" => ("debug", args.to_vec()),
            "info" => ("info", args.to_vec()),
            "error" => ("error", args.to_vec()),
            "warn" => ("warning", args.to_vec()),
            "dir" => ("dir", args.to_vec()),
            "dirxml" => ("dirxml", args.to_vec()),
            "table" => ("table", args.to_vec()),
            "trace" => ("trace", args.to_vec()),
            "clear" => ("clear", vec![V::str("console.clear()")]),
            "group" => (
                "startGroup",
                if args.is_empty() {
                    vec![V::str("console.group")]
                } else {
                    args.to_vec()
                },
            ),
            "groupCollapsed" => (
                "startGroupCollapsed",
                if args.is_empty() {
                    vec![V::str("console.groupCollapsed")]
                } else {
                    args.to_vec()
                },
            ),
            "groupEnd" => ("endGroup", vec![]),
            "assert" => {
                if args.first().is_some_and(V::truthy) {
                    return Ok(());
                }
                let mut v = vec![V::str("Assertion failed")];
                if args.len() > 1 {
                    v[0] = V::str("Assertion failed:");
                    v.extend_from_slice(&args[1..]);
                }
                ("assert", v)
            }
            "count" | "countReset" => {
                let label = text(self, args.first())?;
                let key = format!("%count:{label}");
                let n = match self.get_expando(&Tgt::Window, &key) {
                    Some(V::Num(n)) if name == "count" => n + 1.0,
                    _ if name == "count" => 1.0,
                    _ => 0.0,
                };
                self.set_expando(Tgt::Window, &key, V::Num(n));
                if name == "countReset" {
                    return Ok(());
                }
                ("count", vec![V::str(&format!("{label}: {n}"))])
            }
            "profile" | "profileEnd" => {
                let title = match args.first() {
                    Some(v) => text(self, Some(v))?,
                    None => String::new(),
                };
                self.console_profile(name == "profile", &title);
                return Ok(());
            }
            "time" => {
                let label = text(self, args.first())?;
                let now = self.wall_ms();
                self.set_expando(Tgt::Window, &format!("%time:{label}"), V::Num(now));
                return Ok(());
            }
            "timeEnd" | "timeLog" => {
                let label = text(self, args.first())?;
                let key = format!("%time:{label}");
                let Some(V::Num(start)) = self.get_expando(&Tgt::Window, &key) else {
                    return Ok(());
                };
                let ms = self.wall_ms() - start;
                if name == "timeEnd" {
                    self.set_expando(Tgt::Window, &key, V::Undef);
                }
                ("timeEnd", vec![V::str(&format!("{label}: {ms:.3} ms"))])
            }
            _ => return Ok(()),
        };
        let js: Vec<super::Js> = out.iter().map(super::detach_lossy).collect();
        self.w().console_calls.push((ty.to_string(), js));
        Ok(())
    }

    // ───────────── dialog ─────────────

    pub(super) fn dialog_method(&mut self, i: usize, name: &str, args: &[V]) -> R<Option<V>> {
        if !self
            .with_doc(|d| {
                d.elements
                    .get(i)
                    .is_some_and(|e| e.tag_name.eq_ignore_ascii_case("dialog"))
            })
            .unwrap_or(false)
        {
            return Ok(None);
        }
        Ok(Some(match name {
            "show" | "showModal" => {
                if self.attr(i, "open").is_some() {
                    if name == "showModal" {
                        return throw(self, "InvalidStateError", "The element already has an 'open' attribute, and therefore cannot be opened modally.").map(Some);
                    }
                } else {
                    self.set_attr(i, "open", Some(String::new()));
                }
                V::Undef
            }
            "close" | "requestClose" => {
                if self.attr(i, "open").is_some() {
                    if let Some(v) = args.first().filter(|v| !matches!(v, V::Undef)) {
                        let s = self.to_str(v)?;
                        self.set_expando(Tgt::Element(i), "returnValue", V::str(&s));
                    }
                    self.set_attr(i, "open", None);
                    let ev = self.make_event("close", false, false, vec![]);
                    self.dispatch_event_world(Tgt::Element(i), &ev)?;
                }
                V::Undef
            }
            _ => return Ok(None),
        }))
    }

    // ───────────── Intl.DurationFormat ─────────────

    pub(super) fn duration_format(&mut self, opts: &V, args: &[V]) -> R<String> {
        let d = arg(args, 0);
        let style = match opts.own("style") {
            Some(V::Str(s)) => s.to_string(),
            _ => "short".into(),
        };
        const UNITS: [(&str, &str, &str, &str); 10] = [
            ("years", "year", "yr", "y"),
            ("months", "month", "mth", "m"),
            ("weeks", "week", "wk", "w"),
            ("days", "day", "day", "d"),
            ("hours", "hour", "hr", "h"),
            ("minutes", "minute", "min", "m"),
            ("seconds", "second", "sec", "s"),
            ("milliseconds", "millisecond", "ms", "ms"),
            ("microseconds", "microsecond", "μs", "μs"),
            ("nanoseconds", "nanosecond", "ns", "ns"),
        ];
        let mut vals = Vec::new();
        for (k, ..) in UNITS {
            vals.push(match d.own(k) {
                Some(v) => self.to_num(&v)?,
                None => 0.0,
            });
        }
        if style == "digital" {
            let (h, m, s) = (vals[4], vals[5], vals[6]);
            return Ok(format!("{}:{:02}:{:02}", h as i64, m as i64, s as i64));
        }
        let mut parts = Vec::new();
        for (idx, (_, long, short, narrow)) in UNITS.iter().enumerate() {
            let n = vals[idx];
            if n == 0.0 {
                continue;
            }
            let num = super::globals::format_number_en(n, 0, 3, true, "decimal", "", false);
            parts.push(match style.as_str() {
                "long" => format!("{num} {long}{}", if n == 1.0 { "" } else { "s" }),
                "narrow" => format!("{num}{narrow}"),
                _ => format!(
                    "{num} {short}{}",
                    if n == 1.0 || matches!(*short, "min" | "ms" | "μs" | "ns" | "sec" | "hr") {
                        ""
                    } else {
                        "s"
                    }
                ),
            });
        }
        Ok(parts.join(if style == "narrow" { " " } else { ", " }))
    }

    // ───────────── computedStyleMap, view transitions, animations ─────────────

    pub(super) fn computed_style_map(&mut self, i: usize) -> V {
        V::object(vec![("%csm", V::Num(i as f64))])
    }

    pub(super) fn csm_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let Some(V::Num(i)) = this.own("%csm") else {
            return Ok(None);
        };
        let a0 = arg(args, 0);
        let style = {
            let w = V::host(Host::Window);
            self.call_method(
                &w,
                "getComputedStyle",
                vec![V::host(Host::Element(i as usize))],
            )?
        };
        Ok(Some(match name {
            "get" | "getAll" => {
                let p = self.to_str(&a0)?;
                let raw = self.call_method(&style, "getPropertyValue", vec![V::str(&p)])?;
                let s = self.to_str(&raw)?;
                let v = css_value(&s);
                if name == "getAll" {
                    V::array(vec![v])
                } else {
                    v
                }
            }
            "has" => {
                let p = self.to_str(&a0)?;
                let raw = self.call_method(&style, "getPropertyValue", vec![V::str(&p)])?;
                V::Bool(!self.to_str(&raw)?.is_empty())
            }
            _ => return Ok(None),
        }))
    }

    pub(super) fn start_view_transition(&mut self, args: &[V]) -> R<V> {
        let cb = args.first().cloned().unwrap_or(V::Undef);
        let mut done = V::Undef;
        if cb.is_function() {
            done = self.call(&cb, V::Undef, vec![])?;
        }
        let done_p = if matches!(&done, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Promise(..)))
        {
            done
        } else {
            self.promise_resolved(V::Undef)
        };
        let ready = self.promise_resolved(V::Undef);
        let finished = self.promise_resolved(V::Undef);
        Ok(V::object(vec![
            ("ready", ready),
            ("finished", finished),
            ("updateCallbackDone", done_p),
            ("%vt", V::Bool(true)),
        ]))
    }

    pub(super) fn element_animate(&mut self, el: usize, args: &[V]) -> V {
        let opts = arg(args, 1);
        let id = opts.own("id").unwrap_or_else(|| V::str(""));
        let a = V::object(vec![
            ("%anim", V::Bool(true)),
            ("id", id),
            ("playState", V::str("running")),
            ("currentTime", V::Num(0.0)),
            ("pending", V::Bool(false)),
            (
                "effect",
                V::object(vec![("target", V::host(Host::Element(el)))]),
            ),
            ("onfinish", V::Null),
            ("oncancel", V::Null),
        ]);
        let fin = self.promise_resolved(a.clone());
        let list = self.window_singleton("%anims", || V::array(vec![]));
        if let V::Obj(o) = &list {
            if let Kind::Array(v) = &mut *o.kind.borrow_mut() {
                v.push(a.clone());
            }
        }
        a.set_own("finished", fin.clone());
        a.set_own("ready", fin);
        a
    }

    pub(super) fn element_animations(&mut self, el: usize) -> V {
        let list = self.window_singleton("%anims", || V::array(vec![]));
        let mine: Vec<V> = list
            .array_items()
            .unwrap_or_default()
            .into_iter()
            .filter(|a| {
                matches!(a.own("playState"), Some(V::Str(s)) if matches!(&*s, "running" | "paused"))
                    && matches!(a.own("effect").and_then(|e| e.own("target")).and_then(|t| t.host_kind()), Some(Host::Element(x)) if x == el)
            })
            .collect();
        V::array(mine)
    }

    pub(super) fn anim_method(&mut self, this: &V, name: &str, _args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "play" | "reverse" => {
                this.set_own("playState", V::str("running"));
                V::Undef
            }
            "pause" => {
                this.set_own("playState", V::str("paused"));
                V::Undef
            }
            "finish" => {
                this.set_own("playState", V::str("finished"));
                V::Undef
            }
            "cancel" => {
                this.set_own("playState", V::str("idle"));
                V::Undef
            }
            "updatePlaybackRate"
            | "commitStyles"
            | "persist"
            | "addEventListener"
            | "removeEventListener" => V::Undef,
            _ => return Ok(None),
        }))
    }
}

/// A `CSSStyleRule`: `selectorText`, `cssText` and a `style` declaration block (`@` rules carry text only).
fn css_rule_object(rule: &str) -> V {
    let (head, body) = rule.split_once('{').unwrap_or((rule, ""));
    let head = head.trim();
    let body = body.trim_end().trim_end_matches('}');
    let o = V::object(vec![
        ("cssText", V::str(rule)),
        (
            "type",
            V::Num(if head.starts_with('@') { 4.0 } else { 1.0 }),
        ),
    ]);
    if head.starts_with('@') {
        o.set_own(
            "conditionText",
            V::str(
                head.trim_start_matches(|c: char| c == '@' || c.is_ascii_alphabetic())
                    .trim(),
            ),
        );
        return o;
    }
    o.set_own("selectorText", V::str(head));
    let style = V::object(vec![("cssText", V::str(body.trim()))]);
    for decl in body.split(';') {
        let Some((k, v)) = decl.split_once(':') else {
            continue;
        };
        let (k, mut v) = (
            k.trim().to_ascii_lowercase(),
            v.trim().trim_end_matches("!important").trim().to_string(),
        );
        if let Some(c) = crate::css::color::parse_css_color(&v) {
            v = crate::css::color::serialize_color(c);
        }
        let camel: String = k
            .split('-')
            .enumerate()
            .map(|(i, p)| match p.chars().next() {
                Some(c) if i > 0 => c.to_ascii_uppercase().to_string() + &p[c.len_utf8()..],
                _ => p.to_string(),
            })
            .collect();
        style.set_own(&camel, V::str(&v));
        style.set_own(&k, V::str(&v));
    }
    o.set_own("style", style);
    o
}

/// `"21px"` → a `CSSUnitValue`-like object with `value`, `unit` and `toString()`.
fn css_value(s: &str) -> V {
    let t = s.trim();
    let split = t
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    let o = V::object(vec![("%cssval", V::str(t))]);
    match num.parse::<f64>() {
        Ok(n) if !num.is_empty() => {
            o.set_own("value", V::Num(n));
            o.set_own(
                "unit",
                V::str(if unit.is_empty() { "number" } else { unit }),
            );
        }
        _ => o.set_own("value", V::str(t)),
    }
    o
}

/// Top-level rules of a stylesheet text, each as written.
fn split_rules(css: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    for (i, c) in css.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let r = css[start..=i].trim();
                    if !r.is_empty() {
                        out.push(r.to_string());
                    }
                    start = i + 1;
                }
            }
            _ => {}
        }
    }
    out
}

/// Rewrite `:host` and `:host(<compound>)` to select the shadow host element `h`.
fn scope_host(css: &str, h: usize) -> String {
    let anchor = format!("[data-wf-sh=\"{h}\"]");
    let mut out = String::new();
    let mut rest = css;
    while let Some(p) = rest.find(":host") {
        out.push_str(&rest[..p]);
        rest = &rest[p + 5..];
        out.push_str(&anchor);
        if let Some(r) = rest.strip_prefix('(') {
            let mut depth = 1;
            let mut end = r.len();
            for (i, c) in r.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            out.push_str(&r[..end]);
            rest = r.get(end + 1..).unwrap_or("");
        }
    }
    out.push_str(rest);
    out
}

impl Interp<'_> {
    // ───────────── files: DataTransfer, FileReader, input.files ─────────────

    pub(super) fn construct_data_transfer(&mut self) -> V {
        let files = V::array(vec![]);
        let items = V::object(vec![("%dtitems", files.clone())]);
        V::object(vec![
            ("%dt", V::Bool(true)),
            ("files", files),
            ("items", items),
            ("dropEffect", V::str("none")),
            ("effectAllowed", V::str("all")),
            ("types", V::array(vec![])),
        ])
    }

    pub(super) fn data_transfer_method(
        &mut self,
        this: &V,
        name: &str,
        args: &[V],
    ) -> R<Option<V>> {
        if let Some(files) = this.own("%dtitems") {
            return Ok(Some(match name {
                "add" => {
                    let f = arg(args, 0);
                    if f.own("%blob").is_some() {
                        if let V::Obj(o) = &files {
                            if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                                a.push(f.clone());
                            }
                        }
                    }
                    f
                }
                "clear" => {
                    if let V::Obj(o) = &files {
                        if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                            a.clear();
                        }
                    }
                    V::Undef
                }
                _ => return Ok(None),
            }));
        }
        Ok(Some(match name {
            "setData" | "clearData" | "setDragImage" => V::Undef,
            "getData" => V::str(""),
            _ => return Ok(None),
        }))
    }

    pub(super) fn construct_file_reader(&mut self) -> V {
        V::object(vec![
            ("%fr", V::Bool(true)),
            ("readyState", V::Num(0.0)),
            ("result", V::Null),
            ("error", V::Null),
            ("onload", V::Null),
            ("onloadend", V::Null),
            ("onerror", V::Null),
            ("onprogress", V::Null),
        ])
    }

    pub(super) fn file_reader_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        match name {
            "readAsText" | "readAsDataURL" | "readAsArrayBuffer" | "readAsBinaryString" => {
                let blob = arg(args, 0);
                let bytes = super::webobjs::blob_bytes(&blob);
                let result = match name {
                    "readAsText" => V::str(&String::from_utf8_lossy(&bytes)),
                    "readAsBinaryString" => {
                        V::str(&bytes.iter().map(|b| *b as char).collect::<String>())
                    }
                    "readAsDataURL" => {
                        let ty = match blob.own("type") {
                            Some(V::Str(t)) if !t.is_empty() => t.to_string(),
                            _ => "application/octet-stream".into(),
                        };
                        let b64 = super::globals::base64_encode(&bytes);
                        V::str(&format!("data:{ty};base64,{b64}"))
                    }
                    _ => {
                        let b = self.buffer_from_bytes(bytes.clone());
                        b.set_own("byteLength", V::Num(bytes.len() as f64));
                        b
                    }
                };
                this.set_own("readyState", V::Num(2.0));
                this.set_own("result", result);
                let cb = V::Obj(Obj::new(Kind::Bound(
                    this.clone(),
                    std::rc::Rc::from("%finish"),
                )));
                self.add_timer(cb, 0.0, vec![], false);
                Ok(Some(V::Undef))
            }
            "%finish" => {
                for ty in ["load", "loadend"] {
                    let ev = V::object(vec![("type", V::str(ty)), ("target", this.clone())]);
                    let mut fs: Vec<V> = Vec::new();
                    if let Some(h) = this.own(&format!("on{ty}")).filter(V::is_function) {
                        fs.push(h);
                    }
                    for l in this
                        .own("%ls")
                        .and_then(|a| a.array_items())
                        .unwrap_or_default()
                    {
                        let it = l.array_items().unwrap_or_default();
                        if matches!(it.first(), Some(V::Str(t)) if &**t == ty) {
                            if let Some(f) = it.get(1) {
                                fs.push(f.clone());
                            }
                        }
                    }
                    for f in fs {
                        if let Err(Ctl::Throw(e)) = self.call(&f, this.clone(), vec![ev.clone()]) {
                            self.report_uncaught(&e);
                        }
                    }
                }
                Ok(Some(V::Undef))
            }
            "addEventListener" => {
                let mut ls = this
                    .own("%ls")
                    .and_then(|a| a.array_items())
                    .unwrap_or_default();
                ls.push(V::array(vec![arg(args, 0), arg(args, 1)]));
                this.set_own("%ls", V::array(ls));
                Ok(Some(V::Undef))
            }
            "abort" | "removeEventListener" => Ok(Some(V::Undef)),
            _ => Ok(None),
        }
    }

    /// `injected.setInputFiles(node, payloads)`: each payload is `{name, mimeType, buffer (base64)}` or a path.
    pub(super) fn set_input_files_from_payloads(&mut self, el: usize, payloads: &V) -> R<()> {
        let mut files = Vec::new();
        for p in self.iterate(payloads)? {
            let (name, mime, bytes, modified) = match &p {
                V::Str(path) => {
                    let data = std::fs::read(&**path).map_err(|e| {
                        Ctl::Throw(self.make_error("Error", &format!("cannot read {path}: {e}")))
                    })?;
                    let name = std::path::Path::new(&**path)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    (name, String::new(), data, self.wall_ms())
                }
                _ => {
                    let name = match p.own("name") {
                        Some(n) => self.to_str(&n)?,
                        None => String::new(),
                    };
                    let mime = match p.own("mimeType") {
                        Some(n) => self.to_str(&n)?,
                        None => String::new(),
                    };
                    let b64 = match p.own("buffer") {
                        Some(n) => self.to_str(&n)?,
                        None => String::new(),
                    };
                    let modified = match p.own("lastModifiedMs") {
                        Some(V::Num(n)) => n,
                        _ => self.wall_ms(),
                    };
                    (
                        name,
                        mime,
                        super::globals::base64_decode(&b64).unwrap_or_default(),
                        modified,
                    )
                }
            };
            let part = self.bytes_array(&bytes);
            let opts = V::object(vec![
                ("type", V::str(&mime)),
                ("lastModified", V::Num(modified)),
            ]);
            files.push(self.construct_blob("File", &[V::array(vec![part]), V::str(&name), opts])?);
        }
        self.set_expando(Tgt::Element(el), "%files", V::array(files));
        for ty in ["input", "change"] {
            let ev = self.make_event(ty, true, false, vec![]);
            ev.set_own("isTrusted", V::Bool(true));
            self.dispatch_event_world(Tgt::Element(el), &ev)?;
        }
        Ok(())
    }
}
