//! One page's raw HTML, read once: anchors with where they sit, forms, subresource references,
//! image candidates with their declared attributes, element ids, meta tags, preconnect hints,
//! mobile alternates, iframes and inline style bodies. Facts only; nothing here judges the page.

use super::html::{decode_entities, tokenize, Tag, Token};
use std::collections::HashSet;

/// Anchors recorded per page. Further `<a>` elements are not recorded.
pub const ANCHOR_CAP: usize = 5000;
/// Characters kept from one anchor's text.
const ANCHOR_TEXT_CAP: usize = 300;
/// Raw bytes buffered from one anchor's text before it is closed.
const TEXT_BUFFER_CAP: usize = 4096;
/// Substrings that mark a form as carrying a bot challenge.
const CAPTCHA_MARKERS: [&str; 5] = [
    "g-recaptcha",
    "h-captcha",
    "cf-turnstile",
    "captcha",
    "data-sitekey",
];

/// One `<a>` element as written.
#[derive(Debug, Clone, Default)]
pub struct RawAnchor {
    /// The `href` as written, trimmed; empty when absent.
    pub href: String,
    /// Text content, entity-decoded, whitespace collapsed, at most 300 characters.
    pub text: String,
    /// Lowercase `rel` tokens.
    pub rel: Vec<String>,
    pub aria_label: Option<String>,
    pub title: Option<String>,
    pub has_onclick: bool,
    /// Inside a `<nav>` or `<header>` element.
    pub in_nav: bool,
    /// Inside a `<footer>` element.
    pub in_footer: bool,
    /// Inside a `<main>` or `<article>` element.
    pub in_main: bool,
    /// Set when the anchor contains an `<img>`: its `alt`, or an empty string when it has none.
    pub wraps_image_alt: Option<String>,
}

/// One `<form>` element as written.
#[derive(Debug, Clone, Default)]
pub struct RawForm {
    /// Lowercase `method`; `get` when absent.
    pub method: String,
    /// The `action` attribute as written, trimmed; `None` when absent.
    pub action: Option<String>,
    pub has_password: bool,
    /// Names of the `input`, `select` and `textarea` controls, in order.
    pub input_names: Vec<String>,
    pub has_captcha_marker: bool,
}

/// Attributes of the element that declares a subresource. A fact of the markup only.
#[derive(Debug, Clone, Default)]
pub struct SubMarkup {
    /// The element sits inside `<head>`.
    pub in_head: bool,
    pub media: Option<String>,
    /// `async` is present.
    pub is_async: bool,
    /// `defer` is present.
    pub is_defer: bool,
    /// `type="module"`.
    pub is_module: bool,
    /// Lowercase `rel`.
    pub rel: Option<String>,
    /// Lowercase `as`.
    pub as_attr: Option<String>,
    /// Lowercase `fetchpriority`.
    pub fetchpriority: Option<String>,
    /// Lowercase `crossorigin`; an empty attribute reads as `anonymous`.
    pub crossorigin: Option<String>,
}

/// One subresource reference, before resolution against the page.
#[derive(Debug, Clone)]
pub struct RawSub {
    pub kind: &'static str,
    pub raw: String,
    pub markup: SubMarkup,
}

/// A `<link rel="preconnect">` or `rel="dns-prefetch"`, as written.
#[derive(Debug, Clone)]
pub struct RawHint {
    pub rel: &'static str,
    pub raw: String,
    pub crossorigin: bool,
}

/// A `<link rel="alternate" media="...">`, as written.
#[derive(Debug, Clone)]
pub struct RawAlternate {
    pub href: String,
    pub media: String,
}

/// An `<iframe>`, as written.
#[derive(Debug, Clone)]
pub struct RawIframe {
    pub src: String,
    pub title: Option<String>,
    pub loading: Option<String>,
}

/// The attributes an element declares for one image candidate.
#[derive(Debug, Clone, Default)]
pub struct RawUse {
    pub raw: String,
    pub width_attr: Option<String>,
    pub height_attr: Option<String>,
    pub alt: Option<String>,
    pub loading: Option<String>,
    pub decoding: Option<String>,
    pub fetchpriority: Option<String>,
    pub srcset: bool,
    pub sizes: bool,
    pub in_picture: bool,
    pub in_figure_with_caption: bool,
}

