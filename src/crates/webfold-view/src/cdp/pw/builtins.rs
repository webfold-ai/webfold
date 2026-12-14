//! Standard-library surface of the interpreted JavaScript subset: strings, arrays, numbers,
//! `Math`, `JSON`, `Object`, `Set`, `Map`, errors and regular expressions.

use super::eval::*;
use super::host::arg;
use super::objects::Found;
use super::stdlib::{parse_float, parse_int};
use super::value::*;
use std::rc::Rc;

pub(super) const GLOBALS: &[&str] = &[
    "Math",
    "JSON",
    "Object",
    "Array",
    "Number",
    "String",
    "Boolean",
    "Set",
    "Map",
    "Error",
    "AggregateError",
    "DOMException",
    "DataView",
    "EventTarget",
    "TypeError",
    "RangeError",
    "SyntaxError",
    "Promise",
    "Date",
    "RegExp",
    "XMLSerializer",
    "Event",
    "CustomEvent",
    "KeyboardEvent",
    "MouseEvent",
    "MessageEvent",
    "InputEvent",
    "FocusEvent",
    "PointerEvent",
    "parseInt",
    "parseFloat",
    "isNaN",
    "isFinite",
    "eval",
    "getComputedStyle",
    "Element",
    "HTMLElement",
    "Node",
    "Document",
    "Function",
    "Symbol",
    "BigInt",
    "URL",
    "WeakMap",
    "WeakSet",
    "HTMLInputElement",
    "HTMLSelectElement",
    "HTMLTextAreaElement",
    "HTMLLabelElement",
    "HTMLOptionElement",
    "HTMLOptGroupElement",
    "HTMLDivElement",
    "HTMLSpanElement",
    "HTMLParagraphElement",
    "HTMLHeadingElement",
    "HTMLTableElement",
    "HTMLTableRowElement",
    "HTMLTableCellElement",
    "HTMLTableSectionElement",
    "HTMLUListElement",
    "HTMLOListElement",
    "HTMLLIElement",
    "HTMLBodyElement",
    "HTMLHeadElement",
    "HTMLHtmlElement",
    "HTMLScriptElement",
    "HTMLStyleElement",
    "HTMLLinkElement",
    "HTMLMetaElement",
    "HTMLIFrameElement",
    "HTMLCanvasElement",
    "HTMLVideoElement",
    "HTMLAudioElement",
    "HTMLDialogElement",
    "HTMLDetailsElement",
    "HTMLFieldSetElement",
    "HTMLLegendElement",
    "HTMLProgressElement",
    "HTMLMeterElement",
    "HTMLTemplateElement",
    "HTMLSlotElement",
    "HTMLPreElement",
    "HTMLBRElement",
    "HTMLHRElement",
    "HTMLDataListElement",
    "HTMLOutputElement",
    "HTMLTitleElement",
    "HTMLBaseElement",
    "HTMLEmbedElement",
    "HTMLObjectElement",
    "HTMLSourceElement",
    "HTMLTrackElement",
    "HTMLMapElement",
    "HTMLAreaElement",
    "HTMLQuoteElement",
    "HTMLModElement",
    "HTMLMediaElement",
    "HTMLPictureElement",
    "SVGAElement",
    "SVGSVGElement",
    "SVGGraphicsElement",
    "SVGGElement",
    "SVGPathElement",
    "SVGCircleElement",
    "SVGRectElement",
    "SVGLineElement",
    "SVGEllipseElement",
    "SVGPolygonElement",
    "SVGPolylineElement",
    "SVGTextElement",
    "SVGUseElement",
    "SVGImageElement",
    "SVGDefsElement",
    "HTMLTimeElement",
    "HTMLDataElement",
    "HTMLMenuElement",
    "HTMLTableCaptionElement",
    "HTMLTableColElement",
    "ShadowRoot",
    "Text",
    "Comment",
    "CharacterData",
    "DocumentFragment",
    "Window",
    "SVGElement",
    "HTMLButtonElement",
    "HTMLAnchorElement",
    "HTMLFormElement",
    "HTMLImageElement",
    "IntersectionObserver",
    "URLSearchParams",
    "encodeURIComponent",
    "MutationObserver",
    "indexedDB",
    "IDBKeyRange",
    "DOMRect",
    "DOMRectReadOnly",
    "DOMPoint",
    "DOMPointReadOnly",
    "customElements",
    "NodeFilter",
    "DOMParser",
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float32Array",
    "Float16Array",
    "Float64Array",
    "BigInt64Array",
    "BigUint64Array",
    "ArrayBuffer",
    "TextEncoder",
    "TextDecoder",
    "crypto",
    "Blob",
    "File",
    "Intl",
    "CSS",
    "CSSStyleSheet",
    "DataTransfer",
    "Image",
    "Option",
    "FileReader",
    "AbortSignal",
    "encodeURI",
    "decodeURIComponent",
    "decodeURI",
    "escape",
    "unescape",
    "btoa",
    "atob",
    "structuredClone",
    "Proxy",
    "Reflect",
    "WeakRef",
    "Headers",
    "Response",
    "Request",
    "FormData",
    "AbortController",
    "XMLHttpRequest",
    "WebSocket",
    "EventSource",
];

/// Names that, read off a builtin value without being a data property, yield a bound method.
pub(super) const METHODS: &[&str] = &[
    "ok",
    "err",
    "readAsText",
    "readAsDataURL",
    "readAsArrayBuffer",
    "readAsBinaryString",
    "setDragImage",
    "clearData",
    "getData",
    "setData",
    "toSorted",
    "toReversed",
    "toSpliced",
    "with",
    "toLocaleString",
    "getInt8",
    "setInt8",
    "getUint8",
    "setUint8",
    "getInt16",
    "setInt16",
    "getUint16",
    "setUint16",
    "getInt32",
    "setInt32",
    "getUint32",
    "setUint32",
    "getFloat16",
    "setFloat16",
    "getFloat32",
    "setFloat32",
    "getFloat64",
    "setFloat64",
    "getBigInt64",
    "setBigInt64",
    "getBigUint64",
    "setBigUint64",
    "findLastIndex",
    "reduceRight",
    "copyWithin",
    "union",
    "intersection",
    "difference",
    "symmetricDifference",
    "isSubsetOf",
    "isSupersetOf",
    "isDisjointFrom",
    "withResolvers",
    "groupBy",
    "settle",
    "toWellFormed",
    "canParse",
    "createHTMLDocument",
    "hasFeature",
    "timeout",
    "any",
    "throwIfAborted",
    "match",
    "matchAll",
    "query",
    "put",
    "writeText",
    "readText",
    "read",
    "write",
    "replaceSync",
    "replace",
    "insertRule",
    "deleteRule",
    "getAll",
    "play",
    "pause",
    "finish",
    "cancel",
    "reverse",
    "updatePlaybackRate",
    "commitStyles",
    "persist",
    "requestClose",
    "registerProperty",
    "nextNode",
    "previousNode",
    "setStart",
    "setEnd",
    "setStartBefore",
    "setStartAfter",
    "setEndBefore",
    "setEndAfter",
    "selectNode",
    "selectNodeContents",
    "collapse",
    "cloneRange",
    "deleteContents",
    "insertNode",
    "surroundContents",
    "extractContents",
    "cloneContents",
    "encodeInto",
    "getPropertyValue",
    "initEvent",
    "initUIEvent",
    "initMouseEvent",
    "initKeyboardEvent",
    "initCustomEvent",
    "deleteDatabase",
    "databases",
    "cmp",
    "createObjectStore",
    "deleteObjectStore",
    "transaction",
    "objectStore",
    "commit",
    "put",
    "getKey",
    "getAllKeys",
    "count",
    "openCursor",
    "openKeyCursor",
    "createIndex",
    "deleteIndex",
    "index",
    "continue",
    "advance",
    "continuePrimaryKey",
    "update",
    "contains",
    "item",
    "dispatchEvent",
    "close",
    "digest",
    "importKey",
    "generateKey",
    "exportKey",
    "sign",
    "verify",
    "encrypt",
    "decrypt",
    "deriveBits",
    "deriveKey",
    "observe",
    "disconnect",
    "takeRecords",
    "parseFromString",
    "unobserve",
    "subarray",
    "encode",
    "encodeInto",
    "decode",
    "bytes",
    "format",
    "formatToParts",
    "compare",
    "select",
    "segment",
    "resolvedOptions",
    "push",
    "pop",
    "shift",
    "unshift",
    "slice",
    "splice",
    "concat",
    "join",
    "indexOf",
    "lastIndexOf",
    "includes",
    "map",
    "filter",
    "reduce",
    "forEach",
    "find",
    "findIndex",
    "findLast",
    "some",
    "every",
    "flat",
    "flatMap",
    "sort",
    "reverse",
    "keys",
    "values",
    "entries",
    "at",
    "fill",
    "toString",
    "charAt",
    "charCodeAt",
    "codePointAt",
    "startsWith",
    "endsWith",
    "trim",
    "trimStart",
    "trimEnd",
    "toLowerCase",
    "toUpperCase",
    "split",
    "replace",
    "replaceAll",
    "repeat",
    "padStart",
    "padEnd",
    "substring",
    "substr",
    "match",
    "matchAll",
    "search",
    "localeCompare",
    "normalize",
    "add",
    "has",
    "delete",
    "get",
    "set",
    "clear",
    "test",
    "exec",
    "toFixed",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toLocaleString",
    "call",
    "apply",
    "bind",
    "then",
    "catch",
    "finally",
    "valueOf",
    "toJSON",
    "toLowerCase",
    "text",
    "json",
    "clone",
    "arrayBuffer",
    "blob",
    "open",
    "send",
    "setRequestHeader",
    "getResponseHeader",
    "getAllResponseHeaders",
    "overrideMimeType",
    "abort",
    "getSetCookie",
    "addEventListener",
    "removeEventListener",
    "getTime",
    "getFullYear",
    "getMonth",
    "getDate",
    "getDay",
    "getHours",
    "getMinutes",
    "getSeconds",
    "getMilliseconds",
    "getUTCFullYear",
    "getUTCMonth",
    "getUTCDate",
    "getUTCDay",
    "getUTCHours",
    "getUTCMinutes",
    "getUTCSeconds",
    "getUTCMilliseconds",
    "getTimezoneOffset",
    "toISOString",
    "toDateString",
    "toTimeString",
    "toUTCString",
    "toLocaleDateString",
    "toLocaleTimeString",
    "toLocaleString",
    "setTime",
    "setFullYear",
    "setMonth",
    "setDate",
    "setHours",
    "setMinutes",
    "setSeconds",
    "setMilliseconds",
    "getAll",
    "append",
    "preventDefault",
    "waitUntil",
    "respondWith",
    "skipWaiting",
    "claim",
    "matchAll",
    "getRegistration",
    "getRegistrations",
    "unregister",
    "startMessages",
    "subscribe",
    "getSubscription",
    "permissionState",
    "unsubscribe",
    "getTags",
    "showNotification",
    "getNotifications",
    "postMessage",
    "stopPropagation",
    "stopImmediatePropagation",
    "composedPath",
];

