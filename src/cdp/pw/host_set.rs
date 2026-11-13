//! Property writes on host objects (`el.value = ...`, `el.style.x = ...`, `location.href = ...`): the write side of `host.rs`.

use super::eval::*;
use super::host::dataset_attr;
use super::value::*;

impl Interp<'_> {
    // ───────────────────────────── property writes ─────────────────────────────

    pub(super) fn host_set(&mut self, h: &Host, key: &str, v: V) -> R<()> {
        if let Host::Remote(p, inner) = h {
            return self.remote_set(*p, inner, key, v);
        }
        if key == "adoptedStyleSheets" {
            match h {
                Host::Document => return self.set_adopted_sheets(&super::world::Tgt::Document, v),
                Host::Element(i) => {
                    return self.set_adopted_sheets(&super::world::Tgt::Element(*i), v)
                }
                _ => {}
            }
        }
        match h {
            Host::Element(i) => self.element_set(*i, key, v),
            Host::Window => {
                if key.starts_with("on") && key.len() > 2 && !matches!(v, V::Str(_)) {
                    self.set_handler_property(super::world::Tgt::Window, &key[2..], v);
                    return Ok(());
                }
                self.global.declare(key, v.clone());
                // primitives are also visible to the page's own evaluator (Playwright's init scripts read them there)
                let lit = match &v {
                    V::Str(s) => serde_json::to_string(&**s).ok(),
                    V::Num(n) => Some(num_to_string(*n)),
                    V::Bool(b) => Some(b.to_string()),
                    V::Null => Some("null".into()),
                    _ => None,
                };
                if let Some(lit) = lit {
                    let _ = self
                        .engine
                        .evaluate_once(self.env.page, &format!("window.{key} = {lit}"));
                }
                Ok(())
            }
            Host::Style(i) => self.style_set(*i, key, v),
            Host::TextNode(t) if matches!(key, "data" | "nodeValue" | "textContent") => {
                let s = if v.is_nullish() {
                    String::new()
                } else {
                    self.to_str(&v)?
                };
                self.set_text_data(*t, s);
                Ok(())
            }
            Host::TextNode(t) => {
                self.set_expando(super::world::Tgt::Element(usize::MAX - *t), key, v);
                Ok(())
            }
            Host::Storage(local) => self.storage_put(*local, key, v),
            Host::Dataset(i) => {
                let s = self.to_str(&v)?;
                self.set_attr(*i, &dataset_attr(key), Some(s));
                Ok(())
            }
            // `X.prototype[key] = v` is an ordinary write on the prototype object (see `set_member`)
            Host::Proto(_) => Ok(()),
            Host::Location => self.location_set(key, v),
            Host::Document if key.starts_with("on") && key.len() > 2 => {
                self.set_handler_property(super::world::Tgt::Document, &key[2..], v);
                Ok(())
            }
            Host::Document if key == "cookie" => {
                let s = self.to_str(&v)?;
                let lit = serde_json::to_string(&s).unwrap_or_default();
                let _ = self
                    .engine
                    .evaluate_once(self.env.page, &format!("document.cookie = {lit}"));
                Ok(())
            }
            Host::Document if key == "title" => {
                let t = self.to_str(&v)?;
                self.mutate(|d| {
                    match d.get_elements_by_tag_name("title").first() {
                        Some(&i) => d.set_text_content(i, &t),
                        None => {}
                    }
                    d.title = t;
                });
                Ok(())
            }
            other => Err(Ctl::Unsupported(format!("setting `{key}` on {other:?}"))),
        }
    }

    pub(super) fn set_attr(&mut self, i: usize, name: &str, value: Option<String>) {
        let ce_old = if self
            .get_expando(&super::world::Tgt::Element(i), "%ce_class")
            .is_some()
        {
            Some(
                self.with_doc(|d| {
                    d.elements.get(i).and_then(|e| {
                        e.attributes
                            .iter()
                            .find(|(k, _)| k.as_ref() as &str == name)
                            .map(|(_, v)| v.to_string())
                    })
                })
                .flatten(),
            )
        } else {
            None
        };
        self.dom_note(super::world::DomEv::Attr(i, name.to_string()));
        if !self.w().observers.is_empty() {
            let old = self
                .with_doc(|d| {
                    d.elements.get(i).and_then(|e| {
                        e.attributes
                            .iter()
                            .find(|(k, _)| k.as_ref() as &str == name)
                            .map(|(_, v)| v.to_string())
                    })
                })
                .flatten();
            if old != value {
                self.w()
                    .mut_log
                    .push(super::world::Logged::Attr(i, name.to_string(), old));
            }
        }
        self.mutate(|d| d.set_attribute(i, name, value.as_deref()));
        if let Some(old) = ce_old {
            if old != value {
                self.ce_attribute_changed(i, name, old.as_deref(), value.as_deref());
            }
        }
    }

    pub(super) fn element_set(&mut self, i: usize, key: &str, v: V) -> R<()> {
        let tag = self.tag(i);
        match key {
            "value" => {
                let s = if v.is_nullish() {
                    String::new()
                } else {
                    self.to_str(&v)?
                };
                if tag == "select" {
                    let opts = self
                        .with_doc(|d| crate::engine::select_options(d, i))
                        .unwrap_or_default();
                    let target = if matches!(v, V::Undef) {
                        None
                    } else {
                        opts.iter().copied().find(|&o| self.element_value(o) == s)
                    };
                    for o in opts {
                        self.set_attr(
                            o,
                            "selected",
                            if Some(o) == target {
                                Some(String::new())
                            } else {
                                None
                            },
                        );
                    }
                } else {
                    self.set_attr(i, "value", Some(s));
                }
                Ok(())
            }
            "defaultValue" if tag == "input" => {
                let s = if v.is_nullish() {
                    String::new()
                } else {
                    self.to_str(&v)?
                };
                self.set_attr(i, "value", Some(s));
                Ok(())
            }
            "files" if tag == "input" => {
                // `input.files = dataTransfer.files` (or another input's list)
                let list = V::array(self.iterate(&v)?);
                self.set_expando(super::world::Tgt::Element(i), "%files", list);
                Ok(())
            }
            "selectedIndex" if tag == "select" => {
                let n = self.to_num(&v)?;
                let opts = self
                    .with_doc(|d| crate::engine::select_options(d, i))
                    .unwrap_or_default();
                for (k, o) in opts.into_iter().enumerate() {
                    self.set_attr(
                        o,
                        "selected",
                        if n >= 0.0 && k == n as usize {
                            Some(String::new())
                        } else {
                            None
                        },
                    );
                }
                Ok(())
            }
            "selected" if tag == "option" && v.truthy() => {
                // choosing an option of a single-select unchooses the others
                let siblings = self
                    .with_doc(|d| {
                        let mut cur = d.elements.get(i).and_then(|e| e.node.parent);
                        while let Some(p) = cur {
                            if d.elements
                                .get(p)
                                .is_some_and(|e| e.tag_name.eq_ignore_ascii_case("select"))
                            {
                                let multiple = d.elements[p].attr("multiple").is_some();
                                return if multiple {
                                    Vec::new()
                                } else {
                                    crate::engine::select_options(d, p)
                                };
                            }
                            cur = d.elements.get(p).and_then(|e| e.node.parent);
                        }
                        Vec::new()
                    })
                    .unwrap_or_default();
                for o in siblings.into_iter().filter(|&o| o != i) {
                    self.set_attr(o, "selected", None);
                }
                self.set_attr(i, "selected", Some(String::new()));
                Ok(())
            }
            "checked" | "disabled" | "selected" | "hidden" | "required" | "multiple" | "open" => {
                let on = v.truthy();
                self.set_attr(i, key, if on { Some(String::new()) } else { None });
                Ok(())
            }
            "readOnly" => {
                self.set_attr(
                    i,
                    "readonly",
                    if v.truthy() {
                        Some(String::new())
                    } else {
                        None
                    },
                );
                Ok(())
            }
            "textContent" | "innerText" => {
                let s = self.to_str(&v)?;
                self.mutate(|d| d.set_text_content(i, &s));
                Ok(())
            }
            // `HTMLScriptElement.text`, `HTMLTitleElement.text`, `HTMLAnchorElement.text`: the element's text
            "text" if matches!(tag.as_str(), "script" | "title" | "a") => {
                let s = self.to_str(&v)?;
                self.mutate(|d| d.set_text_content(i, &s));
                Ok(())
            }
            "id" | "className" | "title" | "name" | "placeholder" | "lang" | "type" => {
                let s = self.to_str(&v)?;
                let attr = if key == "className" { "class" } else { key };
                self.set_attr(i, attr, Some(s));
                Ok(())
            }
            "innerHTML" => {
                let s = if v.is_nullish() {
                    String::new()
                } else {
                    self.to_str(&v)?
                };
                self.set_inner_html_v(i, &s);
                Ok(())
            }
            "outerHTML" => {
                let s = self.to_str(&v)?;
                self.set_outer_html_v(i, &s);
                Ok(())
            }
            "href" | "src" | "action" | "method" | "target" | "rel" | "for" | "htmlFor" | "min"
            | "max" | "step" | "pattern" | "autocomplete" | "role" | "accept" | "enctype"
            | "wrap" | "dir" | "slot" | "alt" | "srcset" | "media" | "content" | "charset"
            | "colspan" | "rowspan" | "accesskey" | "srcdoc" | "sandbox" | "allow" => {
                let s = self.to_str(&v)?;
                let attr = if key == "htmlFor" { "for" } else { key };
                self.set_attr(i, attr, Some(s));
                if key == "src" && tag == "img" {
                    self.start_image_load(i)?;
                }
                Ok(())
            }
            "tabIndex" => {
                let n = self.to_num(&v)?;
                self.set_attr(i, "tabindex", Some(num_to_string(n)));
                Ok(())
            }
            "scrollTop" | "scrollLeft" => Ok(()),
            k if k.starts_with("on") && k.len() > 2 => {
                self.set_handler_property(super::world::Tgt::Element(i), &k[2..], v);
                Ok(())
            }
            other => {
                // an expando: kept on the page's side so a later read through another handle finds it
                self.set_expando(super::world::Tgt::Element(i), other, v);
                Ok(())
            }
        }
    }
}