/// Everything read from one page's HTML.
#[derive(Debug, Clone, Default)]
pub struct PageScan {
    /// The first non-empty `<base href>`, as written.
    pub base_href: Option<String>,
    pub anchors: Vec<RawAnchor>,
    pub forms: Vec<RawForm>,
    pub subs: Vec<RawSub>,
    pub uses: Vec<RawUse>,
    /// Every `id`, and every `<a name>`.
    pub ids: HashSet<String>,
    /// `(property or name, content)` for every meta tag with both, names lowercase.
    pub meta: Vec<(String, String)>,
    /// `<link rel="preconnect">` and `dns-prefetch` hints, in document order.
    pub hints: Vec<RawHint>,
    /// `<link rel="alternate" media>` elements, in document order.
    pub alternates: Vec<RawAlternate>,
    /// Every `<iframe>`, in document order.
    pub iframes: Vec<RawIframe>,
    /// The bodies of inline `<style>` elements, at most 64, each cut to 1 MiB.
    pub inline_css: Vec<String>,
}

/// Inline `<style>` bodies kept per page.
const INLINE_CSS_CAP: usize = 64;
/// Bytes kept from one inline `<style>` body.
const INLINE_CSS_BYTES: usize = 1024 * 1024;

/// Read one page. Never fails; malformed markup gives partial facts.
pub fn scan(html: &str) -> PageScan {
    let mut s = Scanner::default();
    // True right after a `<style>` open tag, so that its raw body is the next token.
    let mut style_next = false;
    for tok in tokenize(html) {
        match tok {
            Token::Open(tag) => {
                style_next = tag.name == "style";
                s.open(&tag);
            }
            Token::Close(tag) => {
                style_next = false;
                s.close(&tag);
            }
            Token::Text(t) => {
                style_next = false;
                s.text(t);
            }
            Token::Raw(body) => {
                if style_next && s.out.inline_css.len() < INLINE_CSS_CAP {
                    let cut = body.len().min(INLINE_CSS_BYTES);
                    let end = (0..=cut)
                        .rev()
                        .find(|&i| body.is_char_boundary(i))
                        .unwrap_or(0);
                    s.out.inline_css.push(body[..end].to_string());
                }
                style_next = false;
            }
        }
    }
    s.finish()
}

/// Sources collected inside a `<picture>`: (url, has srcset, has sizes), plus its `<img>`.
#[derive(Default)]
struct Picture {
    sources: Vec<(String, bool, bool)>,
    img: Option<Tag>,
}

#[derive(Default)]
struct Scanner {
    out: PageScan,
    /// Open `<head>` elements.
    head: usize,
    nav: usize,
    footer: usize,
    main: usize,
    anchor: Option<RawAnchor>,
    form: Option<RawForm>,
    picture: Option<Picture>,
    /// Open figures: index of their first use, and whether a figcaption was seen.
    figures: Vec<(usize, bool)>,
    /// Open media containers, `video` or `audio`.
    media: Vec<&'static str>,
}