/// Longest array the interpreter will build or resize to (elements). Larger requests are a
/// `RangeError`, as when V8 refuses an invalid length; the cap keeps an interpreted function
/// from allocating the server's memory.
pub(super) const MAX_ARRAY_LEN: usize = 1 << 22;
/// Longest string the interpreter will build (characters).
pub(super) const MAX_STRING_LEN: usize = 1 << 24;

/// The element an SVG interface names (`SVGAElement` is `<a>` in the SVG namespace); `""` for `SVGGraphicsElement`, which
/// any SVG element of the graphics kind (here: any SVG element) is an instance of.
pub(super) fn svg_interface_tag(name: &str) -> Option<&'static str> {
    Some(match name {
        "SVGGraphicsElement" => "",
        "SVGAElement" => "a",
        "SVGSVGElement" => "svg",
        "SVGGElement" => "g",
        "SVGPathElement" => "path",
        "SVGCircleElement" => "circle",
        "SVGRectElement" => "rect",
        "SVGLineElement" => "line",
        "SVGEllipseElement" => "ellipse",
        "SVGPolygonElement" => "polygon",
        "SVGPolylineElement" => "polyline",
        "SVGTextElement" => "text",
        "SVGUseElement" => "use",
        "SVGImageElement" => "image",
        "SVGDefsElement" => "defs",
        _ => return None,
    })
}

pub(super) fn html_interface_tags(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "HTMLOptGroupElement" => &["optgroup"],
        "HTMLDivElement" => &["div"],
        "HTMLSpanElement" => &["span"],
        "HTMLParagraphElement" => &["p"],
        "HTMLHeadingElement" => &["h1", "h2", "h3", "h4", "h5", "h6"],
        "HTMLTableElement" => &["table"],
        "HTMLTableRowElement" => &["tr"],
        "HTMLTableCellElement" => &["td", "th"],
        "HTMLTableSectionElement" => &["thead", "tbody", "tfoot"],
        "HTMLUListElement" => &["ul"],
        "HTMLOListElement" => &["ol"],
        "HTMLLIElement" => &["li"],
        "HTMLBodyElement" => &["body"],
        "HTMLHeadElement" => &["head"],
        "HTMLHtmlElement" => &["html"],
        "HTMLScriptElement" => &["script"],
        "HTMLStyleElement" => &["style"],
        "HTMLLinkElement" => &["link"],
        "HTMLMetaElement" => &["meta"],
        "HTMLIFrameElement" => &["iframe"],
        "HTMLCanvasElement" => &["canvas"],
        "HTMLMediaElement" => &["audio", "video"],
        "HTMLPictureElement" => &["picture"],
        "HTMLVideoElement" => &["video"],
        "HTMLAudioElement" => &["audio"],
        "HTMLDialogElement" => &["dialog"],
        "HTMLDetailsElement" => &["details"],
        "HTMLFieldSetElement" => &["fieldset"],
        "HTMLLegendElement" => &["legend"],
        "HTMLProgressElement" => &["progress"],
        "HTMLMeterElement" => &["meter"],
        "HTMLTemplateElement" => &["template"],
        "HTMLSlotElement" => &["slot"],
        "HTMLPreElement" => &["pre"],
        "HTMLBRElement" => &["br"],
        "HTMLHRElement" => &["hr"],
        "HTMLDataListElement" => &["datalist"],
        "HTMLOutputElement" => &["output"],
        "HTMLTitleElement" => &["title"],
        "HTMLBaseElement" => &["base"],
        "HTMLEmbedElement" => &["embed"],
        "HTMLObjectElement" => &["object"],
        "HTMLSourceElement" => &["source"],
        "HTMLTrackElement" => &["track"],
        "HTMLMapElement" => &["map"],
        "HTMLAreaElement" => &["area"],
        "HTMLQuoteElement" => &["blockquote", "q"],
        "HTMLModElement" => &["ins", "del"],
        "HTMLTimeElement" => &["time"],
        "HTMLDataElement" => &["data"],
        "HTMLMenuElement" => &["menu"],
        "HTMLTableCaptionElement" => &["caption"],
        "HTMLTableColElement" => &["col", "colgroup"],
        _ => return None,
    })
}

