//! Native stand-in for Playwright's `InjectedScript`: selector resolution, element states,
//! actionability helpers, `fill`/`selectOptions`, hit-target checks and node previews. The
//! methods follow the behaviour of the injected script that ships with the Playwright version
//! the unmodified client sends.

use super::eval::*;
use super::host::arg;
use super::value::*;
use std::rc::Rc;

const BOOLEAN_ATTRS: &[&str] = &[
    "checked",
    "selected",
    "disabled",
    "readonly",
    "multiple",
    "required",
    "hidden",
    "open",
    "autofocus",
    "novalidate",
    "async",
    "defer",
    "loop",
    "muted",
    "controls",
];
const AUTO_CLOSING: &[&str] = &[
    "area", "base", "br", "col", "command", "embed", "hr", "img", "input", "keygen", "link",
    "menuitem", "meta", "param", "source", "track", "wbr",
];

fn normalize_ws(s: &str) -> String {
    s.replace(['\u{200b}', '\u{ad}'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn one_line(s: &str) -> String {
    s.replace('\n', "\u{21b5}").replace('\t', "\u{21c6}")
}

fn trim_ellipsis(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{head}\u{2026}")
    }
}

/// How a text selector compares: Playwright's `createTextMatcher`.
enum Text {
    Regex(regex::Regex),
    Strict(String, bool),
    Lax(String),
}

impl Text {
    fn parse(sel: &str, internal: bool) -> Result<Text, String> {
        if sel.starts_with('/') && sel.rfind('/').is_some_and(|i| i > 0) {
            let last = sel.rfind('/').unwrap_or(0);
            let flags = &sel[last + 1..];
            let mut pat = String::new();
            if flags.contains('i') {
                pat.push_str("(?i)");
            }
            pat.push_str(&sel[1..last]);
            return regex::Regex::new(&pat)
                .map(Text::Regex)
                .map_err(|e| e.to_string());
        }
        let unquote = |s: &str| -> String {
            if internal {
                serde_json::from_str::<String>(s).unwrap_or_else(|_| s.to_string())
            } else {
                s[1..s.len() - 1]
                    .replace("\\\"", "\"")
                    .replace("\\'", "'")
                    .replace("\\\\", "\\")
            }
        };
        let chars: Vec<char> = sel.chars().collect();
        let n = chars.len();
        let (text, strict) = if n > 1 && chars[0] == '"' && chars[n - 1] == '"' {
            (unquote(sel), true)
        } else if internal && n > 1 && chars[0] == '"' && chars[n - 2] == '"' && chars[n - 1] == 'i'
        {
            (unquote(&sel[..sel.len() - 1]), false)
        } else if internal && n > 1 && chars[0] == '"' && chars[n - 2] == '"' && chars[n - 1] == 's'
        {
            (unquote(&sel[..sel.len() - 1]), true)
        } else if n > 1 && chars[0] == '\'' && chars[n - 1] == '\'' {
            (unquote(sel), true)
        } else {
            (sel.to_string(), false)
        };
        let text = normalize_ws(&text);
        Ok(if strict {
            Text::Strict(text, internal)
        } else {
            Text::Lax(text.to_lowercase())
        })
    }

    fn is_strict(&self) -> bool {
        matches!(self, Text::Strict(..))
    }

    fn is_lax(&self) -> bool {
        matches!(self, Text::Lax(_))
    }

    fn matches(&self, full: &str, immediate: &[String]) -> bool {
        let norm = normalize_ws(full);
        match self {
            Text::Regex(re) => re.is_match(full),
            Text::Strict(t, true) => norm == *t,
            Text::Strict(t, false) => {
                if t.is_empty() && immediate.is_empty() {
                    return true;
                }
                immediate.iter().any(|s| normalize_ws(s) == *t)
            }
            Text::Lax(t) => norm.to_lowercase().contains(t),
        }
    }
}

fn s(v: &V) -> String {
    match v {
        V::Str(x) => x.to_string(),
        V::Num(n) => num_to_string(*n),
        V::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

impl Interp<'_> {
    pub(super) fn stackless_error(&self, msg: &str) -> Ctl {
        let e = self.make_error("Error", msg);
        if let V::Obj(o) = &e {
            o.props.borrow_mut().retain(|(k, _)| &**k != "stack");
        }
        Ctl::Throw(e)
    }

    pub(super) fn special_get(&mut self, h: &Host, this: &V, key: &str) -> R {
        Ok(match (h, key) {
            (Host::Injected, "utils") => V::host(Host::InjectedUtils),
            (Host::Injected, "window") => V::host(Host::Window),
            (Host::Injected, "document") => V::host(Host::Document),
            (Host::Injected, "isUnderTest") => V::Bool(false),
            (Host::InjectedUtils, "builtins") => V::host(Host::Window),
            (Host::Console, _)
            | (Host::HitInterceptor, _)
            | (Host::Injected | Host::InjectedUtils, _)
            | (Host::PuppeteerUtil, _) => {
                V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key))))
            }
            _ => V::Undef,
        })
    }

    pub(super) fn special_method(
        &mut self,
        h: &Host,
        _this: &V,
        name: &str,
        args: &[V],
    ) -> R<Option<V>> {
        match h {
            Host::Injected => self.injected_method(name, args),
            Host::InjectedUtils => self.utils_method(name, args),
            Host::HitInterceptor if name == "stop" => Ok(Some(V::str("done"))),
            Host::PuppeteerUtil => self.puppeteer_method(name, args),
            _ => Ok(None),
        }
    }

    fn utils_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        Ok(Some(match name {
            "isElementVisible" => match a0.element() {
                Some(i) => V::Bool(self.is_visible(i)),
                None => V::Bool(false),
            },
            "normalizeWhiteSpace" => V::str(&normalize_ws(&self.to_str(&a0)?)),
            "elementText" => match a0.element() {
                Some(i) => {
                    let t = self
                        .with_doc(|d| super::host::text_content(d, i))
                        .unwrap_or_default();
                    V::object(vec![
                        ("full", V::str(&t)),
                        ("normalized", V::str(&normalize_ws(&t))),
                    ])
                }
                None => V::Undef,
            },
            _ => return Err(Ctl::Unsupported(format!("injected.utils.{name}"))),
        }))
    }

    fn injected_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        let a1 = arg(args, 1);
        Ok(Some(match name {
            "eval" => {
                let src = self.to_str(&a0)?;
                self.eval_source(&src)?
            }
            "querySelectorAll" => {
                let root = a1.element();
                let found = self.pw_query_all(&a0, root)?;
                V::array(
                    found
                        .into_iter()
                        .map(|i| V::host(Host::Element(i)))
                        .collect(),
                )
            }
            "querySelector" => {
                let found = self.pw_query_all(&a0, a1.element())?;
                if arg(args, 2).truthy() && found.len() > 1 {
                    let els: Vec<V> = found.iter().map(|&i| V::host(Host::Element(i))).collect();
                    return Err(self.strict_violation(&a0, &els));
                }
                found
                    .first()
                    .map_or(V::Undef, |&i| V::host(Host::Element(i)))
            }
            "strictModeViolationError" => {
                let els = self.iterate(&a1)?;
                let e = self.strict_violation(&a0, &els);
                match e {
                    Ctl::Throw(v) => v,
                    _ => V::Undef,
                }
            }
            "checkDeprecatedSelectorUsage" | "markTargetElements" => V::Undef,
            "createStacklessError" => match {
                let m = self.to_str(&a0)?;
                self.stackless_error(&m)
            } {
                Ctl::Throw(v) => v,
                _ => V::Undef,
            },
            "previewNode" => V::str(&self.preview(&a0)),
            "documentContent" => V::str(&self.document_content()),
            "retarget" => {
                let behavior = self.to_str(&a1)?;
                self.retarget(&a0, &behavior)?
                    .map_or(V::Null, |i| V::host(Host::Element(i)))
            }
            "elementState" => {
                let state = self.to_str(&a1)?;
                self.element_state(&a0, &state)?
            }
            "checkElementStates" => {
                let states: Vec<String> = self.iterate(&a1)?.iter().map(s).collect();
                self.check_states(&a0, &states)?
            }
            "fill" => {
                let value = self.to_str(&a1)?;
                V::str(&self.pw_fill(&a0, &value)?)
            }
            "selectText" => V::str(&self.pw_select_text(&a0)?),
            "focusNode" => match a0.element() {
                Some(i) => {
                    if !self.is_connected(i) {
                        V::str("error:notconnected")
                    } else {
                        let page = self.env.page;
                        self.engine
                            .focus_element(page, i)
                            .map_err(|e| Ctl::Throw(self.make_error("Error", &e)))?;
                        V::str("done")
                    }
                }
                None => return Err(self.stackless_error("Node is not an element")),
            },
            "blurNode" => match a0.element() {
                Some(i) => {
                    let page = self.env.page;
                    self.engine
                        .blur_element(page, i)
                        .map_err(|e| Ctl::Throw(self.make_error("Error", &e)))?;
                    V::str("done")
                }
                None => return Err(self.stackless_error("Node is not an element")),
            },
            "selectOptions" => self.pw_select_options(&a0, &a1)?,
            "ariaSnapshot" => {
                let Some(el) = a0.element() else {
                    return Ok(Some(V::str("error:notconnected")));
                };
                V::str(&self.aria_snapshot(el))
            }
            "setInputFiles" => {
                let Some(el) = self.retarget(&a0, "follow-label")? else {
                    return Ok(Some(V::str("error:notconnected")));
                };
                if !self.tag_is_input_file(el) {
                    return Ok(Some(V::str("error:notfileinput")));
                }
                self.set_input_files_from_payloads(el, &a1)?;
                V::Undef
            }
            "expectHitTarget" => {
                let (x, y) = (
                    self.to_num(&a0.own("x").unwrap_or(V::Undef))?,
                    self.to_num(&a0.own("y").unwrap_or(V::Undef))?,
                );
                self.expect_hit(x, y, &a1)
            }
            "setupHitTargetInterceptor" => {
                let Some(el) = self.retarget(&a0, "button-link")? else {
                    return Ok(Some(V::str("error:notconnected")));
                };
                if !self.is_connected(el) {
                    return Ok(Some(V::str("error:notconnected")));
                }
                if let V::Obj(_) = arg(args, 2) {
                    let hp = arg(args, 2);
                    let (x, y) = (
                        self.to_num(&hp.own("x").unwrap_or(V::Undef))?,
                        self.to_num(&hp.own("y").unwrap_or(V::Undef))?,
                    );
                    let r = self.expect_hit(x, y, &V::host(Host::Element(el)));
                    if !matches!(&r, V::Str(t) if &**t == "done") {
                        return Ok(Some(r.own("hitTargetDescription").unwrap_or(V::Undef)));
                    }
                }
                V::host(Host::HitInterceptor)
            }
            "getElementBorderWidth" => {
                let (l, t) = match a0.element() {
                    Some(i) => {
                        let cs = self.computed(i);
                        let px = |p: &str| {
                            cs.get(p)
                                .and_then(|v| v.trim_end_matches("px").parse::<f64>().ok())
                                .unwrap_or(0.0)
                        };
                        let style = |p: &str| !matches!(cs.get(p), None | Some("none" | "hidden"));
                        (
                            if style("border-left-style") {
                                px("border-left-width")
                            } else {
                                0.0
                            },
                            if style("border-top-style") {
                                px("border-top-width")
                            } else {
                                0.0
                            },
                        )
                    }
                    None => (0.0, 0.0),
                };
                V::object(vec![("left", V::Num(l)), ("top", V::Num(t))])
            }
            "setScreencastAnnotation"
            | "hideHighlight"
            | "removeHighlight"
            | "setUserOverlaysVisible" => V::Undef,
            other => return Err(Ctl::Unsupported(format!("InjectedScript.{other}"))),
        }))
    }

    pub(super) fn eval_source(&mut self, src: &str) -> R {
        let expr = super::parse::parse_expression(src)
            .map_err(|e| Ctl::Unsupported(format!("cannot parse injected function: {e}")))?;
        let scope = Scope::new(Some(self.global.clone()));
        self.eval(&expr, &scope)
    }

    // ───────────────────────────── messages and previews ─────────────────────────────

    pub(super) fn preview(&mut self, node: &V) -> String {
        if let Some(Host::TextNode(t)) = node.host_kind() {
            let v = self
                .with_doc(|d| d.nodes.get(t).map(|n| n.node_value.clone()))
                .flatten()
                .unwrap_or_default();
            return one_line(&format!("#text={v}"));
        }
        let Some(i) = node.element() else {
            return "<document />".to_string();
        };
        let (tag, attrs, children, text) = self
            .with_doc(|d| {
                let e = d.elements.get(i)?;
                let mut attrs: Vec<String> = e
                    .attributes
                    .iter()
                    .filter(|(k, _)| k.as_str() != "style")
                    .map(|(k, v)| {
                        if v.is_empty() && BOOLEAN_ATTRS.contains(&k.as_str()) {
                            format!(" {k}")
                        } else {
                            format!(" {k}=\"{v}\"")
                        }
                    })
                    .collect();
                attrs.sort_by_key(String::len);
                let kids = e.node.children.len();
                let only_text = kids <= 5
                    && e.node
                        .children
                        .iter()
                        .all(|c| matches!(c, crate::dom::ChildRef::Text(_)));
                let text = if only_text {
                    super::host::text_content(d, i)
                } else if kids > 0 {
                    "\u{2026}".to_string()
                } else {
                    String::new()
                };
                Some((e.tag_name.to_ascii_lowercase(), attrs, kids, text))
            })
            .flatten()
            .unwrap_or_default();
        let attr_text = trim_ellipsis(&attrs.concat(), 500);
        let _ = children;
        if AUTO_CLOSING.contains(&tag.as_str()) {
            return one_line(&format!("<{tag}{attr_text}/>"));
        }
        one_line(&format!(
            "<{tag}{attr_text}>{}</{tag}>",
            trim_ellipsis(&text, 50)
        ))
    }

    fn strict_violation(&mut self, parsed: &V, matches: &[V]) -> Ctl {
        let source = parsed
            .own("parts")
            .and_then(|p| p.array_items())
            .map(|parts| {
                parts
                    .iter()
                    .map(|p| {
                        let name = p.own("name").map(|n| s(&n)).unwrap_or_default();
                        let src = p.own("source").map(|n| s(&n)).unwrap_or_default();
                        if name == "css" {
                            src
                        } else {
                            format!("{name}={src}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" >> ")
            })
            .unwrap_or_default();
        let mut lines = String::new();
        for (n, m) in matches.iter().take(10).enumerate() {
            let p = self.preview(m);
            lines.push_str(&format!("\n    {}) {p}", n + 1));
        }
        if matches.len() > 10 {
            lines.push_str("\n    ...");
        }
        self.stackless_error(&format!(
            "strict mode violation: locator('{source}') resolved to {} elements:{lines}\n",
            matches.len()
        ))
    }

    // ───────────────────────────── retargeting and states ─────────────────────────────

    pub(super) fn retarget(&mut self, node: &V, behavior: &str) -> R<Option<usize>> {
        let mut el = match node.host_kind() {
            Some(Host::Element(i)) => i,
            Some(Host::TextNode(t)) => match self
                .with_doc(|d| d.nodes.get(t).and_then(|n| n.parent))
                .flatten()
            {
                Some(p) => p,
                None => return Ok(None),
            },
            _ => return Ok(None),
        };
        if behavior == "none" {
            return Ok(Some(el));
        }
        let editable = |me: &mut Self, e: usize| -> R<bool> {
            let tag = me
                .with_doc(|d| d.elements.get(e).map(|x| x.tag_name.to_ascii_lowercase()))
                .flatten()
                .unwrap_or_default();
            Ok(matches!(tag.as_str(), "input" | "textarea" | "select")
                || matches!(me.attr(e, "contenteditable").as_deref(), Some("" | "true")))
        };
        if !editable(self, el)? {
            let css = if behavior == "button-link" {
                "button, [role=button], a, [role=link]"
            } else {
                "button, [role=button], [role=checkbox], [role=radio]"
            };
            let found = self.closest_of(el, css)?;
            el = found.unwrap_or(el);
        }
        if behavior == "follow-label"
            && !self.matches_in(el, "a, input, textarea, button, select, [role=link], [role=button], [role=checkbox], [role=radio]")?
            && !editable(self, el)?
        {
            if let Some(label) = self.closest_of(el, "label")? {
                if let Some(c) = self.label_control(label) {
                    el = c;
                }
            }
        }
        Ok(Some(el))
    }

    fn closest_of(&mut self, idx: usize, css: &str) -> R<Option<usize>> {
        let mut cur = Some(idx);
        while let Some(e) = cur {
            if self.matches_in(e, css)? {
                return Ok(Some(e));
            }
            cur = self
                .with_doc(|d| d.elements.get(e).and_then(|x| x.node.parent))
                .flatten();
        }
        Ok(None)
    }

    fn matches_in(&mut self, idx: usize, css: &str) -> R<bool> {
        let r = self.call_method(&V::host(Host::Element(idx)), "matches", vec![V::str(css)])?;
        Ok(r.truthy())
    }

    fn aria_disabled(&self, idx: usize) -> bool {
        self.with_doc(|d| {
            let native = |i: usize| {
                d.elements.get(i).is_some_and(|e| {
                    matches!(
                        e.tag_name.to_ascii_lowercase().as_str(),
                        "button"
                            | "input"
                            | "select"
                            | "textarea"
                            | "option"
                            | "optgroup"
                            | "fieldset"
                    ) && e.attr("disabled").is_some()
                })
            };
            let mut cur = Some(idx);
            let mut first = true;
            while let Some(i) = cur {
                let Some(e) = d.elements.get(i) else { break };
                if e.attr("aria-disabled")
                    .is_some_and(|v| v.eq_ignore_ascii_case("true"))
                {
                    return true;
                }
                if (first && native(i))
                    || (!first
                        && e.tag_name.eq_ignore_ascii_case("fieldset")
                        && e.attr("disabled").is_some())
                {
                    return true;
                }
                first = false;
                cur = e.node.parent;
            }
            false
        })
        .unwrap_or(false)
    }

    pub(super) fn element_state(&mut self, node: &V, state: &str) -> R {
        let behavior = if matches!(state, "visible" | "hidden") {
            "none"
        } else {
            "follow-label"
        };
        let el = self
            .retarget(node, behavior)?
            .filter(|&i| self.is_connected(i));
        let Some(el) = el else {
            return Ok(if state == "hidden" {
                V::object(vec![
                    ("matches", V::Bool(true)),
                    ("received", V::str("hidden")),
                ])
            } else {
                V::object(vec![
                    ("matches", V::Bool(false)),
                    ("received", V::str("error:notconnected")),
                ])
            });
        };
        let tag = self
            .with_doc(|d| d.elements.get(el).map(|e| e.tag_name.to_ascii_lowercase()))
            .flatten()
            .unwrap_or_default();
        Ok(match state {
            "visible" | "hidden" => {
                let vis = self.is_visible(el);
                V::object(vec![
                    (
                        "matches",
                        V::Bool(if state == "visible" { vis } else { !vis }),
                    ),
                    ("received", V::str(if vis { "visible" } else { "hidden" })),
                ])
            }
            "disabled" | "enabled" => {
                let dis = self.aria_disabled(el);
                V::object(vec![
                    (
                        "matches",
                        V::Bool(if state == "disabled" { dis } else { !dis }),
                    ),
                    ("received", V::str(if dis { "disabled" } else { "enabled" })),
                ])
            }
            "editable" => {
                let dis = self.aria_disabled(el);
                let content_editable = matches!(
                    self.attr(el, "contenteditable").as_deref(),
                    Some("" | "true")
                );
                let readonly = match tag.as_str() {
                    "input" | "textarea" => self.attr(el, "readonly").is_some(),
                    "select" => false,
                    _ if content_editable => false,
                    _ => {
                        return Err(self.stackless_error(
                            "Element is not an <input>, <textarea>, <select> or [contenteditable] and does not have a role allowing [aria-readonly]",
                        ))
                    }
                };
                V::object(vec![
                    ("matches", V::Bool(!dis && !readonly)),
                    (
                        "received",
                        V::str(if dis {
                            "disabled"
                        } else if readonly {
                            "readOnly"
                        } else {
                            "editable"
                        }),
                    ),
                ])
            }
            "checked" | "unchecked" | "indeterminate" => {
                let ty = self.input_type(el);
                let role = self.attr(el, "role").unwrap_or_default();
                let checked = if tag == "input" && matches!(ty.as_str(), "checkbox" | "radio") {
                    self.attr(el, "checked").is_some()
                } else if matches!(
                    role.as_str(),
                    "checkbox" | "radio" | "switch" | "menuitemcheckbox" | "menuitemradio"
                ) {
                    self.attr(el, "aria-checked").is_some_and(|v| v == "true")
                } else {
                    return Err(self.stackless_error("Not a checkbox or radio button"));
                };
                let is_radio = tag == "input" && ty == "radio";
                if state == "indeterminate" {
                    let mixed = self.attr(el, "aria-checked").is_some_and(|v| v == "mixed");
                    V::object(vec![
                        ("matches", V::Bool(mixed)),
                        (
                            "received",
                            V::str(if mixed {
                                "mixed"
                            } else if checked {
                                "checked"
                            } else {
                                "unchecked"
                            }),
                        ),
                    ])
                } else {
                    V::object(vec![
                        ("matches", V::Bool((state == "checked") == checked)),
                        (
                            "received",
                            V::str(if checked { "checked" } else { "unchecked" }),
                        ),
                        ("isRadio", V::Bool(is_radio)),
                    ])
                }
            }
            "non-inert" => {
                let inert = self.is_inert(el);
                V::object(vec![
                    ("matches", V::Bool(!inert)),
                    (
                        "received",
                        V::str(if inert { "inert" } else { "non-inert" }),
                    ),
                ])
            }
            other => {
                return Err(self.stackless_error(&format!("Unexpected element state \"{other}\"")))
            }
        })
    }

    /// `page.content()`: the doctype and the root element's markup (Playwright's `documentContent`). Shadow roots are not
    /// serialized: this engine attaches none that a page can read back.
    fn document_content(&self) -> String {
        self.with_doc(|d| {
            let mut out = String::new();
            if d.has_doctype {
                out.push_str("<!DOCTYPE html>");
            }
            if let Some(root) = d.document_element {
                out.push_str(&d.outer_html(root));
            }
            out
        })
        .unwrap_or_default()
    }

    /// Whether `el` or one of its ancestors has the `inert` attribute (Playwright's `isElementInert`).
    fn is_inert(&self, el: usize) -> bool {
        let mut cur = Some(el);
        while let Some(i) = cur {
            if self.attr(i, "inert").is_some() {
                return true;
            }
            cur = self.parent_of(i);
        }
        false
    }

    fn check_states(&mut self, node: &V, states: &[String]) -> R {
        if states.iter().any(|s| s == "stable") {
            // layout here is static between frames, so an attached element is stable
            let el = self.retarget(node, "no-follow-label")?;
            if el.is_none_or(|i| !self.is_connected(i)) {
                return Ok(V::str("error:notconnected"));
            }
        }
        for st in states.iter().filter(|s| *s != "stable") {
            let r = self.element_state(node, st)?;
            if matches!(r.own("received"), Some(V::Str(x)) if &*x == "error:notconnected") {
                return Ok(V::str("error:notconnected"));
            }
            if !r.own("matches").is_some_and(|m| m.truthy()) {
                return Ok(V::object(vec![("missingState", V::str(st))]));
            }
        }
        Ok(V::Undef)
    }

    fn expect_hit(&mut self, x: f64, y: f64, target: &V) -> V {
        let Some(t) = target.element() else {
            return V::object(vec![("hitTargetDescription", V::str("<unknown>"))]);
        };
        let stack = self.hit_stack(x, y);
        let Some(&top) = stack.first() else {
            return V::object(vec![("hitTargetDescription", V::str("<html>"))]);
        };
        let mut chain = Vec::new();
        let mut cur = Some(top);
        while let Some(e) = cur {
            if e == t {
                return V::str("done");
            }
            chain.push(e);
            cur = self
                .with_doc(|d| d.elements.get(e).and_then(|x| x.node.parent))
                .flatten();
        }
        let desc = self.preview(&V::host(Host::Element(
            chain.first().copied().unwrap_or(top),
        )));
        V::object(vec![("hitTargetDescription", V::str(&desc))])
    }

    // ───────────────────────────── actions ─────────────────────────────

    fn pw_fill(&mut self, node: &V, value: &str) -> R<String> {
        let Some(el) = self.retarget(node, "follow-label")? else {
            return Ok("error:notconnected".into());
        };
        let tag = self
            .with_doc(|d| d.elements.get(el).map(|e| e.tag_name.to_ascii_lowercase()))
            .flatten()
            .unwrap_or_default();
        let mut value = value.to_string();
        if tag == "input" {
            let ty = self.input_type(el);
            let set_types = [
                "color",
                "date",
                "time",
                "datetime-local",
                "month",
                "range",
                "week",
            ];
            let type_types = [
                "", "email", "number", "password", "search", "tel", "text", "url",
            ];
            if !type_types.contains(&ty.as_str()) && !set_types.contains(&ty.as_str()) {
                return Err(
                    self.stackless_error(&format!("Input of type \"{ty}\" cannot be filled"))
                );
            }
            if ty == "number" {
                value = value.trim().to_string();
                if !value.is_empty() && value.parse::<f64>().is_err() {
                    return Err(self.stackless_error("Cannot type text into input[type=number]"));
                }
            }
            if ty == "color" {
                value = value.to_lowercase();
            }
            if set_types.contains(&ty.as_str()) {
                value = value.trim().to_string();
                let page = self.env.page;
                self.engine
                    .focus_element(page, el)
                    .map_err(|e| Ctl::Throw(self.make_error("Error", &e)))?;
                self.host_set(&Host::Element(el), "value", V::str(&value))?;
                for ev in ["input", "change"] {
                    self.fire_trusted(el, ev, true)?;
                }
                return Ok("done".into());
            }
        } else if tag != "textarea"
            && !matches!(
                self.attr(el, "contenteditable").as_deref(),
                Some("" | "true")
            )
        {
            return Err(self.stackless_error(
                "Element is not an <input>, <textarea> or [contenteditable] element",
            ));
        }
        self.pw_select_text(&V::host(Host::Element(el)))?;
        Ok("needsinput".into())
    }

    fn pw_select_text(&mut self, node: &V) -> R<String> {
        let Some(el) = self.retarget(node, "follow-label")? else {
            return Ok("error:notconnected".into());
        };
        let page = self.env.page;
        self.engine
            .focus_element(page, el)
            .map_err(|e| Ctl::Throw(self.make_error("Error", &e)))?;
        self.selection_request = Some(Some(el));
        Ok("done".into())
    }

    /// Raise a trusted event on `el` in this interpreter's world (the page's listeners run now).
    fn fire_trusted(&mut self, el: usize, name: &str, bubbles: bool) -> R<()> {
        let ev = self.make_event(name, bubbles, false, vec![]);
        ev.set_own("isTrusted", V::Bool(true));
        self.dispatch_event_world(super::world::Tgt::Element(el), &ev)?;
        Ok(())
    }

    /// Playwright's YAML-like aria snapshot of the subtree at `el`, from the accessibility tree.
    fn aria_snapshot(&mut self, el: usize) -> String {
        use crate::a11y::{AxNode, AxValue};
        let nodes: Vec<AxNode> = self
            .with_doc(|d| crate::a11y::ax_tree(d, &self.sheet_for(d)))
            .unwrap_or_default();
        let by_id: std::collections::HashMap<&str, &AxNode> =
            nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        fn quote(s: &str) -> String {
            format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
        }
        fn render(
            n: &AxNode,
            by_id: &std::collections::HashMap<&str, &AxNode>,
            depth: usize,
            out: &mut Vec<String>,
        ) {
            let pad = "  ".repeat(depth);
            let kids: Vec<&AxNode> = n
                .children
                .iter()
                .filter_map(|c| by_id.get(c.as_str()).copied())
                .collect();
            let transparent = n.ignored
                || matches!(
                    n.role.as_str(),
                    "generic" | "none" | "presentation" | "RootWebArea"
                );
            if transparent {
                for k in kids {
                    render(k, by_id, depth, out);
                }
                return;
            }
            if matches!(n.role.as_str(), "StaticText" | "text") {
                if !n.name.trim().is_empty() {
                    out.push(format!("{pad}- text: {}", n.name.trim()));
                }
                return;
            }
            let mut line = format!("{pad}- {}", n.role);
            if !n.name.is_empty() {
                line.push(' ');
                line.push_str(&quote(&n.name));
            }
            for p in &n.properties {
                match (p.name, &p.value) {
                    ("level", AxValue::Int(l)) => line.push_str(&format!(" [level={l}]")),
                    ("checked", AxValue::Token(t)) if t == "true" => line.push_str(" [checked]"),
                    ("checked", AxValue::Token(t)) if t == "mixed" => {
                        line.push_str(" [checked=mixed]")
                    }
                    ("disabled", AxValue::Bool(true)) => line.push_str(" [disabled]"),
                    ("expanded", AxValue::Bool(true)) => line.push_str(" [expanded]"),
                    ("pressed", AxValue::Token(t)) if t == "true" => line.push_str(" [pressed]"),
                    ("selected", AxValue::Bool(true)) => line.push_str(" [selected]"),
                    _ => {}
                }
            }
            // a lone text child that only repeats the name adds nothing
            let shown: Vec<&AxNode> = kids
                .iter()
                .copied()
                .filter(|k| {
                    !(matches!(k.role.as_str(), "StaticText" | "text")
                        && (k.name == n.name
                            || kids.len() == 1
                                && !n.name.is_empty()
                                && n.name.contains(k.name.trim())))
                })
                .collect();
            if shown.is_empty() {
                out.push(line);
            } else {
                out.push(format!("{line}:"));
                for k in shown {
                    render(k, by_id, depth + 1, out);
                }
            }
        }
        let mut out = Vec::new();
        match nodes.iter().find(|n| n.el_idx == Some(el)) {
            Some(n) => render(n, &by_id, 0, &mut out),
            None => {
                if let Some(root) = nodes.first() {
                    render(root, &by_id, 0, &mut out)
                }
            }
        }
        out.join("\n")
    }

    fn tag_is_input_file(&self, el: usize) -> bool {
        self.tag(el) == "input"
            && self
                .attr(el, "type")
                .is_some_and(|t| t.eq_ignore_ascii_case("file"))
    }

    fn pw_select_options(&mut self, node: &V, wanted: &V) -> R {
        let Some(el) = self.retarget(node, "follow-label")? else {
            return Ok(V::str("error:notconnected"));
        };
        let tag = self
            .with_doc(|d| d.elements.get(el).map(|e| e.tag_name.to_ascii_lowercase()))
            .flatten()
            .unwrap_or_default();
        if tag != "select" {
            return Err(self.stackless_error("Element is not a <select> element"));
        }
        let multiple = self.attr(el, "multiple").is_some();
        let options = self
            .with_doc(|d| crate::engine::select_options(d, el))
            .unwrap_or_default();
        let mut remaining = self.iterate(wanted)?;
        let mut chosen: Vec<usize> = Vec::new();
        for (index, &opt) in options.iter().enumerate() {
            let value = self.element_value(opt);
            let label = self.attr(opt, "label").unwrap_or_else(|| {
                self.with_doc(|d| super::host::text_content(d, opt))
                    .unwrap_or_default()
            });
            let norm_label = normalize_ws(&label);
            let filter = |w: &V| -> bool {
                if w.element().is_some() {
                    return w.element() == Some(opt);
                }
                let label_ok = |l: &str| l == label || normalize_ws(l) == norm_label;
                let mut ok = true;
                if let Some(v) = w.own("valueOrLabel").filter(|v| !matches!(v, V::Undef)) {
                    ok &= s(&v) == value || label_ok(&s(&v));
                }
                if let Some(v) = w.own("value").filter(|v| !matches!(v, V::Undef)) {
                    ok &= s(&v) == value;
                }
                if let Some(v) = w.own("label").filter(|v| !matches!(v, V::Undef)) {
                    ok &= label_ok(&s(&v));
                }
                if let Some(V::Num(n)) = w.own("index") {
                    ok &= n as usize == index;
                }
                ok
            };
            if !remaining.iter().any(&filter) {
                continue;
            }
            if self.aria_disabled(opt) {
                return Ok(V::str("error:optionnotenabled"));
            }
            chosen.push(opt);
            if multiple {
                remaining.retain(|w| !filter(w));
            } else {
                remaining.clear();
                break;
            }
        }
        if !remaining.is_empty() {
            return Ok(V::str("error:optionsnotfound"));
        }
        let all: Vec<usize> = options.clone();
        for o in all {
            let on = chosen.contains(&o);
            self.host_set(&Host::Element(o), "selected", V::Bool(on))?;
        }
        for ev in ["input", "change"] {
            self.fire_trusted(el, ev, true)?;
        }
        self.layout = None;
        Ok(V::array(
            chosen
                .into_iter()
                .map(|o| V::str(&self.element_value(o)))
                .collect(),
        ))
    }

    // ───────────────────────────── selectors ─────────────────────────────

    fn complex_css(&self, complexes: &V) -> R<String> {
        let mut out: Vec<String> = Vec::new();
        for cx in complexes.array_items().unwrap_or_default() {
            let simples = cx
                .own("simples")
                .and_then(|v| v.array_items())
                .unwrap_or_default();
            let mut buf = String::new();
            for (n, sm) in simples.iter().enumerate() {
                let sel = sm.own("selector").unwrap_or(V::Undef);
                let funcs = sel
                    .own("functions")
                    .and_then(|f| f.array_items())
                    .unwrap_or_default();
                buf.push_str(&sel.own("css").map(|c| s(&c)).unwrap_or_default());
                // Playwright lifts `:not() :is() :where() :has()` (and its own pseudo-classes) out of the CSS
                // string into `functions`. The standard ones are plain CSS again here; the rest are not run.
                for f in &funcs {
                    let name = f.own("name").map(|n| s(&n)).unwrap_or_default();
                    match name.as_str() {
                        "not" | "is" | "where" | "has" => {
                            let args = f.own("args").unwrap_or(V::Undef);
                            let inner = self.complex_css(&args)?;
                            buf.push_str(&format!(":{name}({inner})"));
                        }
                        // the implicit scope of a relative selector (`:has(> a)`) is the combinator that follows
                        "scope"
                            if sel.own("css").is_none()
                                || matches!(sel.own("css"), Some(V::Undef)) => {}
                        _ => {
                            return Err(Ctl::Unsupported(
                                "Playwright selector pseudo-functions (:has-text, :text, :visible, ...)"
                                    .into(),
                            ));
                        }
                    }
                }
                if n + 1 < simples.len() {
                    match sm.own("combinator").map(|c| s(&c)).as_deref() {
                        Some(c) if !c.is_empty() => {
                            buf.push(' ');
                            buf.push_str(c);
                            buf.push(' ');
                        }
                        _ => buf.push(' '),
                    }
                }
            }
            out.push(buf);
        }
        Ok(out.join(", "))
    }

    fn text_of(&self, idx: usize) -> (String, Vec<String>) {
        self.with_doc(|d| {
            let Some(e) = d.elements.get(idx) else {
                return (String::new(), Vec::new());
            };
            let tag = e.tag_name.to_ascii_lowercase();
            if tag == "input" && matches!(e.attr("type"), Some("submit" | "button")) {
                let v = e.attr("value").unwrap_or("").to_string();
                return (v.clone(), vec![v]);
            }
            let mut immediate = Vec::new();
            let mut cur = String::new();
            for c in &e.node.children {
                match c {
                    crate::dom::ChildRef::Text(t) => {
                        cur.push_str(d.nodes.get(*t).map_or("", |n| n.node_value.as_str()))
                    }
                    crate::dom::ChildRef::Element(_) => {
                        if !cur.is_empty() {
                            immediate.push(std::mem::take(&mut cur));
                        }
                    }
                }
            }
            if !cur.is_empty() {
                immediate.push(cur);
            }
            (super::host::text_content(d, idx), immediate)
        })
        .unwrap_or_default()
    }

    fn skip_for_text(&self, idx: usize) -> bool {
        self.with_doc(|d| {
            let Some(e) = d.elements.get(idx) else {
                return true;
            };
            if matches!(
                e.tag_name.to_ascii_lowercase().as_str(),
                "script" | "noscript" | "style"
            ) {
                return true;
            }
            let mut cur = Some(idx);
            while let Some(i) = cur {
                if d.elements
                    .get(i)
                    .is_some_and(|x| x.tag_name.eq_ignore_ascii_case("head"))
                {
                    return true;
                }
                cur = d.elements.get(i).and_then(|x| x.node.parent);
            }
            false
        })
        .unwrap_or(true)
    }

    fn text_query(&mut self, root: Option<usize>, body: &str, internal: bool) -> R<Vec<usize>> {
        let matcher = Text::parse(body, internal)
            .map_err(|e| self.stackless_error(&format!("Invalid text selector: {e}")))?;
        let mut all: Vec<usize> = Vec::new();
        if let Some(r) = root {
            all.push(r);
        }
        all.extend(self.query(root, "*", true)?);
        let mut out = Vec::new();
        let mut last_none: Option<usize> = None;
        for el in all {
            if matcher.is_lax() {
                if let Some(n) = last_none {
                    if self.is_descendant(el, n) {
                        continue;
                    }
                }
            }
            if self.skip_for_text(el) {
                last_none = Some(el);
                continue;
            }
            let (full, imm) = self.text_of(el);
            if !matcher.matches(&full, &imm) {
                last_none = Some(el);
                continue;
            }
            let child_match = self
                .with_doc(|d| crate::cdp::dom::element_children(d, el))
                .unwrap_or_default()
                .into_iter()
                .any(|c| {
                    let (f, i) = self.text_of(c);
                    matcher.matches(&f, &i)
                });
            if !child_match || (child_match && matcher.is_strict() && !internal) {
                out.push(el);
            }
        }
        Ok(out)
    }

    fn is_descendant(&self, el: usize, ancestor: usize) -> bool {
        self.with_doc(|d| {
            let mut cur = Some(el);
            while let Some(i) = cur {
                if i == ancestor {
                    return true;
                }
                cur = d.elements.get(i).and_then(|x| x.node.parent);
            }
            false
        })
        .unwrap_or(false)
    }

    fn role_query(&mut self, root: Option<usize>, body: &str) -> R<Vec<usize>> {
        // body: role[attr=value flag][attr]...
        let role_end = body.find('[').unwrap_or(body.len());
        let role = body[..role_end].trim().to_string();
        let mut name: Option<(Text, bool)> = None;
        let mut include_hidden = false;
        let mut want: Vec<(String, String)> = Vec::new();
        let mut rest = &body[role_end..];
        while let Some(open) = rest.find('[') {
            let Some(close) = rest[open..].find(']').map(|c| c + open) else {
                break;
            };
            let inner = &rest[open + 1..close];
            rest = &rest[close + 1..];
            let (k, v) = match inner.split_once('=') {
                Some((k, v)) => (k.trim().to_string(), v.trim().to_string()),
                None => (inner.trim().to_string(), "true".to_string()),
            };
            match k.as_str() {
                "name" => {
                    let exact = v.ends_with('s') && v.len() > 2 && v[..v.len() - 1].ends_with('"');
                    let quoted = if v.ends_with('i') || v.ends_with('s') {
                        &v[..v.len() - 1]
                    } else {
                        v.as_str()
                    };
                    let text = if let Ok(t) = serde_json::from_str::<String>(quoted.trim()) {
                        normalize_ws(&t)
                    } else if quoted.starts_with('/') {
                        let t = Text::parse(quoted, true).map_err(|e| self.stackless_error(&e))?;
                        name = Some((t, false));
                        continue;
                    } else {
                        normalize_ws(quoted)
                    };
                    name = Some((
                        if exact {
                            Text::Strict(text, true)
                        } else {
                            Text::Lax(text.to_lowercase())
                        },
                        false,
                    ));
                }
                "include-hidden" => include_hidden = v == "true",
                other => want.push((other.to_string(), v.trim_matches('"').to_string())),
            }
        }
        let tree = self
            .with_doc(|d| {
                let sheet = self.sheet_for(d);
                crate::a11y::ax_tree(d, &sheet)
            })
            .unwrap_or_default();
        let scope: Option<Vec<usize>> = root.map(|r| {
            let mut v = vec![r];
            self.with_doc(|d| d.walk_children(r, &mut |i, _| v.push(i)));
            v
        });
        let mut out = Vec::new();
        for n in tree {
            let Some(el) = n.el_idx else { continue };
            if n.role != role || (n.ignored && !include_hidden) {
                continue;
            }
            if let Some(sc) = &scope {
                if !sc.contains(&el) {
                    continue;
                }
            }
            if let Some((m, _)) = &name {
                if !m.matches(&n.name, std::slice::from_ref(&n.name)) {
                    continue;
                }
            }
            let mut ok = true;
            for (k, v) in &want {
                let prop = n.property(k);
                ok &= match (k.as_str(), prop) {
                    ("level", Some(crate::a11y::AxValue::Int(l))) => {
                        v.parse::<i64>().is_ok_and(|x| x == *l)
                    }
                    ("disabled" | "checked" | "selected" | "expanded" | "pressed", p) => {
                        let have = match p {
                            Some(crate::a11y::AxValue::Bool(b)) => b.to_string(),
                            Some(crate::a11y::AxValue::Token(t)) => t.clone(),
                            _ => "false".to_string(),
                        };
                        have == *v
                    }
                    _ => false,
                };
            }
            if ok {
                out.push(el);
            }
        }
        Ok(out)
    }

    /// Playwright's selector pipeline: every part narrows or replaces the current root set.
    pub(super) fn pw_query_all(&mut self, parsed: &V, root: Option<usize>) -> R<Vec<usize>> {
        if parsed
            .own("capture")
            .is_some_and(|c| !matches!(c, V::Undef))
        {
            return Err(Ctl::Unsupported(
                "selectors with a capture (`*css=`)".into(),
            ));
        }
        let parts = parsed
            .own("parts")
            .and_then(|p| p.array_items())
            .unwrap_or_default();
        let mut roots: Vec<Option<usize>> = vec![root];
        let mut current: Vec<usize> = Vec::new();
        let mut first = true;
        for part in parts {
            let name = part.own("name").map(|n| s(&n)).unwrap_or_default();
            let body = part.own("body").unwrap_or(V::Undef);
            let bs = s(&body);
            let mut next: Vec<usize> = Vec::new();
            let push_unique = |next: &mut Vec<usize>, v: Vec<usize>| {
                for i in v {
                    if !next.contains(&i) {
                        next.push(i);
                    }
                }
            };
            match name.as_str() {
                "nth" => {
                    let n: i64 = bs.parse().unwrap_or(0);
                    let idx = if n == -1 { current.len() as i64 - 1 } else { n };
                    if idx >= 0 {
                        if let Some(&v) = current.get(idx as usize) {
                            next.push(v);
                        }
                    }
                }
                "visible" => {
                    let want = bs != "false";
                    for &i in &current {
                        if self.is_visible(i) == want {
                            next.push(i);
                        }
                    }
                }
                "internal:and" => {
                    let inner = self.pw_query_all(&body.own("parsed").unwrap_or(V::Undef), root)?;
                    next = current
                        .iter()
                        .copied()
                        .filter(|i| inner.contains(i))
                        .collect();
                }
                "internal:or" => {
                    let inner = self.pw_query_all(&body.own("parsed").unwrap_or(V::Undef), root)?;
                    push_unique(&mut next, current.clone());
                    push_unique(&mut next, inner);
                    next.sort_unstable();
                }
                "internal:has" | "internal:has-not" => {
                    let inner_parsed = body.own("parsed").unwrap_or(V::Undef);
                    for &i in &current {
                        let found = !self.pw_query_all(&inner_parsed, Some(i))?.is_empty();
                        if found == (name == "internal:has") {
                            next.push(i);
                        }
                    }
                }
                "internal:chain" => {
                    let inner_parsed = body.own("parsed").unwrap_or(V::Undef);
                    for &i in &current {
                        let found = self.pw_query_all(&inner_parsed, Some(i))?;
                        push_unique(&mut next, found);
                    }
                }
                _ => {
                    let scopes: Vec<Option<usize>> = if first {
                        roots.clone()
                    } else {
                        current.iter().map(|&i| Some(i)).collect()
                    };
                    for sc in scopes {
                        let found = match name.as_str() {
                            "css" => {
                                let css = self.complex_css(&body)?;
                                self.query(sc, &css, true)?
                            }
                            "text" => self.text_query(sc, &bs, false)?,
                            "internal:text" => self.text_query(sc, &bs, true)?,
                            "internal:label" => {
                                let m =
                                    Text::parse(&bs, true).map_err(|e| self.stackless_error(&e))?;
                                let all = self.query(sc, "*", true)?;
                                let mut hits = Vec::new();
                                for el in all {
                                    let mut labels: Vec<String> = Vec::new();
                                    if let Some(al) =
                                        self.attr(el, "aria-label").filter(|l| !l.trim().is_empty())
                                    {
                                        labels.push(al);
                                    } else {
                                        for l in self.labels_of(el) {
                                            labels.push(self.text_of(l).0);
                                        }
                                    }
                                    if labels.iter().any(|l| m.matches(l, std::slice::from_ref(l)))
                                    {
                                        hits.push(el);
                                    }
                                }
                                hits
                            }
                            "id" | "data-testid" | "data-test-id" | "data-test" => self.query(
                                sc,
                                &format!(
                                    "[{name}={}]",
                                    serde_json::to_string(&bs).unwrap_or_default()
                                ),
                                true,
                            )?,
                            "internal:testid" | "internal:attr" => {
                                // body is an attribute selector such as `[data-testid="x"s]`
                                let css = bs.replace("\"s]", "\"]").replace("\"i]", "\" i]");
                                self.query(sc, &css, true)?
                            }
                            "role" | "internal:role" => self.role_query(sc, &bs)?,
                            other => {
                                return Err(Ctl::Unsupported(format!(
                                    "Playwright selector engine `{other}`"
                                )))
                            }
                        };
                        push_unique(&mut next, found);
                    }
                }
            }
            current = next;
            roots.clear();
            first = false;
        }
        if first {
            return Ok(Vec::new());
        }
        Ok(current)
    }
}