impl Scanner {
    fn open(&mut self, tag: &Tag) {
        if let Some(id) = tag.attr("id").filter(|v| !v.is_empty()) {
            self.out.ids.insert(id.to_string());
        }
        if let Some(form) = self.form.as_mut() {
            if !form.has_captcha_marker && tag_has_captcha(tag) {
                form.has_captcha_marker = true;
            }
        }
        match tag.name.as_str() {
            "head" => self.head += 1,
            "base" => {
                if self.out.base_href.is_none() {
                    self.out.base_href = non_empty(tag.attr("href"));
                }
            }
            "a" => {
                if let Some(name) = non_empty(tag.attr("name")) {
                    self.out.ids.insert(name);
                }
                self.end_anchor();
                if self.out.anchors.len() < ANCHOR_CAP {
                    self.anchor = Some(RawAnchor {
                        href: tag.attr("href").unwrap_or("").trim().to_string(),
                        rel: tokens(tag.attr("rel")),
                        aria_label: tag.attr("aria-label").map(str::to_string),
                        title: tag.attr("title").map(str::to_string),
                        has_onclick: tag.attr("onclick").is_some(),
                        in_nav: self.nav > 0,
                        in_footer: self.footer > 0,
                        in_main: self.main > 0,
                        ..Default::default()
                    });
                }
            }
            "img" => {
                if let Some(a) = self.anchor.as_mut() {
                    if a.wraps_image_alt.is_none() {
                        a.wraps_image_alt = Some(tag.attr("alt").unwrap_or("").to_string());
                    }
                }
                let in_picture = self.picture.is_some();
                if let Some(p) = self.picture.as_mut() {
                    if p.img.is_none() {
                        p.img = Some(tag.clone());
                    }
                }
                self.push_img(tag, in_picture);
            }
            "source" => {
                if let Some(kind) = self.media.last().copied() {
                    if let Some(src) = non_empty(tag.attr("src")) {
                        self.sub(kind, src, tag);
                    }
                } else if self.picture.is_some() {
                    let srcset = tag.attr("srcset").is_some();
                    let sizes = tag.attr("sizes").is_some();
                    for raw in candidates(tag) {
                        self.sub("image", raw.clone(), tag);
                        if let Some(p) = self.picture.as_mut() {
                            p.sources.push((raw, srcset, sizes));
                        }
                    }
                }
            }
            "video" | "audio" => {
                let kind: &'static str = if tag.name == "video" {
                    "video"
                } else {
                    "audio"
                };
                self.media.push(kind);
                if let Some(src) = non_empty(tag.attr("src")) {
                    self.sub(kind, src, tag);
                }
                if kind == "video" {
                    if let Some(poster) = non_empty(tag.attr("poster")) {
                        self.sub("image", poster, tag);
                    }
                }
            }
            "picture" => {
                if self.picture.is_none() {
                    self.picture = Some(Picture::default());
                }
            }
            "figure" => self.figures.push((self.out.uses.len(), false)),
            "figcaption" => {
                if let Some(f) = self.figures.last_mut() {
                    f.1 = true;
                }
            }
            "nav" | "header" => self.nav += 1,
            "footer" => self.footer += 1,
            "main" | "article" => self.main += 1,
            "form" => {
                if self.form.is_none() {
                    self.form = Some(RawForm {
                        method: non_empty(tag.attr("method"))
                            .map_or_else(|| "get".to_string(), |m| m.to_ascii_lowercase()),
                        action: tag.attr("action").map(|a| a.trim().to_string()),
                        ..Default::default()
                    });
                }
            }
            "input" | "select" | "textarea" => {
                if let Some(form) = self.form.as_mut() {
                    if let Some(name) = non_empty(tag.attr("name")) {
                        form.input_names.push(name);
                    }
                    if tag.name == "input"
                        && tag
                            .attr("type")
                            .is_some_and(|t| t.eq_ignore_ascii_case("password"))
                    {
                        form.has_password = true;
                    }
                }
            }
            "link" => {
                let rel = tokens(tag.attr("rel"));
                let href = non_empty(tag.attr("href"));
                if let Some(href) = href.clone() {
                    if let Some(kind) = link_kind(tag) {
                        self.sub(kind, href, tag);
                    }
                }
                for name in ["preconnect", "dns-prefetch"] {
                    if let (true, Some(raw)) = (rel.iter().any(|r| r == name), href.clone()) {
                        self.out.hints.push(RawHint {
                            rel: name,
                            raw,
                            crossorigin: tag.attr("crossorigin").is_some(),
                        });
                    }
                }
                if rel.iter().any(|r| r == "alternate") {
                    if let (Some(href), Some(media)) = (href, non_empty(tag.attr("media"))) {
                        self.out.alternates.push(RawAlternate { href, media });
                    }
                }
            }
            "meta" => {
                let key = tag
                    .attr("property")
                    .or_else(|| tag.attr("name"))
                    .map(|k| k.trim().to_ascii_lowercase());
                if let (Some(key), Some(content)) = (key, tag.attr("content")) {
                    if !key.is_empty() {
                        self.out.meta.push((key, content.trim().to_string()));
                    }
                }
            }
            "iframe" => {
                if let Some(src) = non_empty(tag.attr("src")) {
                    self.out.iframes.push(RawIframe {
                        src: src.clone(),
                        title: non_empty(tag.attr("title")),
                        loading: non_empty(tag.attr("loading")).map(|l| l.to_ascii_lowercase()),
                    });
                    self.sub("iframe", src, tag);
                }
            }
            "script" => {
                if let Some(src) = non_empty(tag.attr("src")) {
                    self.sub("script", src, tag);
                }
            }
            _ => {}
        }
        if let Some(style) = tag.attr("style") {
            for raw in css_urls(style) {
                self.sub("image", raw, tag);
            }
        }
    }

    /// Record one subresource reference with the markup of the element that declares it.
    fn sub(&mut self, kind: &'static str, raw: String, tag: &Tag) {
        let markup = self.markup_of(tag);
        self.out.subs.push(RawSub { kind, raw, markup });
    }

    fn markup_of(&self, tag: &Tag) -> SubMarkup {
        SubMarkup {
            in_head: self.head > 0,
            media: non_empty(tag.attr("media")),
            is_async: tag.attr("async").is_some(),
            is_defer: tag.attr("defer").is_some(),
            is_module: tag
                .attr("type")
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("module")),
            rel: non_empty(tag.attr("rel")).map(|r| r.to_ascii_lowercase()),
            as_attr: non_empty(tag.attr("as")).map(|a| a.to_ascii_lowercase()),
            fetchpriority: non_empty(tag.attr("fetchpriority")).map(|f| f.to_ascii_lowercase()),
            crossorigin: tag.attr("crossorigin").map(|c| {
                let c = c.trim().to_ascii_lowercase();
                if c.is_empty() {
                    "anonymous".to_string()
                } else {
                    c
                }
            }),
        }
    }

    fn close(&mut self, tag: &Tag) {
        match tag.name.as_str() {
            "head" => self.head = self.head.saturating_sub(1),
            "a" => self.end_anchor(),
            "nav" | "header" => self.nav = self.nav.saturating_sub(1),
            "footer" => self.footer = self.footer.saturating_sub(1),
            "main" | "article" => self.main = self.main.saturating_sub(1),
            "form" => {
                if let Some(form) = self.form.take() {
                    self.out.forms.push(form);
                }
            }
            "figure" => {
                if let Some((start, caption)) = self.figures.pop() {
                    for u in self.out.uses.iter_mut().skip(start) {
                        u.in_figure_with_caption = caption;
                    }
                }
            }
            "picture" => self.end_picture(),
            "video" | "audio" => {
                if let Some(i) = self.media.iter().rposition(|m| *m == tag.name.as_str()) {
                    self.media.remove(i);
                }
            }
            _ => {}
        }
    }

    fn text(&mut self, t: &str) {
        if let Some(a) = self.anchor.as_mut() {
            if a.text.len() < TEXT_BUFFER_CAP {
                a.text.push_str(t);
            }
        }
    }

    fn end_anchor(&mut self) {
        if let Some(mut a) = self.anchor.take() {
            a.text = finish_text(&a.text);
            self.out.anchors.push(a);
        }
    }

    fn end_picture(&mut self) {
        let Some(picture) = self.picture.take() else {
            return;
        };
        let img = picture.img;
        for (raw, srcset, sizes) in picture.sources {
            self.out
                .uses
                .push(use_from(raw, img.as_ref(), srcset, sizes, true));
        }
    }

    /// The candidates of an `<img>`: its `src` and every `srcset` entry.
    fn push_img(&mut self, tag: &Tag, in_picture: bool) {
        let srcset = tag.attr("srcset").is_some();
        let sizes = tag.attr("sizes").is_some();
        for raw in candidates(tag) {
            self.sub("image", raw.clone(), tag);
            self.out
                .uses
                .push(use_from(raw, Some(tag), srcset, sizes, in_picture));
        }
    }

    fn finish(mut self) -> PageScan {
        self.end_anchor();
        if let Some(form) = self.form.take() {
            self.out.forms.push(form);
        }
        self.end_picture();
        self.out
    }
}