impl Interp<'_> {
    /// Validate an array length coming from script: a finite whole number in `0..=MAX_ARRAY_LEN`.
    pub(super) fn array_len(&self, n: f64) -> R<usize> {
        if !n.is_finite() || n < 0.0 || n.fract() != 0.0 || n > MAX_ARRAY_LEN as f64 {
            return throw(self, "RangeError", "Invalid array length");
        }
        Ok(n as usize)
    }

    pub(super) fn check_string_len(&self, len: usize) -> R<()> {
        if len > MAX_STRING_LEN {
            return throw(self, "RangeError", "Invalid string length");
        }
        Ok(())
    }

    pub(super) fn global_ident(&mut self, n: &str) -> R {
        Ok(match n {
            "undefined" => V::Undef,
            "NaN" => V::Num(f64::NAN),
            "Infinity" => V::Num(f64::INFINITY),
            "globalThis" | "window" | "self" | "frames" => V::host(Host::Window),
            "top" | "parent" => self.frame_relative(n),
            "document" => V::host(Host::Document),
            "console" => V::host(Host::Console),
            "location" => V::host(Host::Location),
            "navigator" => V::host(Host::Navigator),
            "performance" => V::host(Host::Performance),
            "history" => V::host(Host::History),
            "screen" => V::host(Host::Window),
            "localStorage" => V::host(Host::Storage(true)),
            "sessionStorage" => V::host(Host::Storage(false)),
            _ => match GLOBALS.iter().find(|g| **g == n) {
                Some(g) => self.intrinsic_ctor(g),
                None => {
                    // bare window properties (`innerWidth`, `scrollY`, ...)
                    let w = V::host(Host::Window);
                    if matches!(
                        n,
                        "innerWidth"
                            | "innerHeight"
                            | "outerWidth"
                            | "outerHeight"
                            | "devicePixelRatio"
                            | "scrollX"
                            | "scrollY"
                            | "pageXOffset"
                            | "pageYOffset"
                            | "matchMedia"
                    ) {
                        return self.get_member(&w, n);
                    }
                    if matches!(
                        n,
                        "setTimeout"
                            | "setInterval"
                            | "clearTimeout"
                            | "clearInterval"
                            | "requestAnimationFrame"
                            | "cancelAnimationFrame"
                            | "requestIdleCallback"
                            | "queueMicrotask"
                            | "alert"
                            | "confirm"
                            | "prompt"
                            | "fetch"
                            | "open"
                            | "addEventListener"
                            | "removeEventListener"
                            | "dispatchEvent"
                            | "getComputedStyle"
                            | "matchMedia"
                            | "scrollTo"
                            | "scrollBy"
                            | "getSelection"
                    ) {
                        return Ok(V::Obj(Obj::new(Kind::Bound(w, Rc::from(n)))));
                    }
                    if n == "caches" {
                        return Ok(self.caches_object());
                    }
                    if matches!(n, "ResizeObserver" | "WebSocket" | "Worker") {
                        return Err(Ctl::Unsupported(format!(
                            "{n}: observers and network are not available to interpreted functions"
                        )));
                    }
                    if self.engine.page_has_binding(self.env.page, n) {
                        return Ok(V::Obj(Obj::new(Kind::Bound(w, Rc::from(n)))));
                    }
                    return throw(self, "ReferenceError", &format!("{n} is not defined"));
                }
            },
        })
    }

    /// Indirect eval: a non-string argument is returned as is; a string runs in the global scope.
    pub(super) fn indirect_eval(&mut self, a: &V) -> R {
        let V::Str(_) = a else { return Ok(a.clone()) };
        let src = self.to_str(a)?;
        let scope = self.global.clone();
        // the page script this text is, when `eval_script` runs one (0 for every other eval)
        let script = self.take_pending_script();
        let (parsed, spans) =
            super::coverage::with_script(script, || super::parse::parse_expression(&src));
        if let Ok(expr) = parsed {
            self.cover_script(script, spans);
            return self.eval(&expr, &scope);
        }
        let (parsed, spans) =
            super::coverage::with_script(script, || super::parse::parse_program(&src));
        match parsed {
            Ok(program) => {
                self.cover_script(script, spans);
                self.run_script(&program, &scope)
            }
            Err(e) => {
                self.w().script_log.push((src.clone(), false));
                let msg = e
                    .strip_prefix(super::lex::SYNTAX_ERROR)
                    .map_or(e.clone(), str::to_string);
                super::eval::throw(self, "SyntaxError", &msg)
            }
        }
    }

    pub(super) fn instance_of(&mut self, a: &V, b: &V) -> bool {
        if matches!(b, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Func(_) | Kind::BoundFn(..)))
        {
            return self.instance_of_user(a, b).unwrap_or(false);
        }
        let Some(Host::Global(name)) = b.host_kind() else {
            return false;
        };
        // an SVG, MathML or XML element is an `Element` but not an `HTMLElement`
        if let (Some(Host::Element(i)), "HTMLElement") = (a.host_kind(), name) {
            if !self.is_fragment(i)
                && !self
                    .with_doc(|d| d.elements.get(i).is_some_and(|e| e.is_html()))
                    .unwrap_or(true)
            {
                return false;
            }
        }
        if self.chain_has_builtin(a, name) {
            return true;
        }
        let V::Obj(o) = a else { return false };
        let k = o.kind.borrow();
        match (&*k, name) {
            (Kind::Error, "Error") => true,
            (Kind::Error, "DOMException") => a.own("%domexc").is_some(),
            (Kind::Error, n) => a
                .own("name")
                .is_some_and(|v| matches!(&v, V::Str(s) if &**s == n)),
            (Kind::Array(_), "Array" | "Object") => true,
            (Kind::Typed(v), n) => n == "Object" || v.elem.name() == n,
            (Kind::DataView(_), n) => n == "DataView" || n == "Object",
            (Kind::ArrayBuffer(_), n) => n == "ArrayBuffer" || n == "Object",
            (Kind::Set(_), "Set" | "Object") => true,
            (Kind::Map(_), "Map" | "Object") => true,
            (Kind::Regex(..), "RegExp" | "Object") => true,
            (Kind::Func(_) | Kind::Bound(..), "Function" | "Object") => true,
            (Kind::Plain, "Object") => true,
            (Kind::Host(h), n) => match (h, n) {
                (Host::Element(i), "DocumentFragment") => self.is_fragment(*i),
                (Host::Element(i), "Element" | "HTMLElement") if self.is_fragment(*i) => false,
                (Host::Element(i), "HTMLElement") => self
                    .with_doc(|d| d.elements.get(*i).is_some_and(|e| e.is_html()))
                    .unwrap_or(true),
                (Host::Element(_), "Element" | "Node" | "Object") => true,
                (Host::Element(i), "HTMLInputElement") => self.tag_is(*i, "input"),
                (Host::Element(i), "HTMLSelectElement") => self.tag_is(*i, "select"),
                (Host::Element(i), "HTMLTextAreaElement") => self.tag_is(*i, "textarea"),
                (Host::Element(i), "HTMLLabelElement") => self.tag_is(*i, "label"),
                (Host::Element(i), "HTMLButtonElement") => self.tag_is(*i, "button"),
                (Host::Element(i), "HTMLAnchorElement") => self.tag_is(*i, "a"),
                (Host::Element(i), "HTMLFormElement") => self.tag_is(*i, "form"),
                (Host::Element(i), "HTMLImageElement") => self.tag_is(*i, "img"),
                (Host::Element(i), n) if svg_interface_tag(n).is_some() => {
                    let want = svg_interface_tag(n).unwrap_or("");
                    self.with_doc(|d| {
                        d.elements.get(*i).is_some_and(|e| {
                            e.namespace_uri.as_deref() == Some(crate::dom::SVG_NS)
                                && (want.is_empty() || e.tag_name.eq_ignore_ascii_case(want))
                        })
                    })
                    .unwrap_or(false)
                }
                (Host::Element(i), "SVGElement") => self
                    .with_doc(|d| d.elements.get(*i).and_then(|e| e.namespace_uri.clone()))
                    .flatten()
                    .is_some_and(|u| u == crate::dom::SVG_NS),
                (Host::Element(i), "HTMLOptionElement") => self.tag_is(*i, "option"),
                (Host::Element(i), n) if html_interface_tags(n).is_some() => html_interface_tags(n)
                    .unwrap_or(&[])
                    .iter()
                    .any(|t| self.tag_is(*i, t)),
                (Host::TextNode(t), "Text") => !self.text_is_comment(*t),
                (Host::TextNode(t), "Comment") => self.text_is_comment(*t),
                (Host::TextNode(_), "Node" | "CharacterData" | "Object") => true,
                (Host::Document, "Document" | "Node" | "Object") => true,
                (Host::Window, "Window" | "Object") => true,
                _ => false,
            },
            _ => false,
        }
    }

    fn text_is_comment(&self, t: usize) -> bool {
        self.engine
            .with_document(self.env.page, |d| {
                d.nodes
                    .get(t)
                    .is_some_and(|n| n.node_type == crate::dom::NodeType::Comment)
            })
            .unwrap_or(false)
    }

    fn tag_is(&self, idx: usize, tag: &str) -> bool {
        self.engine
            .with_document(self.env.page, |d| {
                d.elements
                    .get(idx)
                    .is_some_and(|e| e.tag_name.eq_ignore_ascii_case(tag))
            })
            .unwrap_or(false)
    }

    pub(super) fn construct(&mut self, c: &V, args: Vec<V>) -> R {
        if let V::Obj(o) = c {
            let bound = match &*o.kind.borrow() {
                Kind::Bound(t, n) if matches!(t.host_kind(), Some(Host::PuppeteerUtil)) => {
                    Some(n.clone())
                }
                _ => None,
            };
            if let Some(n) = bound {
                return self.puppeteer_construct(&n, &args);
            }
        }
        let Some(Host::Global(name)) = c.host_kind() else {
            if let V::Obj(o) = c {
                let proxy = match &*o.kind.borrow() {
                    Kind::Proxy(t, h) => Some((t.clone(), h.clone())),
                    _ => None,
                };
                if let Some((t, h)) = proxy {
                    let trap = self.find_data(&h, "construct").unwrap_or(V::Undef);
                    if trap.is_function() {
                        return self.call(&trap, h, vec![t, V::array(args), c.clone()]);
                    }
                    return self.construct(&t, args);
                }
                let bound = match &*o.kind.borrow() {
                    Kind::BoundFn(t, _, a) => Some((t.clone(), a.clone())),
                    _ => None,
                };
                if let Some((t, mut bargs)) = bound {
                    bargs.extend(args);
                    return self.construct(&t, bargs);
                }
                if matches!(&*o.kind.borrow(), Kind::Func(_)) {
                    return self.construct_user(c, args);
                }
            }
            return self.type_error("value is not a constructor");
        };
        match name {
            "Set" => {
                let mut items: Vec<V> = Vec::new();
                if let Some(src) = args.first().filter(|v| !v.is_nullish()) {
                    for v in self.iterate(src)? {
                        if !items.iter().any(|x| same_value_zero(x, &v)) {
                            items.push(v);
                        }
                    }
                }
                Ok(V::Obj(Obj::new(Kind::Set(items))))
            }
            "Map" => {
                let mut items: Vec<(V, V)> = Vec::new();
                if let Some(src) = args.first().filter(|v| !v.is_nullish()) {
                    for pair in self.iterate(src)? {
                        let kv = self.iterate(&pair)?;
                        items.push((arg(&kv, 0), arg(&kv, 1)));
                    }
                }
                Ok(V::Obj(Obj::new(Kind::Map(items))))
            }
            "Error" | "TypeError" | "RangeError" | "SyntaxError" | "AggregateError" => {
                self.error_construct(name, &args)
            }
            "Array" => match args.as_slice() {
                [V::Num(n)] => Ok(V::array(vec![V::Undef; self.array_len(*n)?])),
                _ => Ok(V::array(args)),
            },
            "Object" => Ok(match args.first() {
                Some(V::BigInt(b)) => super::bigint_builtins::bigint_wrapper(b),
                _ => V::object(vec![]),
            }),
            "BigInt" => self.type_error("BigInt is not a constructor"),
            "RegExp" => {
                let first = arg(&args, 0);
                let (src, own_flags) = match first.own("source") {
                    Some(V::Str(src)) if Self::regex_of(&first).is_some() => (
                        src.to_string(),
                        first.own("flags").and_then(|f| {
                            if let V::Str(f) = f {
                                Some(f.to_string())
                            } else {
                                None
                            }
                        }),
                    ),
                    _ => (
                        if matches!(first, V::Undef) {
                            String::new()
                        } else {
                            self.to_str(&first)?
                        },
                        None,
                    ),
                };
                let flags = match args.get(1) {
                    Some(f) if !matches!(f, V::Undef) => self.to_str(f)?,
                    _ => own_flags.unwrap_or_default(),
                };
                self.make_regex(&src, &flags)
            }
            "XMLSerializer" => Ok(V::host(Host::Global("XMLSerializer"))),
            "IntersectionObserver" => Ok(V::object(vec![("%io_cb", arg(&args, 0))])),
            "Promise" => {
                let executor = arg(&args, 0);
                self.construct_promise(&executor)
            }
            "Date" => self.construct_date(&args),
            n if super::webobjs::TYPED.contains(&n) => self.construct_typed(n, &args),
            "ArrayBuffer" => self.construct_array_buffer(&args),
            "DataView" => self.construct_dataview(&args),
            "Number" | "String" | "Boolean" => self.construct_wrapper(name, &args),
            "EventTarget" => Ok(self.construct_event_target()),
            "DOMException" => self.construct_dom_exception(&args),
            "TextEncoder" | "TextDecoder" => self.construct_text_codec(name, &args),
            "DOMRect" | "DOMRectReadOnly" => self.construct_dom_rect(&args),
            "DOMPoint" | "DOMPointReadOnly" => self.construct_dom_point(&args),
            "MutationObserver" => self.construct_mutation_observer(arg(&args, 0)),
            "DOMParser" => Ok(V::object(vec![("%domparser", V::Bool(true))])),
            "Blob" | "File" => self.construct_blob(name, &args),
            "Function" => self.construct_function(&args),
            n if n.starts_with("Intl.") => self.construct_intl(&n[5..], &args),
            "Proxy" => Ok(V::Obj(Obj::new(Kind::Proxy(arg(&args, 0), arg(&args, 1))))),
            "WeakMap" => Ok(super::intrinsics::weak(Kind::Map(Vec::new()))),
            "WeakSet" => Ok(super::intrinsics::weak(Kind::Set(Vec::new()))),
            "WeakRef" => Ok(V::object(vec![("%weakref", arg(&args, 0))])),
            "CSSStyleSheet" => self.construct_stylesheet(&args),
            "DataTransfer" => Ok(self.construct_data_transfer()),
            "Image" => {
                let el = self.create_element_node("img");
                if let Some(Host::Element(i)) = el.host_kind() {
                    for (k, a) in ["width", "height"].iter().zip(args.iter()) {
                        let n = self.to_num(a)?;
                        self.set_attr(i, k, Some(num_to_string(n)));
                    }
                }
                Ok(el)
            }
            "Option" => {
                let el = self.create_element_node("option");
                if let Some(Host::Element(i)) = el.host_kind() {
                    let text = match args.first() {
                        Some(t) if !matches!(t, V::Undef) => self.to_str(t)?,
                        _ => String::new(),
                    };
                    self.element_set(i, "textContent", V::str(&text))?;
                    if let Some(v) = args.get(1).filter(|v| !matches!(v, V::Undef)) {
                        let v = self.to_str(v)?;
                        self.set_attr(i, "value", Some(v));
                    }
                    if args.get(2).is_some_and(V::truthy) {
                        self.set_attr(i, "selected", Some(String::new()));
                    }
                    // the fourth argument is the option's selectedness, apart from `defaultSelected`
                    if args.len() > 3 {
                        let on = args[3].truthy();
                        self.mutate(|d| {
                            if let Some(e) = d.elements.get_mut(i) {
                                e.set_control_selected(on);
                            }
                        });
                    }
                }
                Ok(el)
            }
            "FileReader" => Ok(self.construct_file_reader()),
            "Headers" => {
                let pairs = self.headers_from_init(&arg(&args, 0))?;
                Ok(self.make_headers(&pairs))
            }
            "Response" => self.construct_response(&args),
            "Request" => self.construct_request(&args),
            "FormData" => self.construct_formdata(&arg(&args, 0)),
            "AbortController" => Ok(self.construct_abort_controller()),
            "XMLHttpRequest" => Ok(self.construct_xhr()),
            "WebSocket" => self.construct_websocket(&args),
            "EventSource" => self.construct_eventsource(&args),
            "URL" => self.construct_url(&args),
            "URLSearchParams" => self.construct_usp(&arg(&args, 0)),
            "Event" | "CustomEvent" | "KeyboardEvent" | "MouseEvent" | "MessageEvent"
            | "InputEvent" | "FocusEvent" | "PointerEvent" => {
                let ty = self.to_str(&arg(&args, 0))?;
                let init = arg(&args, 1);
                let flag = |k: &str| init.own(k).is_some_and(|v| v.truthy());
                let mut extra: Vec<(String, V)> = Vec::new();
                if matches!(init, V::Obj(_)) {
                    for (k, v) in self.own_entries(&init) {
                        if !matches!(k.as_str(), "bubbles" | "cancelable" | "composed") {
                            extra.push((k, v));
                        }
                    }
                }
                if name == "CustomEvent" && !extra.iter().any(|(k, _)| k == "detail") {
                    extra.push(("detail".into(), V::Null));
                }
                let e = self.make_event(&ty, flag("bubbles"), flag("cancelable"), extra);
                e.set_own("composed", V::Bool(flag("composed")));
                Ok(e)
            }
            other => Err(Ctl::Unsupported(format!("new {other}(...)"))),
        }
    }

    /// Calling a global as a function: `String(x)`, `Number(x)`, `Boolean(x)`, `parseInt(...)`.
    pub(super) fn call_global(&mut self, name: &str, args: Vec<V>) -> R {
        let a = arg(&args, 0);
        if super::webobjs::TYPED.contains(&name) || matches!(name, "ArrayBuffer" | "DataView") {
            return throw(
                self,
                "TypeError",
                &format!("Constructor {name} requires 'new'"),
            );
        }
        match name {
            "String" => Ok(V::str(&if args.is_empty() {
                String::new()
            } else {
                self.to_str(&a)?
            })),
            "Number" => Ok(V::Num(if args.is_empty() {
                0.0
            } else {
                self.number_value(&a)?
            })),
            "BigInt" => self.bigint_call(&args),
            "Object" => self.object_call(&args),
            "Boolean" => Ok(V::Bool(a.truthy())),
            "parseInt" => {
                let s = self.to_str(&a)?;
                let radix = match args.get(1) {
                    Some(r) => self.to_num(r)? as u32,
                    None => 10,
                };
                Ok(V::Num(parse_int(&s, radix)))
            }
            "parseFloat" => {
                let s = self.to_str(&a)?;
                Ok(V::Num(parse_float(&s)))
            }
            "isNaN" => Ok(V::Bool(self.to_num(&a)?.is_nan())),
            "isFinite" => Ok(V::Bool(self.to_num(&a)?.is_finite())),
            // Indirect eval: a non-string argument is returned as is; a string runs in the global scope.
            "eval" => self.indirect_eval(&a),
            "Array" | "Set" | "Map" | "Promise" | "RegExp" | "Headers" | "Request" | "Response"
            | "URL" | "URLSearchParams" | "Blob"
                if name == "Array" || name == "RegExp" =>
            {
                self.construct(
                    &V::host(Host::Global(
                        GLOBALS
                            .iter()
                            .find(|g| **g == name)
                            .copied()
                            .unwrap_or("Array"),
                    )),
                    args,
                )
            }
            "Error" | "TypeError" | "RangeError" | "SyntaxError" | "AggregateError" => self
                .construct(
                    &V::host(Host::Global(
                        GLOBALS
                            .iter()
                            .find(|g| **g == name)
                            .copied()
                            .unwrap_or("Error"),
                    )),
                    args,
                ),
            "getComputedStyle" => match a.element() {
                Some(i) if matches!(args.get(1), Some(V::Str(p)) if p.starts_with(':')) => {
                    let p = self.to_str(&arg(&args, 1))?;
                    Ok(self.pseudo_element_style(i, &p))
                }
                Some(i) => {
                    // the computed style: the same host object as `el.style`, marked so it reads computed values
                    let s = V::host(Host::Style(i));
                    s.set_own("%computed", V::Bool(true));
                    Ok(s)
                }
                None => self.type_error("getComputedStyle needs an element"),
            },
            "encodeURIComponent" | "encodeURI" | "decodeURIComponent" | "decodeURI" | "escape"
            | "unescape" | "btoa" | "atob" | "structuredClone" => {
                Ok(self.call_global_fn(name, &args)?.unwrap_or(V::Undef))
            }
            "Symbol" => {
                let desc = match args.first() {
                    Some(v) if !matches!(v, V::Undef) => self.to_str(v)?,
                    _ => String::new(),
                };
                Ok(self.new_symbol(&desc))
            }
            "Date" => Ok(self.date_string_now()),
            other => Err(Ctl::Unsupported(format!("call to {other}(...)"))),
        }
    }

    pub(super) fn get_member(&mut self, obj: &V, key: &str) -> R {
        if let Some(v) = self.primitive_user_get(obj, key)? {
            return Ok(v);
        }
        // `"x".constructor`, `(1).constructor`, `true.constructor`: the wrapper's constructor (deep-clone helpers read
        // `value.constructor.name`)
        if key == "constructor" {
            let wrapper = match obj {
                V::Str(_) => Some("String"),
                V::Num(_) => Some("Number"),
                V::Bool(_) => Some("Boolean"),
                V::BigInt(_) => Some("BigInt"),
                _ => None,
            };
            if let Some(w) = wrapper {
                return Ok(self.intrinsic_ctor(w));
            }
        }
        match obj {
            V::Undef | V::Null => self.type_error(&format!(
                "Cannot read properties of {} (reading '{key}')",
                if matches!(obj, V::Null) {
                    "null"
                } else {
                    "undefined"
                }
            )),
            // BigInt.prototype methods read as functions bound to the primitive
            V::BigInt(_) if matches!(key, "toString" | "valueOf" | "toLocaleString") => {
                Ok(V::Obj(Obj::new(Kind::Bound(obj.clone(), Rc::from(key)))))
            }
            V::BigInt(_) => Ok(V::Undef),
            V::Str(s) => {
                if key == "length" {
                    return Ok(V::Num(s.encode_utf16().count() as f64));
                }
                if key == super::objects::SYM_ITERATOR {
                    return Ok(V::Obj(Obj::new(Kind::Bound(
                        obj.clone(),
                        Rc::from("%iter"),
                    ))));
                }
                if let Ok(i) = key.parse::<usize>() {
                    return Ok(s
                        .chars()
                        .nth(i)
                        .map_or(V::Undef, |c| V::str(&c.to_string())));
                }
                Ok(Self::bound_if_method(obj, key))
            }
            V::Num(_) | V::Bool(_) => Ok(Self::bound_if_method(obj, key)),
            V::Obj(o) => {
                enum Special {
                    Proxy(V, V),
                    Arr(Option<V>),
                    Size(usize),
                    Host(Host),
                    FuncName,
                    None,
                }
                if key == super::objects::SYM_ITERATOR
                    && matches!(
                        &*o.kind.borrow(),
                        Kind::Array(_) | Kind::Typed(_) | Kind::Set(_) | Kind::Map(_)
                    )
                {
                    return Ok(V::Obj(Obj::new(Kind::Bound(
                        obj.clone(),
                        Rc::from("%iter"),
                    ))));
                }
                if key == "description" {
                    if let Kind::Symbol(_, d) = &*o.kind.borrow() {
                        return Ok(V::str(d));
                    }
                }
                if let Some(v) = self.bound_name_length(obj, key)? {
                    return Ok(v);
                }
                if key == "caller" && matches!(&*o.kind.borrow(), Kind::Func(_)) {
                    let pos = self.fn_stack.iter().rposition(|f| f.same_obj(obj));
                    return Ok(match pos {
                        Some(p) if p > 0 => self.fn_stack[p - 1].clone(),
                        _ => V::Null,
                    });
                }
                if let Some(v) = self.byte_prop(obj, key) {
                    return Ok(v);
                }
                let sp = match &*o.kind.borrow() {
                    Kind::Proxy(t, h) => Special::Proxy(t.clone(), h.clone()),
                    Kind::Array(a) => {
                        if key == "length" {
                            Special::Arr(Some(V::Num(a.len() as f64)))
                        } else if let Ok(i) = key.parse::<usize>() {
                            Special::Arr(Some(a.get(i).cloned().unwrap_or(V::Undef)))
                        } else if o.flags.get() & COLLECTION != 0
                            && matches!(key, "namedItem" | "item")
                        {
                            // an HTMLCollection's methods (`document.forms.namedItem`)
                            Special::Arr(Some(V::Obj(Obj::new(Kind::Bound(
                                obj.clone(),
                                Rc::from(key),
                            )))))
                        } else {
                            Special::Arr(None)
                        }
                    }
                    Kind::Set(a) if key == "size" => Special::Size(a.len()),
                    Kind::Map(a) if key == "size" => Special::Size(a.len()),
                    Kind::Host(h) => Special::Host(h.clone()),
                    Kind::Func(_) | Kind::Bound(..) | Kind::BoundFn(..) if key == "name" => {
                        Special::FuncName
                    }
                    _ => Special::None,
                };
                match sp {
                    Special::Proxy(t, h) => {
                        let trap = self.find_data(&h, "get").unwrap_or(V::Undef);
                        if trap.is_function() {
                            let k = if let Some(rest) = key.strip_prefix("@@") {
                                self.symbol_for_key(rest)
                            } else {
                                V::str(key)
                            };
                            return self.call(&trap, h, vec![t, k, obj.clone()]);
                        }
                        return self.get_member(&t, key);
                    }
                    Special::Arr(Some(v)) => return Ok(v),
                    Special::Size(n) => return Ok(V::Num(n as f64)),
                    Special::Host(h) => return self.host_get(&h, obj, key),
                    Special::FuncName => {
                        if let Some(v) = obj.own("name") {
                            return Ok(v);
                        }
                        let n = match &*o.kind.borrow() {
                            Kind::Func(c) => c.def.name.as_deref().unwrap_or("").to_string(),
                            _ => String::new(),
                        };
                        return Ok(V::str(&n));
                    }
                    Special::Arr(None) | Special::None => {}
                }
                // `F.prototype` of a function written in the page exists from the start
                if key == "prototype" && o.props.borrow().iter().all(|(k, _)| &**k != "prototype") {
                    if let Some(p) = self.function_prototype(obj) {
                        return Ok(p);
                    }
                }
                match self.find_prop(obj, key) {
                    Some(Found::Data(v)) => return Ok(v),
                    Some(Found::Accessor { get: Some(g), .. }) => {
                        return self.call(&g, obj.clone(), vec![])
                    }
                    Some(Found::Accessor { get: None, .. }) => return Ok(V::Undef),
                    None => {}
                }
                if key == "__proto__" {
                    return Ok(match self.proto_of(obj) {
                        Some(p) => p,
                        None => self
                            .object_static("getPrototypeOf", &[obj.clone()])?
                            .unwrap_or(V::Null),
                    });
                }
                if key == "constructor" {
                    if let Some(c) = self.builtin_constructor(obj) {
                        return Ok(c);
                    }
                }
                if matches!(key, "length") && matches!(&*o.kind.borrow(), Kind::Func(_)) {
                    if let Kind::Func(c) = &*o.kind.borrow() {
                        return Ok(V::Num(
                            c.def.params.iter().take_while(|(_, d)| d.is_none()).count() as f64,
                        ));
                    }
                }
                if let Some(f) = self.user_proto_lookup(obj, key)? {
                    return Ok(f);
                }
                // generators and pollers are plain data (so they survive in the handle
                // registry); their methods hang off marker properties
                if obj.own("%coro").is_some() {
                    if let Some(f) = self.coro_obj_get(obj, key) {
                        return Ok(f);
                    }
                }
                if obj.own("%gen_items").is_some() && key == "next" {
                    return Ok(V::Obj(Obj::new(Kind::Bound(
                        obj.clone(),
                        Rc::from("%gen_next"),
                    ))));
                }
                if obj.own("%gen_items").is_some() && key == "return" {
                    return Ok(V::Obj(Obj::new(Kind::Bound(
                        obj.clone(),
                        Rc::from("return"),
                    ))));
                }
                if obj.own("%domdoc").is_some()
                    && matches!(
                        key,
                        "getElementById"
                            | "querySelector"
                            | "querySelectorAll"
                            | "getElementsByTagName"
                            | "getElementsByClassName"
                    )
                {
                    return Ok(V::Obj(Obj::new(Kind::Bound(obj.clone(), Rc::from(key)))));
                }
                if obj.own("%tw").is_some()
                    && matches!(
                        key,
                        "nextNode"
                            | "previousNode"
                            | "parentNode"
                            | "firstChild"
                            | "lastChild"
                            | "nextSibling"
                            | "previousSibling"
                            | "detach"
                    )
                {
                    return Ok(V::Obj(Obj::new(Kind::Bound(
                        obj.clone(),
                        Rc::from(format!("%tw_{key}")),
                    ))));
                }
                if obj.own("%range").is_some()
                    && matches!(
                        key,
                        "setStart"
                            | "setEnd"
                            | "setStartBefore"
                            | "setStartAfter"
                            | "setEndBefore"
                            | "setEndAfter"
                            | "selectNode"
                            | "selectNodeContents"
                            | "collapse"
                            | "cloneRange"
                            | "toString"
                            | "getBoundingClientRect"
                            | "getClientRects"
                            | "detach"
                            | "deleteContents"
                            | "insertNode"
                            | "surroundContents"
                    )
                {
                    return Ok(V::Obj(Obj::new(Kind::Bound(
                        obj.clone(),
                        Rc::from(format!("%range_{key}")),
                    ))));
                }
                if obj.own("%poller").is_some() && matches!(key, "start" | "stop" | "result") {
                    return Ok(V::Obj(Obj::new(Kind::Bound(
                        obj.clone(),
                        Rc::from(format!("%poller_{key}")),
                    ))));
                }
                // A plain object has no `get` or `set` (they are Map and WeakMap methods): reading one is `undefined`, which
                // is what descriptor-checking code (`desc.set && desc.set.call(...)`) relies on
                if matches!(key, "get" | "set")
                    && matches!(&*o.kind.borrow(), Kind::Plain)
                    && !o.props.borrow().iter().any(|(k, _)| k.starts_with('%'))
                {
                    return Ok(V::Undef);
                }
                Ok(Self::bound_if_method(obj, key))
            }
        }
    }

    fn bound_if_method(this: &V, key: &str) -> V {
        if METHODS.contains(&key) {
            V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key))))
        } else {
            V::Undef
        }
    }

    pub(super) fn set_member(&mut self, obj: &V, key: &str, v: V) -> R<()> {
        let V::Obj(o) = obj else {
            return self.type_error(&format!("Cannot set properties of {}", obj.type_of()));
        };
        let host = match &*o.kind.borrow() {
            Kind::Host(h) => Some(h.clone()),
            _ => None,
        };
        if let Some(h) = host {
            if matches!(h, Host::Proto(_) | Host::Global(_)) {
                return self.set_prop(obj, key, v);
            }
            return self.host_set(&h, key, v);
        }
        let proxy = match &*o.kind.borrow() {
            Kind::Proxy(t, h) => Some((t.clone(), h.clone())),
            _ => None,
        };
        if let Some((t, h)) = proxy {
            let trap = self.find_data(&h, "set").unwrap_or(V::Undef);
            if trap.is_function() {
                let k = if let Some(rest) = key.strip_prefix("@@") {
                    self.symbol_for_key(rest)
                } else {
                    V::str(key)
                };
                self.call(&trap, h, vec![t, k, v, obj.clone()])?;
                return Ok(());
            }
            return self.set_member(&t, key, v);
        }
        if let Some(view) = super::typed_array::typed_view(obj) {
            if self.typed_store(&view, key, &v)? {
                return Ok(());
            }
        }
        let is_array = matches!(&*o.kind.borrow(), Kind::Array(_));
        if is_array {
            if let Ok(i) = key.parse::<usize>() {
                if i >= MAX_ARRAY_LEN {
                    return throw(self, "RangeError", "Invalid array length");
                }
                if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                    if a.len() <= i {
                        a.resize(i + 1, V::Undef);
                    }
                    a[i] = v;
                }
                return Ok(());
            }
            if key == "length" {
                let n = self.to_num(&v)?;
                let len = self.array_len(n)?;
                if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                    a.resize(len, V::Undef);
                }
                return Ok(());
            }
        }
        self.set_prop(obj, key, v)
    }

    /// `obj.constructor` for a value with no `constructor` property of its own.
    pub(super) fn builtin_constructor(&mut self, v: &V) -> Option<V> {
        let name: &'static str = match v {
            V::Str(_) => "String",
            V::Num(_) => "Number",
            V::Bool(_) => "Boolean",
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Array(_) => "Array",
                Kind::Func(_) | Kind::Bound(..) | Kind::BoundFn(..) => "Function",
                Kind::Set(_) => "Set",
                Kind::Map(_) => "Map",
                Kind::Regex(..) => "RegExp",
                Kind::Promise(_) => "Promise",
                Kind::Error => "Error",
                Kind::Plain if v.own("%date").is_some() => "Date",
                Kind::Plain => "Object",
                _ => return None,
            },
            _ => return None,
        };
        Some(V::host(Host::Global(name)))
    }

    // ─────────────────────────────── method dispatch ───────────────────────────────

    /// An array iterator over `items`: a materialized sequence that `next()` and spread walk.
    pub(super) fn items_iterator(items: Vec<V>) -> V {
        V::object(vec![
            ("%gen_items", V::array(items)),
            ("%gen_pos", V::Num(0.0)),
            ("%tag", V::str("Array Iterator")),
        ])
    }

    pub(super) fn builtin_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        if name == super::objects::SYM_ITERATOR && this.is_array() {
            let items = this.array_items().unwrap_or_default();
            return Ok(Some(Self::items_iterator(items)));
        }
        if name == "%iter" {
            let items = match this {
                V::Str(s) => s.chars().map(|c| V::str(&c.to_string())).collect(),
                _ => self.iterate(this)?,
            };
            return Ok(Some(V::object(vec![("%gen_items", V::array(items))])));
        }
        if name == "toString"
            && matches!(this, V::Obj(_))
            && this.host_kind().is_none()
            && !this.is_array()
            && super::typed_array::typed_view(this).is_none()
            && this.own("%bigint").is_none()
        {
            return Ok(Some(V::str(&self.to_str(this)?)));
        }
        if name == "call" || name == "apply" || name == "bind" {
            if this.is_function() {
                return self.function_method(this, name, args).map(Some);
            }
        }
        // Object.prototype, for every kind of object
        if matches!(this, V::Obj(_))
            && matches!(
                name,
                "hasOwnProperty" | "propertyIsEnumerable" | "isPrototypeOf"
            )
        {
            match name {
                "isPrototypeOf" => {
                    let mut cur = self.proto_of(&arg(args, 0));
                    while let Some(p) = cur {
                        if p.same_obj(this) {
                            return Ok(Some(V::Bool(true)));
                        }
                        cur = self.proto_of(&p);
                    }
                    return Ok(Some(V::Bool(false)));
                }
                _ => {
                    let k = self.to_prop_key(&arg(args, 0))?;
                    let own = self.has_own(this, &k) || self.host_has_own(this, &k);
                    return Ok(Some(V::Bool(own)));
                }
            }
        }
        match this {
            V::Str(s) => self.string_method(s, name, args),
            V::Num(n) => self.number_method(*n, name, args),
            V::BigInt(b) => self.bigint_method(b, name, args),
            V::Bool(b) if name == "toString" => Ok(Some(V::str(&b.to_string()))),
            V::Obj(_) if this.own("%bigint").is_some() => match this.own("%bigint") {
                Some(V::BigInt(b)) => self.bigint_method(&b, name, args),
                _ => Ok(None),
            },
            V::Obj(o) => {
                if let Some(r) = self.byte_method(this, name, args)? {
                    return Ok(Some(r));
                }
                enum K {
                    Coro,
                    Arr,
                    Set,
                    Map,
                    Regex,
                    Host(Host),
                    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
                    Promise(V),
                    Plain,
                }
                let k = match &*o.kind.borrow() {
                    Kind::Array(_) => K::Arr,
                    Kind::Set(_) => K::Set,
                    Kind::Map(_) => K::Map,
                    Kind::Regex(..) => K::Regex,
                    Kind::Host(h) => K::Host(h.clone()),
                    Kind::Promise(v) => K::Promise(v.clone()),
                    Kind::Coro(_) => K::Coro,
                    _ => K::Plain,
                };
                match k {
                    K::Coro => self.coro_native(this, name, args),
                    K::Arr => self.array_method(this, name, args),
                    K::Set => self.set_method(this, name, args),
                    K::Map => self.map_method(this, name, args),
                    K::Regex => self.regex_method(this, name, args),
                    K::Host(h) => self.host_method(&h, this, name, args),
                    K::Promise(_) => self.promise_method(this, name, args),
                    K::Plain
                        if this.own("%evt").is_some()
                            && matches!(
                                name,
                                "initEvent"
                                    | "initUIEvent"
                                    | "initMouseEvent"
                                    | "initKeyboardEvent"
                                    | "initCustomEvent"
                            ) =>
                    {
                        // (type, bubbles, cancelable, ...): the legacy way to fill in an event made by `createEvent`
                        if let Some(t) = args.first() {
                            this.set_own("type", t.clone());
                        }
                        if let Some(b) = args.get(1) {
                            this.set_own("bubbles", V::Bool(b.truthy()));
                        }
                        if let Some(c) = args.get(2) {
                            this.set_own("cancelable", V::Bool(c.truthy()));
                        }
                        if name == "initCustomEvent" {
                            this.set_own("detail", arg(args, 3));
                        }
                        if name == "initMouseEvent" {
                            for (i, k) in ["detail", "screenX", "screenY", "clientX", "clientY"]
                                .iter()
                                .enumerate()
                            {
                                if let Some(v) = args.get(4 + i) {
                                    this.set_own(k, v.clone());
                                }
                            }
                            for (i, k) in ["ctrlKey", "altKey", "shiftKey", "metaKey"]
                                .iter()
                                .enumerate()
                            {
                                if let Some(v) = args.get(9 + i) {
                                    this.set_own(k, V::Bool(v.truthy()));
                                }
                            }
                            if let Some(v) = args.get(12) {
                                this.set_own("button", v.clone());
                            }
                        }
                        Ok(Some(V::Undef))
                    }
                    K::Plain
                        if this.own("%evt").is_some()
                            && self.event_method(this, name, args).is_some() =>
                    {
                        Ok(Some(V::Undef))
                    }
                    K::Plain if name.starts_with("%comb_") => {
                        self.combinator_step(this, name, args)
                    }
                    K::Plain if this.own("%date").is_some() => self.date_method(this, name, args),
                    K::Plain
                        if this.own("%textenc").is_some() || this.own("%textdec").is_some() =>
                    {
                        self.text_codec_method(this, name, args)
                    }
                    K::Plain if name.starts_with("%tw_") => {
                        self.walker_method(this, &name[4..]).map(Some)
                    }
                    K::Plain if name.starts_with("%range_") => {
                        self.range_method(this, &name[7..], args).map(Some)
                    }
                    K::Plain
                        if this.own("%tw").is_some()
                            && matches!(
                                name,
                                "nextNode"
                                    | "previousNode"
                                    | "parentNode"
                                    | "firstChild"
                                    | "lastChild"
                                    | "nextSibling"
                                    | "previousSibling"
                                    | "detach"
                            ) =>
                    {
                        self.walker_method(this, name).map(Some)
                    }
                    K::Plain
                        if this.own("%range").is_some()
                            && matches!(
                                name,
                                "setStart"
                                    | "setEnd"
                                    | "setStartBefore"
                                    | "setStartAfter"
                                    | "setEndBefore"
                                    | "setEndAfter"
                                    | "selectNode"
                                    | "selectNodeContents"
                                    | "collapse"
                                    | "cloneRange"
                                    | "toString"
                                    | "getBoundingClientRect"
                                    | "getClientRects"
                                    | "detach"
                                    | "deleteContents"
                                    | "insertNode"
                                    | "surroundContents"
                                    | "extractContents"
                                    | "cloneContents"
                                    | "compareBoundaryPoints"
                                    | "isPointInRange"
                                    | "comparePoint"
                                    | "intersectsNode"
                            ) =>
                    {
                        self.range_method(this, name, args).map(Some)
                    }
                    K::Plain if this.own("%pseudostyle").is_some() => {
                        self.pseudo_style_method(this, name, args)
                    }
                    K::Plain if this.own("%idb").is_some() => self.idb_method(this, name, args),
                    K::Plain if this.own("%subtle").is_some() => self.subtle_method(name, args),
                    K::Plain if this.own("%dtitems").is_some() || this.own("%dt").is_some() => {
                        self.data_transfer_method(this, name, args)
                    }
                    K::Plain if this.own("%imgload").is_some() => self.image_settled(this, name),
                    K::Plain if this.own("%fr").is_some() => {
                        self.file_reader_method(this, name, args)
                    }
                    K::Plain if this.own("%caches").is_some() || this.own("%cache").is_some() => {
                        self.cache_method(this, name, args)
                    }
                    K::Plain if this.own("%clip").is_some() => {
                        self.clipboard_method(this, name, args)
                    }
                    K::Plain if this.own("%perm").is_some() => self.permissions_method(name, args),
                    K::Plain if this.own("%geo").is_some() => self.geolocation_method(name, args),
                    K::Plain if this.own("%sheet").is_some() => self.sheet_method(this, name, args),
                    K::Plain if this.own("%csm").is_some() => self.csm_method(this, name, args),
                    K::Plain if this.own("%anim").is_some() => self.anim_method(this, name, args),
                    K::Plain if this.own("%mo").is_some() => {
                        self.mutation_observer_method(this, name, args)
                    }
                    K::Plain if this.own("%domparser").is_some() && name == "parseFromString" => {
                        self.parse_from_string(args)
                    }
                    K::Plain if this.own("%impl").is_some() => match name {
                        "createHTMLDocument" => {
                            let title = match args.first() {
                                Some(t) if !matches!(t, V::Undef) => self.to_str(t)?,
                                _ => String::new(),
                            };
                            self.create_html_document(&title).map(Some)
                        }
                        "hasFeature" => Ok(Some(V::Bool(true))),
                        _ => Ok(None),
                    },
                    K::Plain
                        if this.own("%domdoc").is_some()
                            && matches!(
                                name,
                                "createElement"
                                    | "createElementNS"
                                    | "createTextNode"
                                    | "createDocumentFragment"
                                    | "createComment"
                            ) =>
                    {
                        let made = self.document_dom_method(name, args)?;
                        if let Some(Host::Element(i)) = made.as_ref().and_then(|m| m.host_kind()) {
                            self.set_expando(super::world::Tgt::Element(i), "%owner", this.clone());
                        }
                        Ok(made)
                    }
                    K::Plain if this.own("%domdoc").is_some() => {
                        let frag = this.own("%domdoc").unwrap_or(V::Undef);
                        if name == "getElementById" {
                            let id = self.to_str(&arg(args, 0))?;
                            return self
                                .call_method(
                                    &frag,
                                    "querySelector",
                                    vec![V::str(&format!("[id=\"{}\"]", id.replace('"', "\\\"")))],
                                )
                                .map(Some);
                        }
                        self.call_method(&frag, name, args.to_vec()).map(Some)
                    }
                    K::Plain if this.own("%blob").is_some() => self.blob_method(this, name, args),
                    K::Plain if this.own("%intl").is_some() => self.intl_method(this, name, args),
                    K::Plain if this.own("%hdrs").is_some() => {
                        self.headers_method(this, name, args)
                    }
                    K::Plain if this.own("%fd").is_some() => self.formdata_method(this, name, args),
                    K::Plain if this.own("%resp").is_some() => self.response_method(this, name),
                    K::Plain if this.own("%xhr").is_some() => self.xhr_method(this, name, args),
                    K::Plain if this.own("%ws").is_some() => self.live_method(this, name, args),
                    K::Plain if this.own("%swc").is_some() => self.swc_method(this, name, args),
                    K::Plain if this.own("%swreg").is_some() => self.swreg_method(this, name),
                    K::Plain if this.own("%clients").is_some() => self.clients_method(name),
                    K::Plain if this.own("%swclient").is_some() => self.swclient_method(name, args),
                    K::Plain
                        if this.own("%pushmgr").is_some()
                            || this.own("%syncmgr").is_some()
                            || this.own("%pushsub").is_some() =>
                    {
                        self.sw_manager_method(this, name, args)
                    }
                    K::Plain if this.own("%sw").is_some() && name == "postMessage" => {
                        self.sw_post_message(arg(args, 0))?;
                        Ok(Some(V::Undef))
                    }
                    K::Plain
                        if this.own("%abort_ctl").is_some() || this.own("%signal").is_some() =>
                    {
                        self.abort_method(this, name, args)
                    }
                    K::Plain if this.own("%et").is_some() => {
                        self.event_target_method(this, name, args)
                    }
                    K::Plain if this.own("%pres").is_some() => self.promise_settle_fn(this, args),
                    K::Plain if this.own("%abort_timer").is_some() && name == "fire" => {
                        let s = this.own("%abort_timer").unwrap_or(V::Undef);
                        let r = this.own("%reason");
                        self.abort_signal(&s, r)?;
                        Ok(Some(V::Undef))
                    }
                    K::Plain if this.own("%usp").is_some() => self.usp_method(this, name, args),
                    K::Plain
                        if this.own("%url").is_some() && matches!(name, "toString" | "toJSON") =>
                    {
                        self.url_method(this, name)
                    }
                    K::Plain if this.own("%io_cb").is_some() => match name {
                        "observe" => {
                            let target = arg(args, 0);
                            let entry = self.intersection_entry(&target);
                            let cb = this.own("%io_cb").unwrap_or(V::Undef);
                            self.call(&cb, V::Undef, vec![V::array(vec![entry]), this.clone()])?;
                            Ok(Some(V::Undef))
                        }
                        "disconnect" | "unobserve" => Ok(Some(V::Undef)),
                        _ => Ok(None),
                    },
                    K::Plain if this.own("%coro").is_some() => {
                        self.coro_obj_method(this, name, args)
                    }
                    K::Plain if name.starts_with("%ag_") => self.coro_native(this, name, args),
                    K::Plain if name == "next" && this.own("%gen_items").is_some() => {
                        self.builtin_method(this, "%gen_next", args)
                    }
                    K::Plain
                        if matches!(name, "start" | "stop" | "result")
                            && this.own("%poller").is_some() =>
                    {
                        self.poller_method(this, &format!("%poller_{name}"))
                    }
                    K::Plain if name.starts_with("%poller_") => self.poller_method(this, name),
                    K::Plain if name == "return" && this.own("%gen_items").is_some() => {
                        // the body has already run to completion (generators are materialized), so `return(v)`
                        // only ends the sequence: the rest of the items are skipped
                        let len = this
                            .own("%gen_items")
                            .and_then(|i| i.array_items())
                            .map_or(0, |i| i.len());
                        this.set_own("%gen_pos", V::Num(len as f64));
                        Ok(Some(V::object(vec![
                            ("value", arg(args, 0)),
                            ("done", V::Bool(true)),
                        ])))
                    }
                    K::Plain if name == "%gen_next" => {
                        let items = this
                            .own("%gen_items")
                            .and_then(|i| i.array_items())
                            .unwrap_or_default();
                        let pos = match this.own("%gen_pos") {
                            Some(V::Num(n)) => n as usize,
                            _ => 0,
                        };
                        let r = match items.get(pos) {
                            Some(v) => {
                                V::object(vec![("value", v.clone()), ("done", V::Bool(false))])
                            }
                            None => V::object(vec![("value", V::Undef), ("done", V::Bool(true))]),
                        };
                        this.set_own("%gen_pos", V::Num((pos + 1) as f64));
                        Ok(Some(r))
                    }
                    K::Plain => match name {
                        "hasOwnProperty" => {
                            let k = self.to_str(&arg(args, 0))?;
                            Ok(Some(V::Bool(this.own(&k).is_some())))
                        }
                        "valueOf" => Ok(Some(this.clone())),
                        "toJSON" => Ok(None),
                        _ => Ok(None),
                    },
                }
            }
            _ => Ok(None),
        }
    }

    fn intersection_entry(&mut self, target: &V) -> V {
        let (vw, vh) = self.env.viewport;
        let (sx, sy) = self.env.scroll;
        let rect = target.element().and_then(|i| self.rect_of(i));
        let (ratio, area) = match rect {
            Some(r) if r.w > 0 && r.h > 0 => {
                let ix = (r.x + r.w).min(sx + vw) - r.x.max(sx);
                let iy = (r.y + r.h).min(sy + vh) - r.y.max(sy);
                let inter = ix.max(0) * iy.max(0);
                (inter as f64 / (r.w * r.h) as f64, r.w * r.h)
            }
            _ => (0.0, 0),
        };
        V::object(vec![
            ("intersectionRatio", V::Num(ratio)),
            (
                "isIntersecting",
                V::Bool(ratio > 0.0 || (area == 0 && rect.is_some())),
            ),
            ("target", target.clone()),
        ])
    }

    fn function_method(&mut self, f: &V, name: &str, args: &[V]) -> R {
        // `[].map.call(list, fn)`: a method taken off an array/string literal runs on the new receiver
        if matches!(name, "call" | "apply") {
            let rebind = match f {
                V::Obj(o) => match &*o.kind.borrow() {
                    Kind::Bound(recv, m)
                        if (recv.is_array() && recv.host_kind().is_none())
                            || matches!(recv, V::Str(_)) =>
                    {
                        Some(m.to_string())
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some(m) = rebind {
                let new_this = arg(args, 0);
                let rest = if name == "call" {
                    args.iter().skip(1).cloned().collect()
                } else {
                    match args.get(1) {
                        Some(a) if !a.is_nullish() => self.iterate(a)?,
                        _ => Vec::new(),
                    }
                };
                let recv = if new_this.is_array() || matches!(new_this, V::Str(_)) {
                    new_this
                } else {
                    V::array(self.iterate(&new_this)?)
                };
                return self.call_method(&recv, &m, rest);
            }
        }
        match name {
            "call" => self.call(f, arg(args, 0), args.iter().skip(1).cloned().collect()),
            "apply" => {
                let list = match args.get(1) {
                    Some(a) if !a.is_nullish() => self.iterate(a)?,
                    _ => Vec::new(),
                };
                self.call(f, arg(args, 0), list)
            }
            "bind" => {
                let bound_this = arg(args, 0);
                let rest: Vec<V> = args.iter().skip(1).cloned().collect();
                Ok(V::Obj(Obj::new(Kind::BoundFn(f.clone(), bound_this, rest))))
            }
            _ => Err(Ctl::Unsupported("Function method".into())),
        }
    }
}
