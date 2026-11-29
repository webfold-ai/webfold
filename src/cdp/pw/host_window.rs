//! `document` and `window` reads: the properties a page script reaches through `document.x` and `window.x` (the element
//! reads are in `host.rs`).

use super::eval::*;
use super::host::*;
use super::value::*;
use std::rc::Rc;

impl Interp<'_> {
    pub(super) fn document_get(&mut self, this: &V, key: &str) -> R {
        let root = self.with_doc(|d| d.document_element).flatten();
        let first_tag = |me: &Self, tag: &str| -> V {
            me.with_doc(|d| d.get_elements_by_tag_name(tag).first().copied())
                .flatten()
                .map_or(V::Null, |i| V::host(Host::Element(i)))
        };
        Ok(match key {
            "nodeType" => V::Num(9.0),
            "nodeName" => V::str("#document"),
            "parentNode" | "parentElement" | "previousSibling" | "nextSibling" => V::Null,
            "styleSheets" => self.document_style_sheets(),
            "implementation" => V::object(vec![("%impl", V::Bool(true))]),
            "adoptedStyleSheets" => self
                .get_expando(&super::world::Tgt::Document, key)
                .unwrap_or_else(|| V::array(vec![])),
            "documentElement" => root.map_or(V::Null, |i| self.elem(i)),
            "body" => first_tag(self, "body"),
            "head" => first_tag(self, "head"),
            "title" => {
                let t = self.with_doc(|d| {
                    d.get_elements_by_tag_name("title")
                        .first()
                        .map(|&i| text_content(d, i))
                        .unwrap_or_else(|| d.title.clone())
                });
                V::str(
                    t.unwrap_or_default()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .as_str(),
                )
            }
            "readyState" => V::str(if self.engine.page_loading(self.env.page) {
                "loading"
            } else {
                "complete"
            }),
            "cookie" => match self.engine.evaluate_once(self.env.page, "document.cookie") {
                Ok(crate::substrate::Value::Str(c)) => V::str(&c),
                _ => V::str(""),
            },
            "URL" | "documentURI" | "baseURI" => V::str(&self.env.url),
            "location" => V::host(Host::Location),
            "defaultView" => V::host(Host::Window),
            "ownerDocument" => V::Null,
            "characterSet" | "charset" => V::str(
                &self
                    .with_doc(|d| d.character_set.clone())
                    .unwrap_or_else(|| "UTF-8".to_string()),
            ),
            "forms" => self.collection(
                self.with_doc(|d| d.get_elements_by_tag_name("form"))
                    .unwrap_or_default(),
            ),
            "images" => self.collection(
                self.with_doc(|d| d.get_elements_by_tag_name("img"))
                    .unwrap_or_default(),
            ),
            "scripts" => self.collection(
                self.with_doc(|d| d.get_elements_by_tag_name("script"))
                    .unwrap_or_default(),
            ),
            "links" | "anchors" => {
                let want_name = key == "anchors";
                self.collection(
                    self.with_doc(|d| {
                        let mut out = Vec::new();
                        for a in d
                            .get_elements_by_tag_name("a")
                            .into_iter()
                            .chain(d.get_elements_by_tag_name("area"))
                        {
                            let el = &d.elements[a];
                            let ok = if want_name {
                                el.attr("name").is_some()
                            } else {
                                el.attr("href").is_some()
                            };
                            if ok {
                                out.push(a);
                            }
                        }
                        // arena indices follow the document order
                        out.sort_unstable();
                        out
                    })
                    .unwrap_or_default(),
                )
            }
            "contentType" => V::str("text/html"),
            "compatMode" => V::str("CSS1Compat"),
            "hidden" => V::Bool(false),
            "visibilityState" => V::str("visible"),
            "isConnected" => V::Bool(true),
            "activeElement" => {
                let f = self.engine.focused_element(self.env.page);
                match f {
                    Some(i) => self.elem(i),
                    None => first_tag(self, "body"),
                }
            }
            "currentScript" => match self.w().script_stack.last().copied().flatten() {
                Some(e) => self.elem(e),
                None => V::Null,
            },
            "doctype" => self.doctype_node(),
            "childNodes" => {
                let mut v = Vec::new();
                if !matches!(self.doctype_node(), V::Null) {
                    v.push(self.doctype_node());
                }
                if let Some(r) = root {
                    v.push(self.elem(r));
                }
                V::array(v)
            }
            // `document.fonts`: a FontFaceSet with nothing loading: `ready` is settled, `check` is true, `load` finds no
            // faces, and it is an event target (the listeners never fire)
            "fonts" => match self.get_expando(&super::world::Tgt::Window, "%fonts") {
                Some(v) => v,
                None => {
                    let make = self.eval_source(
                        "() => ({ status: 'loaded', ready: Promise.resolve(), size: 0, onloading: null, \
                         onloadingdone: null, onloadingerror: null, add() {}, delete() { return false; }, clear() {}, \
                         check() { return true; }, load() { return Promise.resolve([]); }, forEach() {}, \
                         addEventListener() {}, removeEventListener() {}, dispatchEvent() { return true; } })",
                    )?;
                    let v = self.call(&make, V::Undef, vec![])?;
                    self.set_expando(super::world::Tgt::Window, "%fonts", v.clone());
                    v
                }
            },
            "scrollingElement" => root.map_or(V::Null, |i| self.elem(i)),
            "nodeValue" => V::Null,
            _ => method_or_undefined(this, key, DOCUMENT_METHODS),
        })
    }

    pub(super) fn doctype_node(&self) -> V {
        if self.with_doc(|d| d.has_doctype).unwrap_or(false) {
            V::object(vec![
                ("nodeType", V::Num(10.0)),
                ("name", V::str("html")),
                ("nodeName", V::str("html")),
            ])
        } else {
            V::Null
        }
    }

    pub(super) fn window_get(&mut self, this: &V, key: &str) -> R {
        let (vw, vh) = self.env.viewport;
        Ok(match key {
            "innerWidth" | "outerWidth" => V::Num(vw as f64),
            "innerHeight" | "outerHeight" => V::Num(vh as f64),
            "devicePixelRatio" => V::Num(self.env.device_scale_factor),
            "scrollX" | "pageXOffset" => V::Num(self.env.scroll.0 as f64),
            "scrollY" | "pageYOffset" => V::Num(self.env.scroll.1 as f64),
            "document" => V::host(Host::Document),
            "location" => V::host(Host::Location),
            "localStorage" => V::host(Host::Storage(true)),
            "sessionStorage" => V::host(Host::Storage(false)),
            "window" | "self" | "globalThis" => V::host(Host::Window),
            "isSecureContext" => V::Bool(self.env.url.starts_with("https://")),
            "userAgent" => V::str(&self.env.user_agent),
            "clipboard" => self.clipboard_object(),
            "serviceWorker" => self.sw_container(),
            "clients" => self.sw_clients(),
            "permissions" => {
                self.window_singleton("%permissions", || V::object(vec![("%perm", V::Bool(true))]))
            }
            "language" => V::str(&self.page_locale()),
            "languages" => {
                let l = self.page_locale();
                let base = l.split('-').next().unwrap_or("en").to_string();
                V::array(if base == l {
                    vec![V::str(&l)]
                } else {
                    vec![V::str(&l), V::str(&base)]
                })
            }
            "geolocation" => {
                self.window_singleton("%geolocation", || V::object(vec![("%geo", V::Bool(true))]))
            }
            "platform" => V::str("Linux x86_64"),
            "vendor" => V::str("Google Inc."),
            "hardwareConcurrency" => V::Num(8.0),
            "deviceMemory" => V::Num(8.0),
            "maxTouchPoints" => V::Num(
                self.engine
                    .page_env(self.env.page)
                    .map_or(0, |e| e.max_touch_points) as f64,
            ),
            "onLine" | "cookieEnabled" | "pdfViewerEnabled" => V::Bool(true),
            "webdriver" => V::Bool(false),
            "width" | "availWidth" => V::Num(vw as f64),
            "height" | "availHeight" => V::Num(vh as f64),
            "colorDepth" | "pixelDepth" => V::Num(24.0),
            "length" => V::Num(self.frame_windows().len() as f64),
            "frames" => V::host(Host::Window),
            "visualViewport" => V::object(vec![
                ("width", V::Num(vw as f64)),
                ("height", V::Num(vh as f64)),
                ("scale", V::Num(1.0)),
                ("offsetLeft", V::Num(0.0)),
                ("offsetTop", V::Num(0.0)),
                ("pageLeft", V::Num(self.env.scroll.0 as f64)),
                ("pageTop", V::Num(self.env.scroll.1 as f64)),
            ]),
            "parent" | "top" | "frameElement" => self.frame_relative(key),
            "opener" => V::Null,
            k if k.parse::<usize>().is_ok() => {
                let i: usize = k.parse().unwrap_or(0);
                match self.frame_windows().get(i) {
                    Some((_, child)) => Self::remote(*child, Host::Window),
                    None => V::Undef,
                }
            }
            "name" => V::str(""),
            "origin" => V::str(
                self.env
                    .url
                    .split('/')
                    .take(3)
                    .collect::<Vec<_>>()
                    .join("/")
                    .as_str(),
            ),
            "matchMedia"
            | "getComputedStyle"
            | "getSelection"
            | "eval"
            | "now"
            | "setTimeout"
            | "fetch"
            | "clearTimeout"
            | "requestAnimationFrame"
            | "cancelAnimationFrame"
            | "addEventListener"
            | "removeEventListener"
            | "dispatchEvent"
            | "skipWaiting"
            | "scrollTo"
            | "scrollBy"
            | "scroll"
            | "focus"
            | "blur" => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))),
            "performance" | "navigator" | "history" | "screen" => this.clone(),
            "innerHTML" => V::Undef,
            name if self.global.lookup(name).is_some() => {
                self.global.lookup(name).unwrap_or(V::Undef)
            }
            name if super::builtins::GLOBALS.contains(&name) => {
                let g = super::builtins::GLOBALS
                    .iter()
                    .find(|g| **g == name)
                    .copied()
                    .unwrap_or("Object");
                self.intrinsic_ctor(g)
            }
            name if name.starts_with("on") && name.len() > 2 && !name.starts_with("__") => {
                self.handler_property(&super::world::Tgt::Window, &name[2..])
            }
            name if name.starts_with("__")
                || name
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '$') =>
            {
                // a page global: ask the page's own engine. A function it holds (an `exposeFunction` binding) is
                // handed back as a callable that forwards the call to it.
                let is_fn = matches!(
                    self.engine.evaluate_once(self.env.page, &format!("typeof window.{name}")),
                    Ok(crate::substrate::Value::Str(t)) if t == "function"
                );
                if is_fn {
                    return Ok(V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(name)))));
                }
                match self
                    .engine
                    .evaluate_once(self.env.page, &format!("window.{name}"))
                {
                    Ok(crate::substrate::Value::Str(s)) => V::str(&s),
                    Ok(crate::substrate::Value::Num(n)) => V::Num(n as f64),
                    Ok(crate::substrate::Value::Bool(b)) => V::Bool(b),
                    Ok(crate::substrate::Value::Null) | Err(_) => V::Undef,
                    Ok(_) => V::Undef,
                }
            }
            _ => V::Undef,
        })
    }
}