/// The subresource kind a `<link>` element references, or `None` when it references none we probe.
fn link_kind(tag: &Tag) -> Option<&'static str> {
    let rel = tokens(tag.attr("rel"));
    let has = |t: &str| rel.iter().any(|r| r == t);
    if has("stylesheet") {
        Some("stylesheet")
    } else if rel.iter().any(|r| r.contains("icon")) {
        Some("icon")
    } else if has("manifest") {
        Some("manifest")
    } else if has("preload") || has("modulepreload") {
        Some(
            match tag
                .attr("as")
                .map(|a| a.trim().to_ascii_lowercase())
                .as_deref()
            {
                Some("font") => "font",
                Some("image") => "image",
                Some("style") => "stylesheet",
                Some("script") => "script",
                _ => "preload",
            },
        )
    } else {
        None
    }
}

fn tag_has_captcha(tag: &Tag) -> bool {
    tag.attrs.iter().any(|(k, v)| {
        let joined = format!("{k} {v}").to_ascii_lowercase();
        CAPTCHA_MARKERS.iter().any(|m| joined.contains(m))
    })
}

/// The src and every srcset URL of an `<img>` or `<source>`, trimmed, in order.
fn candidates(tag: &Tag) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(src) = non_empty(tag.attr("src")) {
        out.push(src);
    }
    if let Some(srcset) = tag.attr("srcset") {
        out.extend(srcset_urls(srcset));
    }
    out
}

