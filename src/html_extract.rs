#[path = "../proof/extract_algebra.rs"]
mod algebra;

#[cfg(feature = "native")]
mod booking;
#[cfg(feature = "native")]
mod cms;
mod content;
pub mod extraction_state;
#[cfg(not(feature = "native"))]
#[path = "html_extract/next_data_fallback.rs"]
mod next_data_fallback;
#[cfg(feature = "native")]
mod photo;
mod scan;
mod script_authority;
mod table;
#[cfg(feature = "native")]
mod video;
use content::{handle_close, handle_open, is_hidden_element, Containment};
use scan::{find_ci, has_attr_name, is_void_tag, rawtext_end, tag_end};

/// Controls extraction of ordinary text beneath `aria-hidden="true"` ancestors.
/// This policy does not evaluate computed CSS or guarantee visual visibility.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AriaHiddenPolicy {
    /// Preserve the default behavior and omit the marked subtree.
    #[default]
    ExcludeSubtree,
    /// Include text from the marked subtree, subject to every other extraction guard.
    IncludeSubtree,
}

/// Controls literal text extraction beneath ordinary form elements.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FormContentPolicy {
    /// Preserve default form exclusion and the existing ASP.NET form exception.
    #[default]
    ExcludeOrdinaryFormText,
    /// Include ordinary form text while keeping controls and payloads excluded.
    IncludeNonControlText,
}

/// Options for HTML-to-Markdown extraction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExtractionOptions {
    /// Handling for content marked `aria-hidden="true"`.
    pub aria_hidden: AriaHiddenPolicy,
    /// Handling for literal text within ordinary form elements.
    pub form_content: FormContentPolicy,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub md: String,
    pub sig: u64,
    pub links: Vec<String>,
}

