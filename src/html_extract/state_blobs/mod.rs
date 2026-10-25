//! Recovering content from a page whose HTML body is a shell, without running a script.
//!
//! A client-rendered page usually ships its data in the HTML so the app can start without a second
//! request: a framework payload, a state assignment, an island's props, or a `<noscript>` copy. All
//! of that is data, so it is read as data, in one linear pass, in this order of authority:
//!
//! 1. the framework payloads the scanner already collected (Next, Nuxt 3, SvelteKit, Remix, Angular,
//!    RSC, JSON-LD);
//! 2. a standalone state assignment, `window.__NUXT__ = {...}` / `__INITIAL_STATE__` /
//!    `__PRELOADED_STATE__` / `__APOLLO_STATE__` / `__INITIAL_DATA__` (JSON object only; an IIFE,
//!    a call or a second statement is refused, because that would need evaluation);
//! 3. Qwik's `<script type="qwik/json">` object table (base-36 references resolved);
//! 4. Solid's `_$HY.r["key"]=<literal>` statements, read by a literal-only parser (no evaluation);
//! 5. `<astro-island props="...">` (Astro's `[type, value]` encoding);
//! 6. `<noscript>` bodies, minus the "enable JavaScript" notice.
//!
//! Marko 6 is not readable: its serialised state uses minified property names, so there is no
//! title or body key to find. Marko 5's `$MC` shape was not verified and is not implemented.
//!
//! Deliberately not read: an arbitrary `<script type="application/json">` and fields nested below
//! `pageProps` are page state or configuration, not content (`tests/empty_hydration_review.rs`
//! and `tests/hydration_authority_review.rs` hold that line), so a Next page whose article sits at
//! `pageProps.post.body` stays a shell.
//!
//! Every source runs only while the page is still sparse (fewer than [`SPARSE_WORDS`] words), the
//! same gate the scanner's own hydration fallback uses, so a page that rendered its content never
//! gets state appended to it. Later sources do not repeat blocks an earlier one produced.

#[cfg(feature = "native")]
mod jsliteral;

use super::scan::{attr_val, find_ci, rawtext_end, tag_end};
use super::script_authority::assignment_json;
use super::{unpack_hydration_to_blocks, HydrationPayload, Walk};

/// A page with fewer words than this is treated as a shell.
pub(super) const SPARSE_WORDS: usize = 50;
/// State blobs larger than this are not parsed.
const MAX_BLOB: usize = 8 << 20;

const STATE_NAMES: &[&str] = &[
    "__NUXT__",
    "__INITIAL_STATE__",
    "__PRELOADED_STATE__",
    "__APOLLO_STATE__",
    "__INITIAL_DATA__",
];

/// Words in the page so far, counting no further than [`SPARSE_WORDS`]: the only question asked
/// is "is it still sparse", and a large page must not be walked end to end to answer it.
fn words(w: &Walk) -> usize {
    let mut n = 0;
    for b in &w.blocks {
        n += b.md.split_whitespace().take(SPARSE_WORDS - n).count();
        if n >= SPARSE_WORDS {
            break;
        }
    }
    n
}

/// What the last [`recover`] call on this thread did: diagnostic for corpus measurement, not part
/// of the extraction result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recovery {
    /// The rendered HTML already held enough text; nothing was recovered.
    pub rendered: bool,
    /// Names of the sources that added blocks, in the order they ran.
    pub sources: Vec<&'static str>,
}

thread_local! {
    static LAST: std::cell::RefCell<Recovery> = std::cell::RefCell::new(Recovery::default());
}

/// The recovery record of the most recent extraction on this thread.
pub fn last_recovery() -> Recovery {
    LAST.with(|l| l.borrow().clone())
}

