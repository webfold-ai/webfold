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
//! 3. `<astro-island props="...">` (Astro's `[type, value]` encoding);
//! 4. `<noscript>` bodies, minus the "enable JavaScript" notice.
//!
//! Deliberately not read: an arbitrary `<script type="application/json">` and fields nested below
//! `pageProps` are page state or configuration, not content (`tests/empty_hydration_review.rs`
//! and `tests/hydration_authority_review.rs` hold that line), so a Next page whose article sits at
//! `pageProps.post.body` stays a shell.
//!
//! Every source runs only while the page is still sparse (fewer than [`SPARSE_WORDS`] words), the
//! same gate the scanner's own hydration fallback uses, so a page that rendered its content never
//! gets state appended to it. Later sources do not repeat blocks an earlier one produced.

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

/// Entry point: the scanner's own hydration fallback, then every source above while still sparse.
pub(super) fn recover(hydrations: &[HydrationPayload], html: &str, base: &str, w: &mut Walk) {
    if words(w) >= SPARSE_WORDS {
        return;
    }
    if !hydrations.is_empty() {
        unpack_hydration_to_blocks(hydrations, w, base);
    }
    #[cfg(feature = "native")]
    {
        let sources: [fn(&str, &str, &mut Walk); 3] =
            [state_assignments, astro_islands, noscript_bodies];
        for source in sources {
            if words(w) >= SPARSE_WORDS {
                break;
            }
            let from = w.blocks.len();
            source(html, base, w);
            dedupe_from(w, from);
        }
    }
    #[cfg(not(feature = "native"))]
    let _ = (html, base);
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