/// The URL of each comma-separated srcset entry. Descriptors after the URL are dropped.
fn srcset_urls(srcset: &str) -> Vec<String> {
    srcset
        .split(',')
        .filter_map(|part| part.split_ascii_whitespace().next())
        .map(str::to_string)
        .collect()
}

/// Every `url(...)` in a style attribute, quotes removed. Data URLs are skipped.
fn css_urls(style: &str) -> Vec<String> {
    let lower = style.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(i) = lower[from..].find("url(") {
        let start = from + i + 4;
        let Some(end) = style[start..].find(')') else {
            break;
        };
        let raw = style[start..start + end]
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .trim();
        if !raw.is_empty() && !raw.starts_with("data:") {
            out.push(raw.to_string());
        }
        from = start + end + 1;
    }
    out
}

fn use_from(raw: String, img: Option<&Tag>, srcset: bool, sizes: bool, in_picture: bool) -> RawUse {
    let attr = |name: &str| img.and_then(|t| t.attr(name)).map(str::to_string);
    RawUse {
        raw,
        width_attr: attr("width"),
        height_attr: attr("height"),
        alt: attr("alt"),
        loading: attr("loading"),
        decoding: attr("decoding"),
        fetchpriority: attr("fetchpriority"),
        srcset,
        sizes: sizes || attr("sizes").is_some(),
        in_picture,
        in_figure_with_caption: false,
    }
}