/// Entry point: the scanner's own hydration fallback, then every source above while still sparse.
pub(super) fn recover(hydrations: &[HydrationPayload], html: &str, base: &str, w: &mut Walk) {
    let mut record = Recovery {
        rendered: words(w) >= SPARSE_WORDS,
        sources: Vec::new(),
    };
    if !record.rendered {
        let before = w.blocks.len();
        if !hydrations.is_empty() {
            unpack_hydration_to_blocks(hydrations, w, base);
            if w.blocks.len() > before {
                record.sources.push("framework-payload");
            }
        }
        #[cfg(feature = "native")]
        {
            type Source = (&'static str, fn(&str, &str, &mut Walk));
            let sources: [Source; 5] = [
                ("state-global", state_assignments),
                ("qwik", qwik_state),
                ("solid", solid_state),
                ("astro-island", astro_islands),
                ("noscript", noscript_bodies),
            ];
            for (name, source) in sources {
                if words(w) >= SPARSE_WORDS {
                    break;
                }
                let from = w.blocks.len();
                source(html, base, w);
                dedupe_from(w, from);
                if w.blocks.len() > from {
                    record.sources.push(name);
                }
            }
        }
        #[cfg(not(feature = "native"))]
        let _ = (html, base);
    }
    LAST.with(|l| *l.borrow_mut() = record);
}

/// Drop blocks at `from..` that repeat an earlier block's text.
#[cfg(feature = "native")]
fn dedupe_from(w: &mut Walk, from: usize) {
    let mut seen: hashtrinity::Table<String, bool> =
        hashtrinity::Table::with_capacity(w.blocks.len() * 2 + 16);
    for b in &w.blocks[..from] {
        seen.mark(b.md.trim().to_string());
    }
    let tail = w.blocks.split_off(from);
    w.blocks.extend(tail.into_iter().filter(|b| {
        let key = b.md.trim().to_string();
        let fresh = !seen.has(&key);
        seen.mark(key);
        fresh
    }));
}

/// Each `<name ...>` element: its attribute bytes and, for raw-text elements, the inner text.
#[cfg(feature = "native")]
fn each_element<'a>(
    html: &'a str,
    name: &str,
    raw_inner: bool,
    mut f: impl FnMut(&'a [u8], &'a str),
) {
    let b = html.as_bytes();
    let open = format!("<{name}");
    let close = format!("</{name}");
    let mut at = 0;
    while let Some(pos) = find_ci(b, at, open.as_bytes()) {
        let after = pos + open.len();
        at = after;
        if !b
            .get(after)
            .is_some_and(|c| c.is_ascii_whitespace() || matches!(c, b'>' | b'/'))
        {
            continue;
        }
        let Some(end) = tag_end(b, after) else { break };
        let attrs = &b[after..end];
        if !raw_inner {
            f(attrs, "");
            at = end + 1;
            continue;
        }
        let stop = rawtext_end(b, end + 1, close.as_bytes()).unwrap_or(b.len());
        if let Some(inner) = html.get(end + 1..stop) {
            f(attrs, inner);
        }
        at = stop;
    }
}

/// Emit the article-shaped objects of a state tree: an object counts only when it has a title key
/// (`title`, `headline`, `heading`) and a body key (`articleBody`, `body`, `content`, `markdown`,
/// `text`) holding at least [`MIN_BODY_WORDS`] words. A session user's `name`, a feature flag's
/// `description` or a config block fails that test, so global state never leaks as content. The
/// scanner's flat reader for framework payloads is deliberately looser; state globals carry
/// everything the app holds, so they get this stricter one.
#[cfg(feature = "native")]
fn content_nodes(v: &serde_json::Value, w: &mut Walk, depth: usize, budget: &mut usize) {
    use serde_json::Value;
    if depth > 8 || *budget == 0 {
        return;
    }
    *budget -= 1;
    match v {
        Value::Object(m) => {
            let text = |keys: &[&str]| {
                keys.iter()
                    .find_map(|k| m.get(*k).and_then(Value::as_str))
                    .filter(|s| !s.trim().is_empty())
            };
            let title = text(&["title", "headline", "heading"]);
            let body = text(&["articleBody", "body", "content", "markdown", "text"])
                .filter(|b| b.split_whitespace().count() >= MIN_BODY_WORDS);
            if let (Some(t), Some(b)) = (title, body) {
                w.flush();
                w.prefix = "# ".to_string();
                w.push_text(t, false);
                w.flush();
                w.prefix.clear();
                w.push_text(b, false);
                w.flush();
            }
            for child in m.values() {
                content_nodes(child, w, depth + 1, budget);
            }
        }
        Value::Array(a) => a
            .iter()
            .for_each(|c| content_nodes(c, w, depth + 1, budget)),
        _ => {}
    }
}