#[inline]
fn fnv1a_bytes(h0: u64, bytes: &[u8]) -> u64 {
    let mut h = h0;
    for &c in bytes {
        h ^= c as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// HashTrinity update operation: update one key by merging the new value with the old.
/// Four standard merge patterns:
///   Presence set (HashSet)          = `\|_, old\| old \|\| new`          → presence (template fold)
///   Key-value map (Table)           = `\|new, _old\| new`               → ChunkSeed push
///   Append-only accumulator (Count) = `\|new, old\| new + old`           → Template.freq counting
///   Adjacency list (Graph)          = `\|new, old\| [new, old].concat()` → links adjacency
#[inline]
pub fn insert_with<K: hashtrinity::Coord + Eq, V>(
    m: &mut hashtrinity::Table<K, V>,
    k: K,
    v: V,
    f: impl FnOnce(V, V) -> V,
) {
    m.insert_with(k, v, f);
}

/// Subtrees excluded by extraction policy; some can contain useful content.
/// Uses a tag stack so mismatched closing tags (e.g. `</header>` inside `<nav>`) cannot
/// prematurely exit drop containment and leak script/nav markup into extracted content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTag {
    Script,
    Style,
    Noscript,
    Svg,
    Head,
    Nav,
    Header,
    Footer,
    Aside,
    Form,
    Button,
    Iframe,
    Template,
    Dialog,
    Select,
    Option,
    Figure,
}

impl DropTag {
    #[inline]
    pub fn from_tag(tag: &[u8]) -> Option<Self> {
        if eqi(tag, b"script") {
            Some(Self::Script)
        } else if eqi(tag, b"style") {
            Some(Self::Style)
        } else if eqi(tag, b"noscript") {
            Some(Self::Noscript)
        } else if eqi(tag, b"svg") {
            Some(Self::Svg)
        } else if eqi(tag, b"head") {
            Some(Self::Head)
        } else if eqi(tag, b"nav") {
            Some(Self::Nav)
        } else if eqi(tag, b"header") {
            Some(Self::Header)
        } else if eqi(tag, b"footer") {
            Some(Self::Footer)
        } else if eqi(tag, b"aside") {
            Some(Self::Aside)
        } else if eqi(tag, b"form") {
            Some(Self::Form)
        } else if eqi(tag, b"button") {
            Some(Self::Button)
        } else if eqi(tag, b"iframe") {
            Some(Self::Iframe)
        } else if eqi(tag, b"template") {
            Some(Self::Template)
        } else if eqi(tag, b"dialog") {
            Some(Self::Dialog)
        } else if eqi(tag, b"select") {
            Some(Self::Select)
        } else if eqi(tag, b"option") {
            Some(Self::Option)
        } else if eqi(tag, b"figure") {
            Some(Self::Figure)
        } else {
            None
        }
    }
}

#[inline]
fn heading_level(tag: &[u8]) -> Option<u8> {
    if tag.len() == 2 && tag[0] == b'h' && (b'1'..=b'6').contains(&tag[1]) {
        Some(tag[1] - b'0')
    } else {
        None
    }
}

/// State carried through the one pass.
struct Walk {
    blocks: Vec<Block>,
    cur: String, // current inline buffer (the only per-block alloc beyond output)
    cur_links: Vec<String>,
    prefix: String, // pending block prefix (#, -, > …)
    containment: Containment,
    heading_depth: usize,
    pre_depth: i32, // inside <pre> (verbatim)
    list_depth: usize,
    blockquote_depth: usize,
    ordered: Vec<bool>,
    emph: Vec<u8>, // emphasis stack: 1 = *, 2 = **
    href_stack: Vec<String>,
    tables: Vec<table::Table>,
    adjacent_span: bool,
    sp: bool, // last char was space (inline whitespace collapse)
}

impl Walk {
    #[inline]
    fn is_dropping(&self) -> bool {
        self.containment.is_dropping()
    }

    fn block_boundary(&mut self) {
        if !self.href_stack.is_empty() || !self.emph.is_empty() {
            if !self.cur.is_empty()
                && !self.cur.ends_with(char::is_whitespace)
                && !self.cur.ends_with('[')
                && !self.cur.ends_with('*')
            {
                self.cur.push(' ');
            }
            self.sp = true;
            return;
        }
        self.flush();
    }

    fn flush(&mut self) {
        if self.table_flush() {
            return;
        }
        let body = self.cur.trim();
        if !body.is_empty() {
            let md = if self.prefix.is_empty() {
                body.to_string()
            } else {
                format!("{}{body}", self.prefix)
            };
            let md = if self.blockquote_depth == 0 {
                md
            } else {
                let quote = "> ".repeat(self.blockquote_depth);
                format!("{quote}{}", md.replace('\n', &format!("\n{quote}")))
            };
            let sig = norm_sig(body);
            self.blocks.push(Block {
                md,
                sig,
                links: std::mem::take(&mut self.cur_links),
            });
        }
        self.cur.clear();
        self.cur_links.clear();
        self.sp = true;
    }
    #[inline]
    fn push_text(&mut self, s: &str, verbatim: bool) {
        if !s.is_empty() {
            self.adjacent_span = false;
        }
        if self.table_text(s, verbatim) {
            return;
        }
        if verbatim {
            self.cur.push_str(s);
            return;
        }
        for c in s.chars() {
            if c.is_whitespace() {
                if !self.sp {
                    self.cur.push(' ');
                    self.sp = true;
                }
            } else {
                self.cur.push(c);
                self.sp = false;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HydrationKind {
    NextData,
    NextAppRouterRsc,
    Nuxt3Data,
    SvelteKit,
    RemixContext,
    AngularState,
    JsonLd,
    #[cfg(feature = "native")]
    PageContentHtml,
    #[cfg(feature = "native")]
    StructuredHtml,
}

#[derive(Debug, Clone)]
struct HydrationPayload {
    kind: HydrationKind,
    json: String,
}

// Admit only the marked page schema. A title validates the shape; it is not
// emitted as fallback content. HTML is rendered with normal exclusion policy.
#[cfg(feature = "native")]
fn page_content_html(value: &serde_json::Value) -> Option<&str> {
    let map = value.as_object()?;
    if !map.keys().all(|key| {
        matches!(
            key.as_str(),
            "title" | "content" | "noTitleDisplay" | "hideBreadcrumbs"
        )
    }) || ["noTitleDisplay", "hideBreadcrumbs"]
        .iter()
        .any(|key| map.get(*key).is_some_and(|value| !value.is_boolean()))
    {
        return None;
    }
    if map.get("title")?.as_str()?.trim().is_empty() {
        return None;
    }
    let content = map.get("content")?.as_str()?;
    content
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'<' && pair[1].is_ascii_alphabetic())
        .then_some(content)
}

#[cfg(feature = "native")]
fn unpack_hydration_to_blocks(hydrations: &[HydrationPayload], w: &mut Walk, base: &str) {
    for h in hydrations {
        match h.kind {
            HydrationKind::StructuredHtml => {
                w.flush();
                w.prefix.clear();
                w.blocks.extend(scan_blocks(&h.json, base, false));
            }
            HydrationKind::PageContentHtml => {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&h.json) {
                    if let Some(content) = page_content_html(&value) {
                        w.flush();
                        w.prefix.clear();
                        w.blocks.extend(scan_blocks(content, base, false));
                    }
                }
            }
            HydrationKind::JsonLd => {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&h.json) {
                    if let Some(headline) = val
                        .get("headline")
                        .or_else(|| val.get("name"))
                        .and_then(serde_json::Value::as_str)
                    {
                        if !has_visible_heading(&w.blocks, headline) {
                            append_hydrated(w, headline, Some("# "));
                        }
                    }
                    if let Some(desc) = val.get("description").and_then(serde_json::Value::as_str) {
                        append_hydrated(w, desc, None);
                    }
                    if let Some(body) = val.get("articleBody").and_then(serde_json::Value::as_str) {
                        append_hydrated(w, body, None);
                    }
                }
            }
            HydrationKind::NextData => {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&h.json) {
                    extract_next_data_page(&val, w);
                }
            }
            HydrationKind::SvelteKit => {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&h.json) {
                    let target = val
                        .get("body")
                        .and_then(serde_json::Value::as_str)
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                        .unwrap_or(val);
                    extract_json_content_recursively(&target, w, 0);
                }
            }
            HydrationKind::Nuxt3Data => {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&h.json) {
                    if let serde_json::Value::Array(ref arr) = val {
                        for item in arr {
                            if let serde_json::Value::Object(map) = item {
                                for key in ["title", "headline", "name", "heading"] {
                                    if let Some(serde_json::Value::Number(num)) = map.get(key) {
                                        if let Some(idx) = num.as_u64() {
                                            if let Some(serde_json::Value::String(s)) =
                                                arr.get(idx as usize)
                                            {
                                                if !s.trim().is_empty() {
                                                    w.flush();
                                                    w.prefix = "# ".to_string();
                                                    w.push_text(s, false);
                                                    w.flush();
                                                    w.prefix.clear();
                                                }
                                            }
                                        }
                                    }
                                }
                                for key in [
                                    "content",
                                    "articleBody",
                                    "body",
                                    "markdown",
                                    "description",
                                    "text",
                                ] {
                                    if let Some(serde_json::Value::Number(num)) = map.get(key) {
                                        if let Some(idx) = num.as_u64() {
                                            if let Some(serde_json::Value::String(s)) =
                                                arr.get(idx as usize)
                                            {
                                                if !s.trim().is_empty() {
                                                    w.flush();
                                                    w.push_text(s, false);
                                                    w.flush();
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            HydrationKind::NextAppRouterRsc => {
                extract_rsc_stream_content(&h.json, w);
            }
            HydrationKind::RemixContext => {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&h.json) {
                    extract_json_content_recursively(&val, w, 0);
                }
            }
            HydrationKind::AngularState => {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&h.json) {
                    extract_json_content_recursively(&val, w, 0);
                }
            }
        }
    }
}

fn has_visible_heading(blocks: &[Block], text: &str) -> bool {
    blocks.iter().any(|block| {
        let line = block.md.trim();
        line.starts_with('#')
            && line
                .trim_start_matches('#')
                .split_whitespace()
                .eq(text.split_whitespace())
    })
}

fn append_hydrated(w: &mut Walk, text: &str, prefix: Option<&str>) {
    w.flush();
    if let Some(prefix) = prefix {
        w.prefix = prefix.to_string();
    }
    w.push_text(text, false);
    w.flush();
    w.prefix.clear();
}

#[cfg(feature = "native")]
fn extract_next_data_page(value: &serde_json::Value, w: &mut Walk) {
    let page = value
        .get("props")
        .and_then(|props| props.get("pageProps"))
        .unwrap_or(value);
    let Some(page) = page.as_object() else {
        return;
    };
    append_next_data_fields(
        page,
        &["title", "headline", "name", "heading"],
        w,
        Some("# "),
    );
    append_next_data_fields(
        page,
        &[
            "content",
            "articleBody",
            "body",
            "markdown",
            "description",
            "text",
        ],
        w,
        None,
    );
    if let Some(sections) = page.get("sections").and_then(serde_json::Value::as_array) {
        for section in sections {
            let Some(section) = section.as_object() else {
                continue;
            };
            append_next_data_fields(section, &["heading"], w, Some("## "));
            append_next_data_fields(section, &["text"], w, None);
        }
    }
}

#[cfg(feature = "native")]
fn append_next_data_fields(
    value: &serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
    w: &mut Walk,
    prefix: Option<&str>,
) {
    let mut seen = Vec::new();
    for key in keys {
        if let Some(text) = value
            .get(*key)
            .and_then(serde_json::Value::as_str)
            .filter(|text| !text.trim().is_empty())
        {
            if !seen.contains(&text) {
                seen.push(text);
                append_hydrated(w, text, prefix);
            }
        }
    }
}

fn extract_rsc_stream_content(script: &str, w: &mut Walk) {
    #[cfg(feature = "native")]
    if let Some(chunks) = script_authority::rsc_chunks(script) {
        for chunk in chunks {
            let Some(payload) = script_authority::rsc_json_record(&chunk) else {
                continue;
            };
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(payload) {
                extract_json_content_recursively(&val, w, 0);
            }
        }
    }
    #[cfg(not(feature = "native"))]
    let _ = (script, w);
}

#[cfg(feature = "native")]
fn extract_json_content_recursively(val: &serde_json::Value, w: &mut Walk, depth: usize) {
    if depth > 6 {
        return;
    }
    match val {
        serde_json::Value::Object(map) => {
            for key in ["title", "headline", "name", "heading"] {
                if let Some(s) = map.get(key).and_then(serde_json::Value::as_str) {
                    if !s.trim().is_empty() {
                        w.flush();
                        w.prefix = "# ".to_string();
                        w.push_text(s, false);
                        w.flush();
                        w.prefix.clear();
                    }
                }
            }
            for key in [
                "content",
                "articleBody",
                "body",
                "markdown",
                "description",
                "text",
            ] {
                if let Some(s) = map.get(key).and_then(serde_json::Value::as_str) {
                    if !s.trim().is_empty() {
                        w.flush();
                        w.push_text(s, false);
                        w.flush();
                    }
                }
            }
            for (k, v) in map {
                if !matches!(
                    k.as_str(),
                    "title"
                        | "headline"
                        | "name"
                        | "content"
                        | "articleBody"
                        | "body"
                        | "markdown"
                        | "description"
                        | "text"
                        | "__N_SSG"
                        | "__N_SSP"
                        | "page"
                ) {
                    extract_json_content_recursively(v, w, depth + 1);
                }
            }
        }
        serde_json::Value::Array(arr) => {
            for v in arr {
                extract_json_content_recursively(v, w, depth + 1);
            }
        }
        _ => {}
    }
}

#[cfg(not(feature = "native"))]
fn unpack_hydration_to_blocks(hydrations: &[HydrationPayload], w: &mut Walk, _base: &str) {
    for h in hydrations {
        if h.kind == HydrationKind::NextData {
            if let Some(page) = next_data_fallback::flat_page(&h.json) {
                let mut headings = Vec::new();
                for key in ["title", "headline", "name", "heading"] {
                    if let Some(text) = extract_simple_json_field(page, key) {
                        if !headings.contains(&text) {
                            headings.push(text.clone());
                            append_hydrated(w, &text, Some("# "));
                        }
                    }
                }
                for key in [
                    "content",
                    "articleBody",
                    "body",
                    "markdown",
                    "description",
                    "text",
                ] {
                    if let Some(text) = extract_simple_json_field(page, key) {
                        append_hydrated(w, &text, None);
                    }
                }
            }
            continue;
        }
        if let Some(headline) = extract_simple_json_field(&h.json, "headline")
            .or_else(|| extract_simple_json_field(&h.json, "title"))
        {
            w.flush();
            w.prefix = "# ".to_string();
            w.push_text(&headline, false);
            w.flush();
            w.prefix.clear();
        }
        if let Some(body) = extract_simple_json_field(&h.json, "articleBody")
            .or_else(|| extract_simple_json_field(&h.json, "content"))
            .or_else(|| extract_simple_json_field(&h.json, "description"))
        {
            w.flush();
            w.push_text(&body, false);
            w.flush();
        }
    }
}

#[cfg(not(feature = "native"))]
fn extract_simple_json_field(json: &str, field: &str) -> Option<String> {
    let needle = format!("\"{field}\":");
    let pos = json.find(&needle)?;
    let rem = &json[pos + needle.len()..];
    let start = rem.find('"')? + 1;
    let end = rem[start..].find('"')? + start;
    Some(rem[start..end].replace("\\n", "\n").replace("\\\"", "\""))
}

/// Tokenise HTML into Markdown blocks after scanning its declared base URL.
/// Tag tokens borrow the input; ancestor tracking and output buffers may allocate.
pub fn to_blocks(html: &str, base: &str) -> Vec<Block> {
    to_blocks_with_options(html, base, &ExtractionOptions::default())
}

/// Tokenise HTML into Markdown blocks using explicit extraction policy.
///
/// `IncludeSubtree` bypasses only the ARIA-hidden text exclusion. `IncludeNonControlText`
/// admits literal text in ordinary forms while leaving controls, hydration, and all
/// other hidden-state, structural, and chrome guards active.
pub fn to_blocks_with_options(html: &str, base: &str, options: &ExtractionOptions) -> Vec<Block> {
    let effective_base = scan::effective_base(html, base);
    scan_blocks_for_page(
        html,
        &effective_base,
        base,
        true,
        options.aria_hidden,
        options.form_content,
    )
}

// The caller supplies the effective document base. Disabling hydration keeps
// decoded page fragments on one scanner pass, without recursive script recovery.
fn scan_blocks(html: &str, base: &str, allow_hydration: bool) -> Vec<Block> {
    scan_blocks_for_page(
        html,
        base,
        base,
        allow_hydration,
        AriaHiddenPolicy::ExcludeSubtree,
        FormContentPolicy::ExcludeOrdinaryFormText,
    )
}

// A declared HTML base resolves links; it cannot authorise another page's state.
fn scan_blocks_for_page(
    html: &str,
    base: &str,
    original_url: &str,
    allow_hydration: bool,
    aria_hidden_policy: AriaHiddenPolicy,
    form_content_policy: FormContentPolicy,
) -> Vec<Block> {
    #[cfg(not(feature = "native"))]
    let _ = original_url;
    let b = html.as_bytes();
    let n = b.len();
    let mut i = 0;
    let mut hydrations: Vec<HydrationPayload> = Vec::new();
    // Bounded extraction state for this source: the explicit open/close stack and the depth
    // bound. The containment stack in `Walk` still decides emission (a mismatched end tag is
    // legal HTML); this one bounds nesting and records the refusals.
    let mut bounds_state =
        extraction_state::DepthGate::new(extraction_state::ExtractionBounds::for_source(n));
    let mut w = Walk {
        blocks: Vec::new(),
        cur: String::new(),
        cur_links: Vec::new(),
        prefix: String::new(),
        containment: Containment::new(aria_hidden_policy, form_content_policy),
        heading_depth: 0,
        pre_depth: 0,
        list_depth: 0,
        blockquote_depth: 0,
        ordered: Vec::new(),
        emph: Vec::new(),
        href_stack: Vec::new(),
        tables: Vec::new(),
        adjacent_span: false,
        sp: true,
    };

    while i < n {
        if b[i] == b'<' {
            // comment / doctype / pi
            if i + 3 < n && &b[i + 1..i + 4] == b"!--" {
                i = find(b, i + 4, b"-->").map_or(n, |e| e + 3);
                continue;
            }
            if i + 1 < n && (b[i + 1] == b'!' || b[i + 1] == b'?') {
                i = memchr(b, i, b'>').map_or(n, |e| e + 1);
                continue;
            }
            let close = i + 1 < n && b[i + 1] == b'/';
            let start = i + if close { 2 } else { 1 };
            if !b.get(start).is_some_and(u8::is_ascii_alphabetic) {
                if !w.containment.is_dropping() {
                    w.push_text("<", w.pre_depth > 0);
                }
                i += 1;
                continue;
            }
            // tag name
            let mut j = start;
            while j < n && !b[j].is_ascii_whitespace() && !matches!(b[j], b'>' | b'/') {
                j += 1;
            }
            let tag = &b[start..j.min(n)];
            let normalised = tag
                .iter()
                .any(u8::is_ascii_uppercase)
                .then(|| tag.to_ascii_lowercase());
            let tag = normalised.as_deref().unwrap_or(tag);
            let Some(k) = tag_end(b, j) else { break };
            let attr_region = &b[j..k]; // raw attrs (sliced, not parsed unless needed)
            let self_close = k > start && b[k - 1] == b'/';
            i = k + 1;

            if close {
                // A refused close (nothing open, or a different tag innermost) is recorded, not
                // acted on: `handle_close` keeps the tolerant emission behaviour.
                bounds_state.close(b, (start, j));
                handle_close(&mut w, tag);
            } else {
                // raw-text: skip script/style content verbatim
                if eqi(tag, b"script") || eqi(tag, b"style") {
                    // The bounded state follows raw-text elements too, so its depth accounting
                    // matches `extraction_state::extract_traced`. Past the depth bound the scan
                    // refuses the entire document rather than returning a partial prefix.
                    if !self_close && !bounds_state.open(b, (start, j)) {
                        return Vec::new();
                    }
                    let end = if eqi(tag, b"script") {
                        b"</script" as &[u8]
                    } else {
                        b"</style"
                    };
                    let end_pos = rawtext_end(b, i, end).unwrap_or(n);
                    if eqi(tag, b"script")
                        && allow_hydration
                        && w.containment.allows_hydration()
                        && !is_hidden_element(attr_region)
                    {
                        // One pass over the script's attributes; first value wins.
                        let (mut id, mut typ) = (None, None);
                        let (mut has_svelte, mut has_sjs, mut has_src) = (false, false, false);
                        for_each_attr(attr_region, |key, value| {
                            if eqi(key, b"data-sveltekit-fetched")
                                || eqi(key, b"data-sveltekit-hydrate")
                            {
                                has_svelte = true;
                            } else if eqi(key, b"data-sjs") {
                                has_sjs = true;
                            } else if eqi(key, b"src") {
                                has_src = true;
                            } else if let Some(value) = value {
                                if eqi(key, b"id") {
                                    id.get_or_insert(value);
                                } else if eqi(key, b"type") {
                                    typ.get_or_insert(value);
                                }
                            }
                            false
                        });
                        let id = id.map(attr_text).unwrap_or_default();
                        let typ = typ.map(attr_text).unwrap_or_default();

                        let raw_slice = &b[i..end_pos];
                        let photo_channel = typ.eq_ignore_ascii_case("application/json") && has_sjs;
                        #[cfg(feature = "native")]
                        if let Ok(script) = std::str::from_utf8(raw_slice) {
                            if !has_src
                                && (typ.is_empty()
                                    || ["text/javascript", "application/javascript", "module"]
                                        .iter()
                                        .any(|mime| typ.eq_ignore_ascii_case(mime))
                                    || photo_channel)
                            {
                                let decoded = if photo_channel {
                                    photo::page_html(script, original_url)
                                } else {
                                    cms::page_html(script)
                                        .or_else(|| booking::page_html(script, original_url))
                                        .or_else(|| video::description_html(script, original_url))
                                };
                                if let Some(html) = decoded {
                                    hydrations.push(HydrationPayload {
                                        kind: HydrationKind::StructuredHtml,
                                        json: html,
                                    });
                                }
                            }
                        }
                        if photo_channel {
                            i = end_pos;
                            continue;
                        }
                        let is_rsc = std::str::from_utf8(raw_slice)
                            .ok()
                            .is_some_and(script_authority::is_rsc_script);
                        let remix_json = std::str::from_utf8(raw_slice)
                            .ok()
                            .and_then(script_authority::remix_assignment_json);
                        let is_remix = remix_json.is_some();
                        let is_angular = id.eq_ignore_ascii_case("serverApp-state")
                            || id.eq_ignore_ascii_case("app-state")
                            || id.ends_with("-state");

                        let kind = if id.eq_ignore_ascii_case("__NEXT_DATA__") {
                            Some(HydrationKind::NextData)
                        } else if id.eq_ignore_ascii_case("__NUXT_DATA__") {
                            Some(HydrationKind::Nuxt3Data)
                        } else if typ.eq_ignore_ascii_case("application/ld+json") {
                            Some(HydrationKind::JsonLd)
                        } else if has_svelte {
                            Some(HydrationKind::SvelteKit)
                        } else if is_rsc {
                            Some(HydrationKind::NextAppRouterRsc)
                        } else if is_remix {
                            Some(HydrationKind::RemixContext)
                        } else if is_angular {
                            Some(HydrationKind::AngularState)
                        } else {
                            #[cfg(feature = "native")]
                            {
                                if id == "data" && typ.eq_ignore_ascii_case("application/json") {
                                    Some(HydrationKind::PageContentHtml)
                                } else {
                                    None
                                }
                            }
                            #[cfg(not(feature = "native"))]
                            {
                                None
                            }
                        };

                        if let Some(kind) = kind {
                            if let Ok(raw_json) = std::str::from_utf8(raw_slice) {
                                let json = if kind == HydrationKind::RemixContext {
                                    remix_json.map(str::to_owned)
                                } else {
                                    Some(raw_json.trim().to_string())
                                };
                                if let Some(json) = json {
                                    hydrations.push(HydrationPayload { kind, json });
                                }
                            }
                        }
                    }
                    bounds_state.close(b, (start, j));
                    i = end_pos;
                    continue;
                }
                // Exceeding the nesting bound invalidates all partial document output.
                if !self_close && !is_void_tag(tag) && !bounds_state.open(b, (start, j)) {
                    return Vec::new();
                }
                handle_open(
                    &mut w,
                    tag,
                    attr_region,
                    base,
                    self_close,
                    aria_hidden_policy,
                );
            }
        } else {
            let s = i;
            while i < n && b[i] != b'<' {
                i += 1;
            }
            if !w.is_dropping() {
                let raw = &html[s..i];
                let decoded = decode_entities(raw);
                w.push_text(&decoded, w.pre_depth > 0);
            }
        }
    }
    while !w.tables.is_empty() {
        w.finish_table();
    }
    w.flush();
    let word_count: usize = w
        .blocks
        .iter()
        .map(|b| b.md.split_whitespace().count())
        .sum();
    if (w.blocks.is_empty() || word_count < 50) && !hydrations.is_empty() {
        unpack_hydration_to_blocks(&hydrations, &mut w, base);
    }
    w.blocks
}

// ── byte helpers (no allocation) ──
#[inline]
fn eqi(a: &[u8], b: &[u8]) -> bool {
    a.eq_ignore_ascii_case(b)
}
#[inline]
fn memchr(b: &[u8], from: usize, c: u8) -> Option<usize> {
    memchr::memchr(c, &b[from..]).map(|p| p + from)
}
#[inline]
fn find(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    memchr::memmem::find(&b[from..], pat).map(|p| p + from)
}
/// Walk a raw attribute region once, in `attr_val`'s grammar. `f` receives each
/// name and its raw value (`None` for a bare name) and returns `true` to stop.
fn for_each_attr<'a>(attrs: &'a [u8], mut f: impl FnMut(&'a [u8], Option<&'a [u8]>) -> bool) {
    let n = attrs.len();
    let mut i = 0;
    while i < n {
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        let ks = i;
        while i < n && attrs[i] != b'=' && !attrs[i].is_ascii_whitespace() && attrs[i] != b'/' {
            i += 1;
        }
        let k = &attrs[ks..i];
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < n && attrs[i] == b'=' {
            i += 1;
            while i < n && attrs[i].is_ascii_whitespace() {
                i += 1;
            }
            let (vs, ve);
            if i < n && (attrs[i] == b'"' || attrs[i] == b'\'') {
                let q = attrs[i];
                i += 1;
                vs = i;
                while i < n && attrs[i] != q {
                    i += 1;
                }
                ve = i;
                i += 1;
            } else {
                vs = i;
                while i < n && !attrs[i].is_ascii_whitespace() {
                    i += 1;
                }
                ve = i;
            }
            if f(k, Some(&attrs[vs..ve.min(n)])) {
                return;
            }
        } else {
            if !k.is_empty() && f(k, None) {
                return;
            }
            if i == ks {
                i += 1;
            }
        }
    }
}

/// Decode a raw attribute value; borrows when it is valid UTF-8 without entities.
fn attr_text(raw: &[u8]) -> std::borrow::Cow<'_, str> {
    match std::str::from_utf8(raw) {
        Ok(text) if memchr::memchr(b'&', raw).is_none() => std::borrow::Cow::Borrowed(text),
        _ => std::borrow::Cow::Owned(decode_entities(&String::from_utf8_lossy(raw))),
    }
}

/// Extract one attribute value from the raw attr region (only for `a`/`img` — lazy, no full parse).
fn attr_val(attrs: &[u8], key: &[u8]) -> String {
    let n = attrs.len();
    let mut i = 0;
    while i < n {
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        let ks = i;
        while i < n && attrs[i] != b'=' && !attrs[i].is_ascii_whitespace() && attrs[i] != b'/' {
            i += 1;
        }
        let k = &attrs[ks..i];
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < n && attrs[i] == b'=' {
            i += 1;
            while i < n && attrs[i].is_ascii_whitespace() {
                i += 1;
            }
            let (vs, ve);
            if i < n && (attrs[i] == b'"' || attrs[i] == b'\'') {
                let q = attrs[i];
                i += 1;
                vs = i;
                while i < n && attrs[i] != q {
                    i += 1;
                }
                ve = i;
                i += 1;
            } else {
                vs = i;
                while i < n && !attrs[i].is_ascii_whitespace() {
                    i += 1;
                }
                ve = i;
            }
            if eqi(k, key) {
                return decode_entities(&String::from_utf8_lossy(&attrs[vs..ve]));
            }
        } else if i == ks {
            i += 1;
        }
    }
    String::new()
}

/// Golden ratio and secondary odd multipliers from Apeiron algebra.
const PHI: u64 = 0x9E37_79B9_7F4A_7C15;
const NU: u64 = 0xD6E8_FEB8_6659_FD93;

/// Two words to one, with odd-pair guard (a - b) from Apeiron algebra (`apeiron::fold::mix2`).
/// Widening product compressed to 64 bits; collisions remain possible.
#[inline]
pub const fn mix2(a: u64, b: u64) -> u64 {
    let w = (a as u128).wrapping_mul(b as u128);
    let p = ((w >> 64) as u64) ^ (w as u64);
    p ^ a.wrapping_sub(b)
}

/// Signature: collapse whitespace + lowercase, and fold into a 64-bit coordinate using
/// Apeiron's guarded `mix2` algebraic fold.
fn norm_sig(s: &str) -> u64 {
    let mut h = PHI;
    let mut word = 0u64;
    let mut word_len = 0;
    let mut sp = true;

    #[inline(always)]
    fn push_byte(b: u8, h: &mut u64, word: &mut u64, word_len: &mut usize) {
        *word |= (b as u64) << (*word_len * 8);
        *word_len += 1;
        if *word_len == 8 {
            *h = mix2(h.wrapping_add(*word), NU);
            *word = 0;
            *word_len = 0;
        }
    }

    if s.is_ascii() {
        for &byte in s.as_bytes() {
            // Match char::is_whitespace for the complete ASCII range,
            // including vertical tab as well as HTML whitespace.
            if byte == b' ' || matches!(byte, b'\t'..=b'\r') {
                if !sp {
                    push_byte(b' ', &mut h, &mut word, &mut word_len);
                    sp = true;
                }
            } else {
                push_byte(byte.to_ascii_lowercase(), &mut h, &mut word, &mut word_len);
                sp = false;
            }
        }
    } else {
        for c in s.chars() {
            if c.is_whitespace() {
                if !sp {
                    push_byte(b' ', &mut h, &mut word, &mut word_len);
                    sp = true;
                }
            } else if c.is_ascii() {
                push_byte(
                    c.to_ascii_lowercase() as u8,
                    &mut h,
                    &mut word,
                    &mut word_len,
                );
                sp = false;
            } else {
                let mut buf = [0u8; 4];
                for lc in c.to_lowercase() {
                    for &b in lc.encode_utf8(&mut buf).as_bytes() {
                        push_byte(b, &mut h, &mut word, &mut word_len);
                    }
                }
                sp = false;
            }
        }
    }

    if word_len > 0 {
        h = mix2(h.wrapping_add(word), NU);
    }
    mix2(h, PHI)
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        if let Some(e) = rest.find(';').filter(|&e| e <= 10) {
            let ent = &rest[1..e];
            let rep = match ent {
                "amp" => "&",
                "lt" => "<",
                "gt" => ">",
                "quot" => "\"",
                "apos" | "#39" => "'",
                "nbsp" | "#160" => " ",
                "mdash" | "#8212" => "—",
                "ndash" | "#8211" => "–",
                "hellip" | "#8230" => "…",
                "rsquo" | "#8217" => "'",
                "lsquo" | "#8216" => "'",
                "ldquo" | "#8220" => "\u{201c}",
                "rdquo" | "#8221" => "\u{201d}",
                _ if ent.starts_with('#') => {
                    let code = if let Some(h) =
                        ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X"))
                    {
                        u32::from_str_radix(h, 16).ok()
                    } else {
                        ent[1..].parse::<u32>().ok()
                    };
                    if let Some(c) = code.and_then(char::from_u32) {
                        out.push(c);
                        rest = &rest[e + 1..];
                        continue;
                    }
                    out.push('&');
                    rest = &rest[1..];
                    continue;
                }
                _ => {
                    out.push('&');
                    rest = &rest[1..];
                    continue;
                }
            };
            out.push_str(rep);
            rest = &rest[e + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Join paths and query references; preserve fragments and explicit URI schemes.
pub fn resolve(base: &str, href: &str) -> String {
    scan::resolve_url(base, href)
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. THE TEMPLATE — boilerplate detection and template baseline across crawl pages
// ─────────────────────────────────────────────────────────────────────────────

/// The fold over a crawl: block signature → how many pages carry it.
///
/// Append-only accumulator merge (counter). `insert_with(freq, sig, 1, |new, old| new + old)`.
/// A block signature appearing on `>= min_pages` pages is classified as recurring boilerplate/chrome.
/// Count merging is commutative and associative.
#[derive(Default)]
pub struct Template {
    pub freq: hashtrinity::Table<u64, u32>,
    pub pages: u32,
}

impl Template {
    pub fn new() -> Self {
        Template::default()
    }
    pub fn fold(&mut self, blocks: &[Block]) {
        self.pages = algebra::template_freq_add(self.pages, 1);
        let mut seen = hashtrinity::Table::new();
        for b in blocks {
            if !seen.has(&b.sig) {
                seen.mark(b.sig);
                self.freq.insert_with(b.sig, 1, algebra::template_freq_add);
            }
        }
    }
    #[inline]
    pub fn is_chrome(&self, sig: u64, min_pages: u32) -> bool {
        self.freq
            .get(&sig)
            .is_some_and(|&c| algebra::is_chrome(c, min_pages))
    }
}

/// Render content blocks to markdown — boilerplate / content separation.
/// Key-value map lookup and presence filtering drop recurring chrome blocks.
/// Retained blocks preserve order; this function does not deduplicate them.
pub fn render(
    blocks: &[Block],
    template: Option<&Template>,
    min_pages: u32,
) -> (String, usize, usize) {
    let mut out = String::new();
    let (mut kept, mut dropped) = (0, 0);
    for b in blocks {
        if let Some(t) = template {
            if t.is_chrome(b.sig, min_pages) {
                dropped += 1;
                continue;
            }
        }
        kept += 1;
        out.push_str(&b.md);
        out.push_str("\n\n");
    }
    (out.trim().to_string(), kept, dropped)
}

/// Extract all links across blocks.
/// Graph adjacency list merge aggregating all outbound page links.
pub fn links(blocks: &[Block]) -> Vec<String> {
    let mut out = Vec::new();
    for b in blocks {
        out.extend(b.links.iter().cloned());
    }
    out
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. THE FOLD-FAMILY READOUT — markdown chunks by certified seams
// ─────────────────────────────────────────────────────────────────────────────

/// One markdown chunk as byte offsets into the source markdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextChunk {
    pub start: usize,
    pub end: usize,
}

impl TextChunk {
    #[inline]
    pub fn as_str<'a>(&self, text: &'a str) -> &'a str {
        text[self.start..self.end].trim()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.start >= self.end
    }
}

/// The chunk index table. `chunk(i)` = direct key-value map lookup.
/// Pre-indexes text chunks into a table for O(1) random-access slice reads.
#[derive(Debug, Clone, Default)]
pub struct ChunkSeed {
    chunks: hashtrinity::Table<usize, TextChunk>,
    count: usize,
}

impl ChunkSeed {
    pub fn new() -> Self {
        ChunkSeed::default()
    }

    #[inline]
    fn push(&mut self, chunk: TextChunk) {
        self.chunks.put(self.count, chunk);
        self.count += 1;
    }

    /// Read chunk `i` in O(1): HashTrinity `get` on the chunk table.
    #[inline]
    pub fn chunk(&self, i: usize) -> Option<&TextChunk> {
        self.chunks.get(&i)
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.count
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = (usize, &TextChunk)> {
        (0..self.count).filter_map(|i| self.chunk(i).map(|chunk| (i, chunk)))
    }
}

/// Split clean markdown into a chunk table. Splits on markdown seams and boundaries;
/// each later chunk read is an O(1) table lookup.
pub fn chunk_markdown(markdown: &str, target_bytes: usize) -> ChunkSeed {
    let len = markdown.len();
    let mut seed = ChunkSeed::new();
    if len == 0 {
        return seed;
    }
    let target = target_bytes.max(1);
    if len <= target {
        seed.push(TextChunk { start: 0, end: len });
        return seed;
    }

    let mut start = 0usize;
    let mut last_seam: Option<usize> = None;
    let mut prev = '\0';
    for (i, c) in markdown.char_indices() {
        let end = i + c.len_utf8();
        if is_markdown_seam(c, prev) && end > start {
            last_seam = Some(end);
        }
        if end.saturating_sub(start) >= target {
            let cut = last_seam.filter(|&s| s > start).unwrap_or(end);
            seed.push(TextChunk { start, end: cut });
            start = cut;
            last_seam = if is_markdown_seam(c, prev) && end > start {
                Some(end)
            } else {
                None
            };
        }
        prev = c;
    }
    if start < len {
        seed.push(TextChunk { start, end: len });
    }
    seed
}

fn is_markdown_seam(c: char, prev: char) -> bool {
    let class = break_class(c);
    let sentence = matches!(
        c,
        '.' | '!' | '?' | ';' | ':' | '。' | '！' | '？' | '；' | '：'
    );
    let para = c == '\n' && prev == '\n';
    let soft = matches!(class, Break::Soft) && !matches!(c, ' ' | '\t');
    sentence || para || matches!(class, Break::Mandatory) || soft
}

/// Text boundary behavior lifted from `termfold`'s zero-dependency UAX-14 core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Break {
    None,
    Soft,
    Mandatory,
}

fn break_class(c: char) -> Break {
    match c {
        '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}' => {
            Break::Mandatory
        }
        '\u{00A0}' | '\u{202F}' | '\u{2060}' => Break::None,
        ' ' | '\t' | '\u{200B}' => Break::Soft,
        '-' | '\u{2010}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '/' => Break::Soft,
        c if is_ideograph(c) => Break::Soft,
        _ => Break::None,
    }
}

fn is_ideograph(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF |
        0x2E80..=0x2FFF |
        0x3040..=0x30FF |
        0x3400..=0x4DBF |
        0x4E00..=0x9FFF |
        0xAC00..=0xD7AF |
        0xF900..=0xFAFF |
        0x20000..=0x2FA1F
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_markdown_tiles_without_losing_bytes() {
        let md = "# Title\n\nFirst sentence. Second sentence. Third sentence.\n\nTail.";
        let chunks = chunk_markdown(md, 24);
        assert!(chunks.len() > 1);
        assert_eq!(chunks.chunk(0).unwrap().start, 0);
        assert_eq!(chunks.chunk(chunks.len() - 1).unwrap().end, md.len());
        let mut last = 0;
        for (_, chunk) in chunks.iter() {
            assert_eq!(chunk.start, last);
            last = chunk.end;
        }
    }

    #[test]
    fn chunk_markdown_keeps_utf8_boundaries() {
        let md = "Intro。第二段は長い。Tail paragraph with words.";
        let chunks = chunk_markdown(md, 10);
        for (_, c) in chunks.iter() {
            assert!(md.is_char_boundary(c.start));
            assert!(md.is_char_boundary(c.end));
            assert!(!c.as_str(md).is_empty());
        }
    }

    #[test]
    fn chunk_read_is_table_get() {
        let md = "First sentence. Second sentence. Third sentence.";
        let chunks = chunk_markdown(md, 16);
        assert_eq!(chunks.chunk(0).unwrap().as_str(md), "First sentence.");
    }

    #[test]
    fn mismatched_drop_close_tags_do_not_leak_subtrees() {
        let html = "<nav><div></header>This is inside nav and must not leak!</div></nav><p>Real Content</p>";
        let blocks = to_blocks(html, "https://example.com/");
        let (md, _, _) = render(&blocks, None, 1);
        assert!(
            !md.contains("must not leak"),
            "Mismatched close tag leaked nav content!"
        );
        assert!(md.contains("Real Content"), "Real content was lost!");
    }

    #[test]
    fn resolve_preserves_dangerous_and_non_http_schemes() {
        let base = "https://example.com/dir/page";
        assert_eq!(
            resolve(base, "data:text/html;base64,AAA"),
            "data:text/html;base64,AAA"
        );
        assert_eq!(resolve(base, "javascript:alert(1)"), "javascript:alert(1)");
        assert_eq!(
            resolve(base, "blob:https://example.com/uuid"),
            "blob:https://example.com/uuid"
        );
        assert_eq!(
            resolve(base, "mailto:test@example.com"),
            "mailto:test@example.com"
        );
        assert_eq!(resolve(base, "tel:+1234567890"), "tel:+1234567890");
        assert_eq!(resolve(base, "subpage"), "https://example.com/dir/subpage");
        assert_eq!(resolve(base, "/root"), "https://example.com/root");
    }

    #[test]
    fn next_data_hydration_payload_unpacks_when_body_is_empty() {
        let html = r#"<html><head>
            <script id="__NEXT_DATA__" type="application/json">
            {"props":{"pageProps":{"title":"Hydrated Post","content":"This content was extracted directly from Next.js hydration payload without executing React."}}}
            </script>
        </head><body><div id="__next"></div></body></html>"#;
        let blocks = to_blocks(html, "https://example.com/");
        let (md, _, _) = render(&blocks, None, 1);
        assert!(md.contains("# Hydrated Post"));
        assert!(md.contains("This content was extracted directly from Next.js hydration payload without executing React."));
    }

    #[test]
    fn json_ld_hydration_payload_unpacks_when_body_is_empty() {
        let html = r#"<html><head>
            <script type="application/ld+json">
            {"@context":"https://schema.org","@type":"NewsArticle","headline":"Breaking Tech News","articleBody":"Full story details unpacked from structured metadata."}
            </script>
        </head><body><div id="root"></div></body></html>"#;
        let blocks = to_blocks(html, "https://example.com/");
        let (md, _, _) = render(&blocks, None, 1);
        assert!(md.contains("# Breaking Tech News"));
        assert!(md.contains("Full story details unpacked from structured metadata."));
    }
}

#[cfg(test)]
mod signature_review {
    use super::norm_sig;

    // Materialise the previous Unicode normalisation before an independent
    // chunk fold. This checks exact signatures, not just retained prose.
    fn reference(text: &str) -> u64 {
        let mut bytes = Vec::new();
        let mut space = true;
        for character in text.chars() {
            if character.is_whitespace() {
                if !space {
                    bytes.push(b' ');
                    space = true;
                }
            } else {
                bytes.extend(character.to_lowercase().collect::<String>().bytes());
                space = false;
            }
        }
        fn combine(a: u64, b: u64) -> u64 {
            let product = u128::from(a) * u128::from(b);
            (product as u64) ^ ((product >> 64) as u64) ^ a.wrapping_sub(b)
        }
        let mut hash: u64 = 0x9E37_79B9_7F4A_7C15;
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            hash = combine(
                hash.wrapping_add(u64::from_le_bytes(word)),
                0xD6E8_FEB8_6659_FD93,
            );
        }
        combine(hash, 0x9E37_79B9_7F4A_7C15)
    }

    #[test]
    fn all_ascii_signature_bytes_match_previous_reference() {
        let text: String = (0u8..=127).map(char::from).collect();
        assert_eq!(norm_sig(&text), reference(&text));
        for size in 0..=25 {
            let text = "AbCDefGhIjKLMnOpQrSTuvWXyz"[..size].to_string();
            assert_eq!(norm_sig(&text), reference(&text), "size {size}");
        }
    }

    #[test]
    fn unicode_and_whitespace_signatures_match_previous_reference() {
        for text in [
            "",
            " \t\n\r",
            "  A B  ",
            "A\u{b}B\u{c}C",
            "ÄΣİẞ",
            "A\u{a0}B\u{2003}C",
            "世界 ABC 🌍",
            "1234567Ä",
            "12345678İ",
            "ΣΣ σς",
        ] {
            assert_eq!(norm_sig(text), reference(text), "{text:?}");
        }
    }
}