fn non_empty(v: Option<&str>) -> Option<String> {
    v.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn tokens(v: Option<&str>) -> Vec<String> {
    v.unwrap_or("")
        .split_ascii_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .collect()
}

fn finish_text(raw: &str) -> String {
    decode_entities(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(ANCHOR_TEXT_CAP)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_record_their_place_and_text() {
        let html = r#"<nav><a href="/n">  Nav
            link </a></nav><main><a href="/m" rel="nofollow" onclick="x()">M</a>
            <a href="/i"><img src="/p.png" alt="pic"></a></main><footer><a href="/f">F</a></footer>"#;
        let s = scan(html);
        assert_eq!(s.anchors.len(), 4);
        assert!(s.anchors[0].in_nav && !s.anchors[0].in_main);
        assert_eq!(s.anchors[0].text, "Nav link");
        assert!(s.anchors[1].in_main && s.anchors[1].has_onclick);
        assert_eq!(s.anchors[1].rel, vec!["nofollow".to_string()]);
        assert_eq!(s.anchors[2].wraps_image_alt.as_deref(), Some("pic"));
        assert!(s.anchors[3].in_footer);
    }

    #[test]
    fn unclosed_anchor_is_closed_by_the_next_one() {
        let s = scan(r#"<a href="/one">one<a href="/two">two</a>"#);
        assert_eq!(s.anchors.len(), 2);
        assert_eq!(s.anchors[0].text, "one");
        assert_eq!(s.anchors[1].href, "/two");
    }

    #[test]
    fn collects_ids_forms_and_subresources() {
        let html = r#"<base href="/root/">
            <p id="intro"></p><a name="legacy"></a>
            <form action="/login" method="POST"><input type="password" name="pw"><input name="u"></form>
            <form method="get"><input name="q"><div class="g-recaptcha"></div></form>
            <link rel="apple-touch-icon" href="/t.png"><link rel="preload" as="font" href="/f.woff2">
            <link rel="manifest" href="/m.json"><script src="/s.js"></script>
            <iframe src="https://emb.test/x"></iframe>
            <div style="background: url('/bg.png') no-repeat, url(data:image/png;base64,AA)"></div>"#;
        let s = scan(html);
        assert_eq!(s.base_href.as_deref(), Some("/root/"));
        assert!(s.ids.contains("intro") && s.ids.contains("legacy"));
        assert_eq!(s.forms.len(), 2);
        assert_eq!(s.forms[0].method, "post");
        assert!(s.forms[0].has_password);
        assert_eq!(s.forms[0].input_names, vec!["pw", "u"]);
        assert!(s.forms[1].has_captcha_marker);
        let kinds: Vec<(&str, &str)> = s.subs.iter().map(|x| (x.kind, x.raw.as_str())).collect();
        assert!(kinds.contains(&("icon", "/t.png")));
        assert!(kinds.contains(&("font", "/f.woff2")));
        assert!(kinds.contains(&("manifest", "/m.json")));
        assert!(kinds.contains(&("script", "/s.js")));
        assert!(kinds.contains(&("iframe", "https://emb.test/x")));
        assert!(kinds.contains(&("image", "/bg.png")));
        assert!(!kinds.iter().any(|(_, r)| r.starts_with("data:")));
    }

    #[test]
    fn srcset_and_picture_candidates_become_uses() {
        let html = r#"<picture><source srcset="/a.avif 1x, /a2.avif 2x" type="image/avif">
            <img src="/a.jpg" srcset="/a-2x.jpg 2x, /a-3x.jpg 3x" width="10" height="20" alt="A" loading="lazy">
            </picture><figure><img src="/fig.png"><figcaption>cap</figcaption></figure>"#;
        let s = scan(html);
        let raws: Vec<&str> = s.uses.iter().map(|u| u.raw.as_str()).collect();
        for expected in [
            "/a.jpg",
            "/a-2x.jpg",
            "/a-3x.jpg",
            "/a.avif",
            "/a2.avif",
            "/fig.png",
        ] {
            assert!(raws.contains(&expected), "missing {expected}: {raws:?}");
        }
        let src_use = s
            .uses
            .iter()
            .find(|u| u.raw == "/a.avif")
            .expect("source use");
        assert!(src_use.in_picture && src_use.srcset);
        assert_eq!(src_use.width_attr.as_deref(), Some("10"));
        let img_use = s
            .uses
            .iter()
            .find(|u| u.raw == "/a-3x.jpg")
            .expect("img use");
        assert_eq!(img_use.loading.as_deref(), Some("lazy"));
        assert!(img_use.in_picture, "the img inside a picture is in_picture");
        let fig = s
            .uses
            .iter()
            .find(|u| u.raw == "/fig.png")
            .expect("figure use");
        assert!(fig.in_figure_with_caption);
    }

    #[test]
    fn malformed_markup_does_not_panic() {
        let inputs = [
            "<a href=\"unterminated",
            "<form><input name=",
            "<picture><source srcset=\"",
            "<video src=x><source src=\"y\"",
            "<style>body{background:url(",
            "<a href=\"é\">ü</a><img src='ö.png'",
            "</a></form></picture></figure></nav>",
        ];
        for html in inputs {
            let _ = scan(html);
        }
    }
}