/// Fewest words a state object's body needs before it is treated as article text.
#[cfg(feature = "native")]
const MIN_BODY_WORDS: usize = 8;
/// Nodes visited per blob; bounds work on a hostile or enormous state tree.
#[cfg(feature = "native")]
const NODE_BUDGET: usize = 200_000;

#[cfg(feature = "native")]
fn state_assignments(html: &str, _base: &str, w: &mut Walk) {
    each_element(html, "script", true, |attrs, inner| {
        if inner.len() > MAX_BLOB || !attr_val(attrs, b"src").is_empty() {
            return;
        }
        if let Some(json) = assignment_json(inner, STATE_NAMES) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(json) {
                content_nodes(&v, w, 0, &mut NODE_BUDGET.clone());
            }
        }
    });
}

/// Nuxt 3's `__NUXT_DATA__`: a devalue array whose objects hold *indices* into the array. Indices
/// are resolved (wrapper arrays such as `["Reactive", n]` unwrapped) and the tree goes to the strict
/// reader. The earlier flat reader took every `title`/`name` plus any `description` it met, which on
/// a real Nuxt site returned the whole documentation navigation (4,452 words from nuxt.com's home
/// payload against 831 rendered); now an object counts only with a title and a real body.
#[cfg(feature = "native")]
pub(super) fn nuxt3_payload(json: &str, w: &mut Walk) {
    use serde_json::Value;
    fn resolve(arr: &[Value], v: &Value, depth: usize, budget: &mut usize) -> Value {
        if depth > 12 || *budget == 0 {
            return Value::Null;
        }
        *budget -= 1;
        let Some(entry) = v.as_u64().and_then(|i| arr.get(i as usize)) else {
            return Value::Null;
        };
        match entry {
            Value::Object(m) => Value::Object(
                m.iter()
                    .map(|(k, x)| (k.clone(), resolve(arr, x, depth + 1, budget)))
                    .collect(),
            ),
            Value::Array(items) => match items.as_slice() {
                // devalue's reactive wrappers carry the real value one index along
                [Value::String(tag), inner]
                    if matches!(
                        tag.as_str(),
                        "Reactive" | "ShallowReactive" | "Ref" | "ShallowRef"
                    ) =>
                {
                    resolve(arr, inner, depth + 1, budget)
                }
                _ => Value::Array(
                    items
                        .iter()
                        .map(|x| resolve(arr, x, depth + 1, budget))
                        .collect(),
                ),
            },
            other => other.clone(),
        }
    }
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(json) else {
        return;
    };
    if arr.is_empty() {
        return;
    }
    let mut budget = NODE_BUDGET;
    let root = resolve(&arr, &Value::from(0u64), 0, &mut budget);
    content_nodes(&root, w, 0, &mut NODE_BUDGET.clone());
}

/// Qwik's resumable state: `<script type="qwik/json">{"refs":..,"ctx":..,"objs":[..],"subs":[..]}`.
/// `objs` is a flat table; an object's string values are base-36 indices into it, and the entry
/// there is the value (a plain string for text, a control-character-prefixed string for a special
/// type, a nested object or array for structure). References are resolved here and handed to the
/// strict reader. Verified against the live qwik.dev pages (Qwik 1.20); Qwik 2's format is not.
#[cfg(feature = "native")]
fn qwik_resolve(
    objs: &[serde_json::Value],
    v: &serde_json::Value,
    depth: usize,
) -> serde_json::Value {
    use serde_json::Value;
    let entry = |s: &str| -> Value {
        usize::from_str_radix(s, 36)
            .ok()
            .and_then(|i| objs.get(i))
            .map_or(Value::Null, |o| match o {
                // control-prefixed strings are special types (refs to DOM, signals, QRLs), not text
                Value::String(t) if t.chars().next().is_some_and(char::is_control) => Value::Null,
                other => other.clone(),
            })
    };
    let step = |x: &Value| -> Value {
        match x {
            Value::String(s) => {
                let target = entry(s);
                if depth >= 3 || !matches!(target, Value::Object(_) | Value::Array(_)) {
                    target
                } else {
                    qwik_resolve(objs, &target, depth + 1)
                }
            }
            _ => Value::Null,
        }
    };
    match v {
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), step(x))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(step).collect()),
        other => other.clone(),
    }
}

