#[path = "../proof/extract_algebra.rs"]
mod algebra;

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

/// Chrome subtrees dropped wholesale — never content.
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
    prefix: String,             // pending block prefix (#, -, > …)
    drop_stack: Vec<DropTag>,   // containment stack: cannot be fooled by mismatched closing tags
    hidden_stack: Vec<Vec<u8>>, // tag stack for display:none, visibility:hidden, aria-hidden
    pre_depth: i32,             // inside <pre> (verbatim)
    list_depth: usize,
    blockquote_depth: usize,
    ordered: Vec<bool>,
    emph: Vec<u8>, // emphasis stack: 1 = *, 2 = **
    href_stack: Vec<String>,
    sp: bool, // last char was space (inline whitespace collapse)
}

impl Walk {
    #[inline]
    fn is_dropping(&self) -> bool {
        !self.drop_stack.is_empty() || !self.hidden_stack.is_empty()
    }

    fn flush(&mut self) {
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
}

#[derive(Debug, Clone)]
struct HydrationPayload {
    kind: HydrationKind,
    json: String,
}

#[cfg(feature = "native")]
fn unpack_hydration_to_blocks(hydrations: &[HydrationPayload], w: &mut Walk) {
    for h in hydrations {
        match h.kind {
            HydrationKind::JsonLd => {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&h.json) {
                    if let Some(headline) = val
                        .get("headline")
                        .or_else(|| val.get("name"))
                        .and_then(serde_json::Value::as_str)
                    {
                        w.flush();
                        w.prefix = "# ".to_string();
                        w.push_text(headline, false);
                        w.flush();
                    }
                    if let Some(desc) = val.get("description").and_then(serde_json::Value::as_str) {
                        w.flush();
                        w.push_text(desc, false);
                        w.flush();
                    }
                    if let Some(body) = val.get("articleBody").and_then(serde_json::Value::as_str) {
                        w.flush();
                        w.push_text(body, false);
                        w.flush();
                    }
                }
            }
            HydrationKind::NextData => {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&h.json) {
                    let props = val
                        .get("props")
                        .and_then(|p| p.get("pageProps"))
                        .unwrap_or(&val);
                    extract_json_content_recursively(props, w, 0);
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
                if let Some(pos) = h.json.find('{') {
                    if let Some(end_pos) = h.json.rfind('}') {
                        let json_part = &h.json[pos..=end_pos];
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_part) {
                            extract_json_content_recursively(&val, w, 0);
                        }
                    }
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

fn extract_rsc_stream_content(script: &str, w: &mut Walk) {
    let mut search_from = 0;
    while let Some(push_idx) = script[search_from..].find("push([") {
        let abs_push = search_from + push_idx + "push([".len();
        if let Some(comma_idx) = script[abs_push..].find(',') {
            let chunk_start = abs_push + comma_idx + 1;
            if let Some(q_start_rel) = script[chunk_start..].find('"') {
                let s_start = chunk_start + q_start_rel + 1;
                let bytes = script.as_bytes();
                let mut s_end = s_start;
                let mut escaped = false;
                while s_end < bytes.len() {
                    if escaped {
                        escaped = false;
                    } else if bytes[s_end] == b'\\' {
                        escaped = true;
                    } else if bytes[s_end] == b'"' {
                        break;
                    }
                    s_end += 1;
                }
                if s_end < bytes.len() {
                    let raw_chunk = &script[s_start..s_end];
                    let unescaped = unescape_json_string(raw_chunk);
                    let json_payload =
                        if let Some(bracket_idx) = unescaped.find(|c| c == '[' || c == '{') {
                            &unescaped[bracket_idx..]
                        } else {
                            &unescaped
                        };
                    #[cfg(feature = "native")]
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_payload) {
                        extract_json_content_recursively(&val, w, 0);
                    }
                    search_from = s_end + 1;
                    continue;
                }
            }
        }
        search_from = abs_push;
    }
}

fn unescape_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                match next {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let hex: String = chars.by_ref().take(4).collect();
                        if let Ok(code) = u32::from_str_radix(&hex, 16) {
                            if let Some(ch) = char::from_u32(code) {
                                out.push(ch);
                            }
                        }
                    }
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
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
fn unpack_hydration_to_blocks(hydrations: &[HydrationPayload], w: &mut Walk) {
    for h in hydrations {
        if let Some(headline) = extract_simple_json_field(&h.json, "headline")
            .or_else(|| extract_simple_json_field(&h.json, "title"))
        {
            w.flush();
            w.prefix = "# ".to_string();
            w.push_text(&headline, false);
            w.flush();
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

/// **The one pass.** Walk the bytes; tags are byte-slices (no allocation); emit markdown blocks.
pub fn to_blocks(html: &str, base: &str) -> Vec<Block> {
    let b = html.as_bytes();
    let n = b.len();
    let mut i = 0;
    let mut hydrations: Vec<HydrationPayload> = Vec::new();
    let mut w = Walk {
        blocks: Vec::new(),
        cur: String::new(),
        cur_links: Vec::new(),
        prefix: String::new(),
        drop_stack: Vec::new(),
        hidden_stack: Vec::new(),
        pre_depth: 0,
        list_depth: 0,
        blockquote_depth: 0,
        ordered: Vec::new(),
        emph: Vec::new(),
        href_stack: Vec::new(),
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
            // tag name
            let mut j = start;
            while j < n && !matches!(b[j], b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/') {
                j += 1;
            }
            let tag = &b[start..j.min(n)];
            // find the end of the tag
            let mut k = j;
            while k < n && b[k] != b'>' {
                k += 1;
            }
            if k >= n {
                break;
            }
            let attr_region = &b[j..k]; // raw attrs (sliced, not parsed unless needed)
            let self_close = k > start && b[k - 1] == b'/';
            i = k + 1;

            if close {
                handle_close(&mut w, tag);
            } else {
                // raw-text: skip script/style content verbatim
                if (eqi(tag, b"script") || eqi(tag, b"style")) && !self_close {
                    let end = if eqi(tag, b"script") {
                        b"</script" as &[u8]
                    } else {
                        b"</style"
                    };
                    let end_pos = find_ci(b, i, end).map_or(n, |e| e);
                    if eqi(tag, b"script") {
                        let id = attr_val(attr_region, b"id");
                        let typ = attr_val(attr_region, b"type");
                        let has_svelte = has_attr_name(attr_region, b"data-sveltekit-fetched")
                            || has_attr_name(attr_region, b"data-sveltekit-hydrate");

                        let raw_slice = &b[i..end_pos];
                        let is_rsc = find_ci(raw_slice, 0, b"self.__next_f.push").is_some()
                            || find_ci(raw_slice, 0, b"__next_f.push").is_some();
                        let is_remix = find_ci(raw_slice, 0, b"__remixContext").is_some();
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
                            None
                        };

                        if let Some(kind) = kind {
                            if let Ok(raw_json) = std::str::from_utf8(raw_slice) {
                                hydrations.push(HydrationPayload {
                                    kind,
                                    json: raw_json.trim().to_string(),
                                });
                            }
                        }
                    }
                    i = end_pos;
                    continue;
                }
                handle_open(&mut w, tag, attr_region, base, self_close);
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
    w.flush();
    let word_count: usize = w
        .blocks
        .iter()
        .map(|b| b.md.split_whitespace().count())
        .sum();
    if (w.blocks.is_empty() || word_count < 50) && !hydrations.is_empty() {
        unpack_hydration_to_blocks(&hydrations, &mut w);
    }
    w.blocks
}

fn has_attr_name(attrs: &[u8], key: &[u8]) -> bool {
    let n = attrs.len();
    let mut i = 0;
    while i < n {
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        let ks = i;
        while i < n
            && attrs[i] != b'='
            && !attrs[i].is_ascii_whitespace()
            && attrs[i] != b'/'
            && attrs[i] != b'>'
        {
            i += 1;
        }
        let k = &attrs[ks..i];
        if !k.is_empty() && eqi(k, key) {
            return true;
        }
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < n && attrs[i] == b'=' {
            i += 1;
            while i < n && attrs[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < n && (attrs[i] == b'"' || attrs[i] == b'\'') {
                let q = attrs[i];
                i += 1;
                while i < n && attrs[i] != q {
                    i += 1;
                }
                if i < n {
                    i += 1;
                }
            } else {
                while i < n && !attrs[i].is_ascii_whitespace() && attrs[i] != b'>' {
                    i += 1;
                }
            }
        } else if i == ks {
            i += 1;
        }
    }
    false
}

fn is_hidden_element(attrs: &[u8]) -> bool {
    if attrs.is_empty() {
        return false;
    }
    if has_attr_name(attrs, b"hidden") {
        return true;
    }
    let aria_hidden = attr_val(attrs, b"aria-hidden");
    if aria_hidden.eq_ignore_ascii_case("true") {
        return true;
    }
    let typ = attr_val(attrs, b"type");
    if typ.eq_ignore_ascii_case("hidden") {
        return true;
    }
    let id = attr_val(attrs, b"id");
    if id.eq_ignore_ascii_case("wm-ipp-base")
        || id.eq_ignore_ascii_case("wm-ipp")
        || id.eq_ignore_ascii_case("donations")
        || id.eq_ignore_ascii_case("wayback-toolbar")
        || id.eq_ignore_ascii_case("__VIEWSTATE")
        || id.eq_ignore_ascii_case("__EVENTVALIDATION")
    {
        return true;
    }
    let class = attr_val(attrs, b"class");
    let c = class.to_ascii_lowercase();
    if c.contains("wm-ipp")
        || c.contains("wb-autocomplete-suggestions")
        || c.contains("advert")
        || c.contains("ad-banner")
        || c.contains("cookie-banner")
        || c.contains("cookie-consent")
    {
        return true;
    }
    let style = attr_val(attrs, b"style");
    if !style.is_empty() {
        let clean: String = style
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        if clean.contains("display:none")
            || clean.contains("visibility:hidden")
            || clean.contains("font-size:0px")
            || clean.contains("font-size:0pt")
            || clean.contains("font-size:0;")
            || clean.ends_with("font-size:0")
        {
            return true;
        }
    }
    false
}

fn is_aspnet_form(attrs: &[u8]) -> bool {
    let id = attr_val(attrs, b"id");
    if id.eq_ignore_ascii_case("aspnetForm")
        || id.eq_ignore_ascii_case("form1")
        || id.eq_ignore_ascii_case("aspnet_form")
    {
        return true;
    }
    let name = attr_val(attrs, b"name");
    if name.eq_ignore_ascii_case("aspnetForm")
        || name.eq_ignore_ascii_case("form1")
        || name.eq_ignore_ascii_case("aspnet_form")
    {
        return true;
    }
    if has_attr_name(attrs, b"runat") {
        return true;
    }
    let action = attr_val(attrs, b"action");
    if action.ends_with(".aspx") || action.contains(".aspx?") {
        return true;
    }
    false
}

#[inline]
fn is_void_tag(tag: &[u8]) -> bool {
    eqi(tag, b"area")
        || eqi(tag, b"base")
        || eqi(tag, b"br")
        || eqi(tag, b"col")
        || eqi(tag, b"embed")
        || eqi(tag, b"hr")
        || eqi(tag, b"img")
        || eqi(tag, b"input")
        || eqi(tag, b"link")
        || eqi(tag, b"meta")
        || eqi(tag, b"param")
        || eqi(tag, b"source")
        || eqi(tag, b"track")
        || eqi(tag, b"wbr")
}

fn handle_open(w: &mut Walk, tag: &[u8], attrs: &[u8], base: &str, self_close: bool) {
    if eqi(tag, b"form") && is_aspnet_form(attrs) {
        w.flush();
        w.prefix.clear();
        return;
    }
    if let Some(drop_tag) = DropTag::from_tag(tag) {
        if !self_close {
            w.drop_stack.push(drop_tag);
        }
        return;
    }
    if eqi(tag, b"noframes") {
        if !self_close {
            w.hidden_stack.push(tag.to_ascii_lowercase());
        }
        return;
    }
    if is_hidden_element(attrs) {
        if !self_close && !is_void_tag(tag) {
            w.hidden_stack.push(tag.to_ascii_lowercase());
        }
        return;
    }
    if w.is_dropping() {
        return;
    }
    if let Some(lvl) = heading_level(tag) {
        w.flush();
        w.prefix = format!("{} ", "#".repeat(lvl as usize));
        return;
    }
    match tag {
        b"p" | b"div" | b"section" | b"article" | b"main" | b"dd" | b"dt" | b"figcaption" => {
            w.flush();
            w.prefix.clear();
        }
        b"blockquote" => {
            w.flush();
            w.prefix.clear();
            w.blockquote_depth += 1;
        }
        b"ul" => {
            w.ordered.push(false);
            w.list_depth += 1;
        }
        b"ol" => {
            w.ordered.push(true);
            w.list_depth += 1;
        }
        b"li" => {
            w.flush();
            let ind = "  ".repeat(w.list_depth.saturating_sub(1));
            let mark = if *w.ordered.last().unwrap_or(&false) {
                "1. "
            } else {
                "- "
            };
            w.prefix = format!("{ind}{mark}");
        }
        b"pre" => {
            w.flush();
            w.pre_depth += 1;
            w.cur.push_str("```\n");
        }
        b"code" if w.pre_depth == 0 => w.cur.push('`'),
        b"code" if w.cur.starts_with("```\n") => {
            let class = attr_val(attrs, b"class");
            if let Some(lang) = class.split_ascii_whitespace().find_map(|c| {
                c.strip_prefix("language-")
                    .or_else(|| c.strip_prefix("lang-"))
                    .filter(|s| !s.is_empty() && !s.contains('`'))
            }) {
                w.cur.insert_str(3, lang);
            }
        }
        b"a" => {
            let href = attr_val(attrs, b"href");
            w.cur.push('[');
            w.href_stack.push(resolve(base, &href));
            w.sp = false;
        }
        b"img" => {
            let src = attr_val(attrs, b"src");
            if !src.is_empty() {
                let alt = attr_val(attrs, b"alt");
                let is_spacer = alt.is_empty()
                    && (src.contains("spacer")
                        || src.contains("pixel")
                        || src.contains("blank.gif")
                        || attr_val(attrs, b"width") == "1");
                if !is_spacer {
                    w.cur
                        .push_str(&format!("![{alt}]({})", resolve(base, &src)));
                    w.sp = false;
                }
            }
        }
        b"strong" | b"b" => {
            w.cur.push_str("**");
            w.emph.push(2);
            w.sp = false;
        }
        b"em" | b"i" => {
            w.cur.push('*');
            w.emph.push(1);
            w.sp = false;
        }
        b"br" => {
            w.cur.push_str("  \n");
            w.sp = true;
        }
        b"hr" => {
            w.flush();
            w.cur.push_str("---");
            w.flush();
        }
        b"tr" => {
            w.flush();
            w.prefix.clear();
            w.cur.push_str("| ");
            w.sp = true;
        }
        b"td" | b"th" => {
            w.cur.push_str(" | ");
            w.sp = true;
        }
        _ => {}
    }
}

fn handle_close(w: &mut Walk, tag: &[u8]) {
    if let Some(drop_tag) = DropTag::from_tag(tag) {
        if let Some(pos) = w.drop_stack.iter().rposition(|&t| t == drop_tag) {
            w.drop_stack.truncate(pos);
        }
        return;
    }
    if let Some(pos) = w.hidden_stack.iter().rposition(|t| eqi(t, tag)) {
        w.hidden_stack.truncate(pos);
        return;
    }
    if w.is_dropping() {
        return;
    }
    if heading_level(tag).is_some() {
        w.flush();
        w.prefix.clear();
        return;
    }
    match tag {
        b"blockquote" => {
            w.flush();
            w.prefix.clear();
            w.blockquote_depth = w.blockquote_depth.saturating_sub(1);
        }
        b"p" | b"div" | b"section" | b"article" | b"main" | b"li" | b"dd" | b"dt"
        | b"figcaption" | b"tr" | b"form" => {
            w.flush();
            w.prefix.clear();
        }
        b"ul" | b"ol" => {
            w.ordered.pop();
            w.list_depth = w.list_depth.saturating_sub(1);
        }
        b"pre" => {
            w.cur.push_str("\n```");
            w.pre_depth = (w.pre_depth - 1).max(0);
            w.flush();
        }
        b"code" if w.pre_depth == 0 => w.cur.push('`'),
        b"a" => {
            let href = w.href_stack.pop().unwrap_or_default();
            w.cur.push_str(&format!("]({href})"));
            if !href.is_empty() {
                w.cur_links.push(href);
            }
            w.sp = false;
        }
        b"strong" | b"b" | b"em" | b"i" => {
            if let Some(m) = w.emph.pop() {
                w.cur.push_str(if m == 2 { "**" } else { "*" });
            }
            w.sp = false;
        }
        _ => {}
    }
}

// ── byte helpers (no allocation) ──
#[inline]
fn eqi(a: &[u8], b: &[u8]) -> bool {
    a.eq_ignore_ascii_case(b)
}
#[inline]
fn memchr(b: &[u8], from: usize, c: u8) -> Option<usize> {
    b[from..].iter().position(|&x| x == c).map(|p| p + from)
}
#[inline]
fn find(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    b[from..]
        .windows(pat.len())
        .position(|w| w == pat)
        .map(|p| p + from)
}
fn find_ci(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    b[from..]
        .windows(pat.len())
        .position(|w| w.eq_ignore_ascii_case(pat))
        .map(|p| p + from)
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
/// Widening 128-bit product folded into 64 bits with no zero-fiber cancellation.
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

    for c in s.chars() {
        if c.is_whitespace() {
            if !sp {
                push_byte(b' ', &mut h, &mut word, &mut word_len);
                sp = true;
            }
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

/// Resolve a possibly-relative URL against a base.
pub fn resolve(base: &str, href: &str) -> String {
    let trimmed = href.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return trimmed.to_string();
    }
    // Filter non-web and dangerous schemes so they never become relative HTTP paths
    if trimmed.starts_with("javascript:")
        || trimmed.starts_with("data:")
        || trimmed.starts_with("blob:")
        || trimmed.starts_with("vbscript:")
        || trimmed.starts_with("file:")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("tel:")
    {
        return trimmed.to_string();
    }
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("//")
    {
        return trimmed.to_string();
    }
    let scheme_end = base.find("://").map(|p| p + 3).unwrap_or(0);
    let host_end = base[scheme_end..]
        .find('/')
        .map(|p| scheme_end + p)
        .unwrap_or(base.len());
    let origin = &base[..host_end];
    if let Some(rest) = trimmed.strip_prefix('/') {
        format!("{origin}/{rest}")
    } else {
        let dir_end = base
            .rfind('/')
            .filter(|&p| p > host_end)
            .unwrap_or(base.len());
        format!("{}/{trimmed}", &base[..dir_end])
    }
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
/// Only unique content blocks pass through to the final output.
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