#[cfg(feature = "native")]
fn qwik_state(html: &str, _base: &str, w: &mut Walk) {
    each_element(html, "script", true, |attrs, inner| {
        if !attr_val(attrs, b"type").eq_ignore_ascii_case("qwik/json") || inner.len() > MAX_BLOB {
            return;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(inner.trim()) else {
            return;
        };
        let Some(objs) = v.get("objs").and_then(serde_json::Value::as_array) else {
            return;
        };
        let resolved =
            serde_json::Value::Array(objs.iter().map(|o| qwik_resolve(objs, o, 0)).collect());
        content_nodes(&resolved, w, 0, &mut NODE_BUDGET.clone());
    });
}

/// Solid(Start) streams resource data as `_$HY.r["key"]=<seroval literal>;` statements. Each one is
/// read as a literal (see [`jsliteral`]): a promise, a function or any call makes that statement
/// unreadable and it is skipped. Verified against the live docs.solidjs.com page (SolidStart).
#[cfg(feature = "native")]
fn solid_state(html: &str, _base: &str, w: &mut Walk) {
    each_element(html, "script", true, |attrs, inner| {
        if !attr_val(attrs, b"src").is_empty()
            || inner.len() > MAX_BLOB
            || !inner.contains("_$HY.r[")
        {
            return;
        }
        let mut from = 0;
        while let Some(pos) = inner[from..].find("_$HY.r[") {
            let key_at = from + pos + "_$HY.r[".len();
            from = key_at;
            let Some(close) = inner[key_at..].find("]=") else {
                break;
            };
            let expr_at = key_at + close + 2;
            let mut p = jsliteral::Parser::new(inner);
            if let Some(v) = p.expression_at(expr_at) {
                content_nodes(&v, w, 0, &mut NODE_BUDGET.clone());
            }
        }
    });
}

/// Astro wraps every prop as `[tag, value]`: 0 a plain value, 1 an array of wrapped values.
#[cfg(feature = "native")]
fn astro_unwrap(v: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Array(pair) if pair.len() == 2 && pair[0].is_u64() => match pair[0].as_u64() {
            Some(0) => astro_unwrap_plain(&pair[1]),
            Some(1) => Value::Array(
                pair[1]
                    .as_array()
                    .map(|a| a.iter().map(astro_unwrap).collect())
                    .unwrap_or_default(),
            ),
            _ => Value::Null,
        },
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, x)| (k.clone(), astro_unwrap(x)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// A tag-0 value may itself be a nested object of wrapped values.
#[cfg(feature = "native")]
fn astro_unwrap_plain(v: &serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Object(_) => astro_unwrap(v),
        other => other.clone(),
    }
}

#[cfg(feature = "native")]
fn astro_islands(html: &str, _base: &str, w: &mut Walk) {
    each_element(html, "astro-island", false, |attrs, _| {
        let props = attr_val(attrs, b"props");
        if props.is_empty() || props.len() > MAX_BLOB {
            return;
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&props) {
            content_nodes(&astro_unwrap(&v), w, 0, &mut NODE_BUDGET.clone());
        }
    });
}

/// "You need to enable JavaScript to run this app." and its many forms.
fn is_js_notice(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    t.contains("javascript")
        && [
            "enable", "disabled", "required", "requires", "turn on", "must be",
        ]
        .iter()
        .any(|k| t.contains(k))
}

#[cfg(feature = "native")]
fn noscript_bodies(html: &str, base: &str, w: &mut Walk) {
    each_element(html, "noscript", true, |_, inner| {
        if inner.len() > MAX_BLOB || !inner.contains('<') && inner.split_whitespace().count() < 6 {
            return;
        }
        for block in super::scan_blocks(inner, base, false) {
            if block.md.split_whitespace().count() >= 3 && !is_js_notice(&block.md) {
                w.blocks.push(block);
            }
        }
    });
}
