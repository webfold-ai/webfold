use super::{
    attr_text, attr_val, eqi, for_each_attr, has_attr_name, heading_level, is_void_tag, resolve,
    AriaHiddenPolicy, DropTag, FormContentPolicy, Walk,
};

#[derive(Default)]
pub(super) struct Containment {
    frames: Vec<Frame>,
    hidden: usize,
    aria_hidden: usize,
    hard: usize,
    soft: usize,
    main: usize,
    article: usize,
    ordinary_forms: usize,
    aria_hidden_policy: AriaHiddenPolicy,
    form_content_policy: FormContentPolicy,
}

struct Frame {
    tag: StoredTag,
    hidden: bool,
    aria_hidden: bool,
    hard: bool,
    soft: bool,
    main: bool,
    article: bool,
    ordinary_form: bool,
    code_line: bool,
    /// OR of the [`STORYBOOK_STATES`] show bits this element's class attribute carries;
    /// the parent side of the stylesheet's `:not(.show) > .block` visibility rule.
    shows: u8,
}

/// The four Storybook status blocks the page's own stylesheet hides with the child
/// state-toggle rule `:not(.sb-show-<block>) > .sb-<block> { display: none }`, as in the
/// case 39 frame capture. Each entry owns one bit: `(bit, block_class, show_class)`.
const STORYBOOK_STATES: [(u8, &str, &str); 4] = [
    (0b0001, "sb-nopreview", "sb-show-nopreview"),
    (0b0010, "sb-preparing-story", "sb-show-preparing-story"),
    (0b0100, "sb-preparing-docs", "sb-show-preparing-docs"),
    (0b1000, "sb-errordisplay", "sb-show-errordisplay"),
];

/// Class tokens the exclusion set below is asked about and **retains**: the element is
/// requested content, not page chrome, so the class match is vetoed for that token only.
///
/// `byline` is this review's one declared divergence from the reference extraction. The
/// 54-fixture Firecrawl `html-extractor` corpus carries `<p class="byline">By …</p>` in ten
/// `articles/*_001.html` inputs (`corpus/final/`); the reference removes the element, and
/// that is the only failing checkpoint in nine of the ten, because the byline is its
/// author's attribution line. Attribution is requested content — the exclusion set removes
/// consent, advertising and currency chrome, not the document's own metadata — so webfold
/// keeps the line and passes 785/785 on the same 54 fixtures. The ten comparator
/// differences are this policy, not a webfold defect; `paper/webfold.md` §6.1 records the
/// same reading. Witnessed by
/// `tests/visibility_policy_review.rs::visibility_byline_class_is_retained`, and controlled
/// by the `byline-retained` mutant in `tools/corpus_review/table_controls.py`, which must
/// be rejected: the mutants in the same list are the excluded tokens themselves.
const RETAINED_CLASS_TOKENS: [&str; 1] = ["byline"];

const INLINE_TAG_BYTES: usize = 16;

enum StoredTag {
    Inline {
        bytes: [u8; INLINE_TAG_BYTES],
        len: u8,
    },
    Heap(Vec<u8>),
}

impl StoredTag {
    fn copy_from(tag: &[u8]) -> Self {
        if tag.len() <= INLINE_TAG_BYTES {
            let mut bytes = [0; INLINE_TAG_BYTES];
            bytes[..tag.len()].copy_from_slice(tag);
            Self::Inline {
                bytes,
                len: tag.len() as u8,
            }
        } else {
            Self::Heap(tag.to_vec())
        }
    }

    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Inline { bytes, len } => &bytes[..usize::from(*len)],
            Self::Heap(bytes) => bytes,
        }
    }
}

impl Containment {
    pub(super) fn new(
        aria_hidden_policy: AriaHiddenPolicy,
        form_content_policy: FormContentPolicy,
    ) -> Self {
        Self {
            aria_hidden_policy,
            form_content_policy,
            ..Self::default()
        }
    }

    pub(super) fn is_hidden(&self) -> bool {
        self.hidden != 0 || self.aria_hidden != 0
    }

    pub(super) fn allows_hydration(&self) -> bool {
        !self.is_hidden()
            && self.ordinary_forms == 0
            && self
                .frames
                .iter()
                .all(|frame| (!frame.hard && !frame.soft) || frame.tag.as_bytes() == b"head")
    }

    pub(super) fn is_dropping(&self) -> bool {
        super::algebra::aria_hidden_suppressed(
            self.hidden != 0,
            self.aria_hidden != 0,
            self.aria_hidden_policy == AriaHiddenPolicy::IncludeSubtree,
        ) || self.hard != 0
            || (self.soft != 0 && self.main == 0)
    }

    fn open(
        &mut self,
        tag: &[u8],
        attrs: &[u8],
        self_close: bool,
        pre: bool,
        preserve_button_label: bool,
    ) {
        // HTML permits omission of </head> at the body boundary.
        if tag == b"body" {
            self.close(b"head");
        }
        if self_close || is_void_tag(tag) {
            return;
        }
        let class = if attrs.is_empty() {
            String::new()
        } else {
            attr_val(attrs, b"class")
        };
        // The page's own status-state classes decide the stylesheet's
        // `:not(.sb-show-<block>) > .sb-<block> { display: none }` rule; the tracked
        // parent is the enclosing frame, so a child combinator can be evaluated.
        let parent_shows = self.frames.last().map_or(0, |frame| frame.shows);
        let hidden = tag == b"noframes"
            || is_non_aria_hidden_element_with_class(
                attrs,
                &class,
                tag == b"body" || tag == b"html",
            )
            || crate::css::state_toggle_hidden(&class, parent_shows, &STORYBOOK_STATES);
        let aria_hidden = is_aria_hidden_element(attrs);
        let ordinary_form = eqi(tag, b"form") && !is_aspnet_form(attrs);
        let drop = DropTag::from_tag(tag);
        let content_header = tag == b"header" && (self.main != 0 || self.article != 0);
        // A callout inside the document body (role="note", or a documentation framework's
        // admonition class) is part of the page's content, not complementary chrome.
        let body_callout = tag == b"aside"
            && (self.main != 0 || self.article != 0)
            && is_content_callout(attrs, &class);
        let transparent = content_header
            || body_callout
            || tag == b"figure"
            || (tag == b"button" && preserve_button_label)
            || (pre && tag == b"button")
            || (tag == b"form" && is_aspnet_form(attrs))
            // a declarative shadow root is the component's rendered content, not an inert template
            || (tag == b"template"
                && (has_attr_name(attrs, b"shadowrootmode") || has_attr_name(attrs, b"shadowroot")));
        // A main region can be nested in a site's outer aside wrapper. A nav,
        // hidden ancestor or other hard exclusion still excludes its contents.
        let soft = !transparent && (tag == b"header" || (tag == b"aside" && self.main == 0));
        let included_form =
            ordinary_form && self.form_content_policy == FormContentPolicy::IncludeNonControlText;
        let form_control = self.ordinary_forms != 0
            && self.form_content_policy == FormContentPolicy::IncludeNonControlText
            && is_form_control(tag);
        let hard = (drop.is_some() && !soft && !transparent && !included_form) || form_control;
        let frame = Frame {
            tag: StoredTag::copy_from(tag),
            hidden,
            aria_hidden,
            hard,
            soft,
            main: tag == b"main",
            article: tag == b"article",
            ordinary_form,
            code_line: pre
                && class
                    .split_ascii_whitespace()
                    .any(|c| c == "code-line-content"),
            shows: crate::css::state_shows(&class, &STORYBOOK_STATES),
        };
        self.hidden += usize::from(frame.hidden);
        self.aria_hidden += usize::from(frame.aria_hidden);
        self.hard += usize::from(frame.hard);
        self.soft += usize::from(frame.soft);
        self.main += usize::from(frame.main);
        self.article += usize::from(frame.article);
        self.ordinary_forms += usize::from(frame.ordinary_form);
        self.frames.push(frame);
    }

    fn close(&mut self, tag: &[u8]) -> Option<bool> {
        let position = self
            .frames
            .iter()
            .rposition(|frame| eqi(frame.tag.as_bytes(), tag))?;
        let code_line = self.frames[position].code_line;
        // Closing a lexical ancestor ends its unclosed descendants. An
        // unmatched close cannot release nav/hidden containment.
        for frame in self.frames.drain(position..) {
            self.hidden -= usize::from(frame.hidden);
            self.aria_hidden -= usize::from(frame.aria_hidden);
            self.hard -= usize::from(frame.hard);
            self.soft -= usize::from(frame.soft);
            self.main -= usize::from(frame.main);
            self.article -= usize::from(frame.article);
            self.ordinary_forms -= usize::from(frame.ordinary_form);
        }
        Some(code_line)
    }
}

/// `<aside role="note">` or an aside carrying a documentation callout class (admonition, callout,
/// starlight-aside): the framework's way of marking a note, tip or warning inside the article.
fn is_content_callout(attrs: &[u8], class: &str) -> bool {
    attr_val(attrs, b"role").eq_ignore_ascii_case("note")
        || class.split_ascii_whitespace().any(|c| {
            let c = c.to_ascii_lowercase();
            c == "admonition" || c == "callout" || c.starts_with("starlight-aside")
        })
}

fn is_form_control(tag: &[u8]) -> bool {
    [
        b"input".as_slice(),
        b"textarea",
        b"select",
        b"option",
        b"button",
    ]
    .iter()
    .any(|control| eqi(tag, control))
}

pub(super) fn is_hidden_element(attrs: &[u8]) -> bool {
    super::algebra::aria_hidden_suppressed(
        is_non_aria_hidden_element(attrs),
        is_aria_hidden_element(attrs),
        false,
    )
}

fn is_hidden_for_policy(attrs: &[u8], policy: AriaHiddenPolicy) -> bool {
    super::algebra::aria_hidden_suppressed(
        is_non_aria_hidden_element(attrs),
        is_aria_hidden_element(attrs),
        policy == AriaHiddenPolicy::IncludeSubtree,
    )
}

fn is_aria_hidden_element(attrs: &[u8]) -> bool {
    !attrs.is_empty() && attr_val(attrs, b"aria-hidden").eq_ignore_ascii_case("true")
}

fn is_non_aria_hidden_element(attrs: &[u8]) -> bool {
    if attrs.is_empty() {
        return false;
    }
    is_non_aria_hidden_element_with_class(attrs, &attr_val(attrs, b"class"), false)
}

fn is_non_aria_hidden_element_with_class(attrs: &[u8], class: &str, is_root_element: bool) -> bool {
    // Every rule below reads an attribute; a tag without one is never hidden.
    if attrs.iter().all(u8::is_ascii_whitespace) {
        return false;
    }
    // One pass collects every attribute this predicate reads; first value wins,
    // as with `attr_val`.
    let (mut hidden, mut typ, mut id, mut style) = (false, None, None, None);
    for_each_attr(attrs, |key, value| {
        if eqi(key, b"hidden") {
            hidden = true;
        } else if let Some(value) = value {
            let slot = if eqi(key, b"type") {
                &mut typ
            } else if eqi(key, b"id") {
                &mut id
            } else if eqi(key, b"style") {
                &mut style
            } else {
                return false;
            };
            slot.get_or_insert(value);
        }
        hidden
    });
    if hidden {
        return true;
    }
    let typ = typ.map(attr_text).unwrap_or_default();
    if typ.eq_ignore_ascii_case("hidden") {
        return true;
    }
    let id = id.map(attr_text).unwrap_or_default();
    if id.eq_ignore_ascii_case("wm-ipp-base")
        || id.eq_ignore_ascii_case("wm-ipp")
        || id.eq_ignore_ascii_case("donations")
        || id.eq_ignore_ascii_case("wayback-toolbar")
        || id.eq_ignore_ascii_case("__VIEWSTATE")
        || id.eq_ignore_ascii_case("__EVENTVALIDATION")
    {
        return true;
    }
    if class.split_ascii_whitespace().any(|token| {
        let token = token.to_ascii_lowercase();
        // Consent chrome is a whole class family (`cookieconsent-*`), not one token.
        token.starts_with("cookieconsent-")
            || (!RETAINED_CLASS_TOKENS.contains(&token.as_str())
                && matches!(
                    token.as_str(),
                    "wm-ipp"
                        | "wb-autocomplete-suggestions"
                        | "advert"
                        | "advert-banner"
                        | "advertisement"
                        | "advertisements"
                        | "ad-banner"
                        | "cookie-banner"
                        | "cookie-consent"
                        | "cookie-consent-banner"
                        | "cookie-consent-modal"
                        | "cookie-consent-wrapper"
                        | "avia-cookie-consent"
                        | "avia-cookie-consent-wrap"
                        | "currency-modal"
                        // Retained by `RETAINED_CLASS_TOKENS`; listed so the divergence from the
                        // reference extraction's drop list is in the site's own vocabulary.
                        | "byline"
                        | "modal-backdrop"
                ))
    }) {
        return true;
    }
    let style = style.map(attr_text).unwrap_or_default();
    if !style.is_empty() {
        // `<body style="display:none">` is the anti-flash pattern (a script or a stylesheet reveals it once
        // the page is ready), not a statement that the page has no content: honouring it dropped the whole
        // document (www.uhc.com). Only descendants are judged by their own inline style.
        if hidden_style(&style) && !is_root_element {
            return true;
        }
    }
    false
}

fn hidden_style(style: &str) -> bool {
    // Only explicit display/visibility declarations are interpreted here.
    // Font size is inherited and does not hide descendants which override it.
    let bytes = style.as_bytes();
    let mut clean = Vec::with_capacity(bytes.len());
    let (mut index, mut quote, mut escaped) = (0, 0, false);
    while index < bytes.len() {
        let byte = bytes[index];
        if quote == 0 && bytes.get(index..index + 2) == Some(b"/*") {
            index += 2;
            while index < bytes.len() && bytes.get(index..index + 2) != Some(b"*/") {
                index += 1;
            }
            index = (index + 2).min(bytes.len());
            continue;
        }
        clean.push(byte);
        if escaped {
            escaped = false;
        } else if quote != 0 && byte == b'\\' {
            escaped = true;
        } else if quote == byte {
            quote = 0;
        } else if quote == 0 && matches!(byte, b'\'' | b'"') {
            quote = byte;
        }
        index += 1;
    }
    let clean = String::from_utf8_lossy(&clean);
    let (mut display, mut visibility) = ((false, false), (false, false));
    let (mut start, mut depth, mut quote, mut escaped) = (0, 0usize, 0u8, false);
    for (index, byte) in clean.bytes().chain(std::iter::once(b';')).enumerate() {
        if escaped {
            escaped = false;
        } else if quote != 0 && byte == b'\\' {
            escaped = true;
        } else if quote != 0 {
            if quote == byte {
                quote = 0;
            }
        } else if matches!(byte, b'\'' | b'"') {
            quote = byte;
        } else if byte == b'(' {
            depth += 1;
        } else if byte == b')' {
            depth = depth.saturating_sub(1);
        } else if byte == b';' && depth == 0 {
            if let Some((property, value)) = clean[start..index].split_once(':') {
                let property = property.trim();
                let target = if property.eq_ignore_ascii_case("display") {
                    Some((&mut display, "none"))
                } else if property.eq_ignore_ascii_case("visibility") {
                    Some((&mut visibility, "hidden"))
                } else {
                    None
                };
                if let Some((target, hidden_value)) = target {
                    let (value, important) = value
                        .rsplit_once('!')
                        .filter(|(_, suffix)| suffix.trim().eq_ignore_ascii_case("important"))
                        .map_or((value, false), |(value, _)| (value, true));
                    if !target.1 || important {
                        *target = (value.trim().eq_ignore_ascii_case(hidden_value), important);
                    }
                }
            }
            start = index + 1;
        }
    }
    display.0 || visibility.0
}

fn is_aspnet_form(attrs: &[u8]) -> bool {
    let id = attr_val(attrs, b"id");
    // Some ASP.NET sites wrap all body content in a multipart post form.
    // Keep its labels/content, while normal input values remain unrendered.
    if id.eq_ignore_ascii_case("Form")
        && attr_val(attrs, b"method").eq_ignore_ascii_case("post")
        && attr_val(attrs, b"enctype").eq_ignore_ascii_case("multipart/form-data")
    {
        return true;
    }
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
    // A page with validators submits through ASP.NET's generated handler, whatever the form is called.
    attr_val(attrs, b"onsubmit").contains("WebForm_OnSubmit")
}

pub(super) fn handle_open(
    w: &mut Walk,
    tag: &[u8],
    attrs: &[u8],
    base: &str,
    self_close: bool,
    aria_hidden_policy: AriaHiddenPolicy,
) {
    if eqi(tag, b"noframes") || is_hidden_for_policy(attrs, aria_hidden_policy) {
        if !w.is_dropping() {
            w.table_hidden(tag);
        }
        let preserve_button_label = tag == b"button" && !w.href_stack.is_empty();
        if let Some(tracker) = w.ctx.as_mut() {
            tracker.open(tag, attrs, self_close);
        }
        w.containment.open(
            tag,
            attrs,
            self_close,
            w.pre_depth > 0,
            preserve_button_label,
        );
        return;
    }
    let preserve_button_label = tag == b"button" && !w.href_stack.is_empty();
    if let Some(tracker) = w.ctx.as_mut() {
        tracker.open(tag, attrs, self_close);
    }
    w.containment.open(
        tag,
        attrs,
        self_close,
        w.pre_depth > 0,
        preserve_button_label,
    );
    if w.is_dropping() {
        return;
    }
    if tag == b"span" && w.adjacent_span {
        if !w.cur.is_empty() && !w.cur.ends_with(char::is_whitespace) {
            w.cur.push(' ');
            w.sp = true;
        }
        w.adjacent_span = false;
    }
    if eqi(tag, b"form") && is_aspnet_form(attrs) {
        w.flush();
        w.prefix.clear();
        return;
    }
    if w.pre_depth > 0 && w.tables.is_empty() && tag != b"code" {
        if tag == b"br" {
            w.cur.push('\n');
        }
        return;
    }
    if w.table_open(tag, self_close) {
        return;
    }
    if let Some(lvl) = heading_level(tag) {
        if w.heading_depth == 0 {
            w.block_boundary();
            w.prefix = format!("{} ", "#".repeat(lvl as usize));
        }
        w.heading_depth += 1;
        return;
    }
    match tag {
        b"p" | b"div" | b"section" | b"article" | b"main" | b"dd" | b"dt" | b"figcaption" => {
            w.block_boundary();
            if w.heading_depth == 0 {
                w.prefix.clear();
            }
        }
        b"blockquote" => {
            w.block_boundary();
            if w.heading_depth == 0 {
                w.prefix.clear();
            }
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
            w.block_boundary();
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
                    let alt = w.table_atom(&alt);
                    let resolved = resolve(base, &src);
                    let src = w.table_atom(&resolved);
                    w.cur.push_str(&format!("![{alt}]({src})"));
                    w.sp = false;
                }
            }
        }
        // Markers: 2 = `**` emitted, 1 = `*` emitted, 0 = nested inside the same emphasis already open
        // (emits nothing, so 270 unclosed `<strong>` do not become 540 asterisks).
        b"strong" | b"b" => {
            if matches!(w.emph.last(), Some(2) | Some(20)) {
                w.emph.push(20);
            } else {
                w.cur.push_str("**");
                w.emph.push(2);
            }
            w.sp = false;
        }
        b"em" | b"i" => {
            if matches!(w.emph.last(), Some(1) | Some(10)) {
                w.emph.push(10);
            } else {
                w.cur.push('*');
                w.emph.push(1);
            }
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

pub(super) fn handle_close(w: &mut Walk, tag: &[u8]) {
    let was_dropping = w.is_dropping();
    if let Some(tracker) = w.ctx.as_mut() {
        tracker.close(tag);
    }
    let Some(code_line) = w.containment.close(tag) else {
        return;
    };
    if was_dropping {
        return;
    }
    if w.pre_depth > 0 && w.tables.is_empty() && tag != b"pre" {
        // A block `div` inside `<pre>` is a line of code (editors that wrap each line in a div
        // emit no newline text between them); do not double a newline the source already has.
        if code_line || (tag == b"div" && !w.cur.is_empty() && !w.cur.ends_with('\n')) {
            w.cur.push('\n');
        }
        return;
    }
    if w.table_close(tag) {
        return;
    }
    if heading_level(tag).is_some() {
        w.block_boundary();
        w.heading_depth = w.heading_depth.saturating_sub(1);
        if w.heading_depth == 0 {
            w.prefix.clear();
        }
        return;
    }
    match tag {
        b"blockquote" => {
            w.block_boundary();
            if w.heading_depth == 0 {
                w.prefix.clear();
            }
            w.blockquote_depth = w.blockquote_depth.saturating_sub(1);
        }
        b"p" | b"div" | b"section" | b"article" | b"main" | b"li" | b"dd" | b"dt"
        | b"figcaption" | b"tr" | b"form" => {
            w.block_boundary();
            if w.heading_depth == 0 {
                w.prefix.clear();
            }
        }
        b"ul" | b"ol" => {
            w.ordered.pop();
            w.list_depth = w.list_depth.saturating_sub(1);
        }
        b"pre" => {
            if !w.cur.ends_with('\n') {
                w.cur.push('\n');
            }
            w.cur.push_str("```");
            w.pre_depth = (w.pre_depth - 1).max(0);
            w.flush();
        }
        b"code" if w.pre_depth == 0 => w.cur.push('`'),
        b"a" => {
            let href = w.href_stack.pop().unwrap_or_default();
            if let Some(open) = w.cur.rfind('[') {
                if w.cur.as_bytes().get(open + 1) == Some(&b' ') {
                    w.cur.remove(open + 1);
                }
            }
            while w.cur.ends_with(' ') {
                w.cur.pop();
            }
            w.cur.push_str(&format!("]({})", w.table_atom(&href)));
            if !href.is_empty() {
                w.cur_links.push(href);
            }
            w.sp = false;
        }
        b"strong" | b"b" | b"em" | b"i" => {
            match w.emph.pop() {
                Some(2) => w.cur.push_str("**"),
                Some(1) => w.cur.push('*'),
                _ => {}
            }
            w.sp = false;
        }
        b"span" => w.adjacent_span = true,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{Containment, StoredTag};
    use crate::html_extract::{AriaHiddenPolicy, FormContentPolicy};

    #[test]
    fn tag_storage_keeps_common_names_inline_and_long_names_exact() {
        let common = StoredTag::copy_from(b"tbody");
        assert!(matches!(&common, StoredTag::Inline { .. }));
        assert_eq!(common.as_bytes(), b"tbody");

        let long = b"custom-element-name-longer-than-inline";
        let stored = StoredTag::copy_from(long);
        assert!(matches!(&stored, StoredTag::Heap(_)));
        assert_eq!(stored.as_bytes(), long);
    }

    #[test]
    fn containment_close_matches_full_tag_and_mismatch_keeps_frame() {
        let mut state = Containment::new(
            AriaHiddenPolicy::ExcludeSubtree,
            FormContentPolicy::ExcludeOrdinaryFormText,
        );
        let long = b"custom-element-name-longer-than-inline";
        state.open(long, b"", false, false, false);

        assert_eq!(state.close(b"another-long-custom-element"), None);
        assert_eq!(state.frames.len(), 1);
        assert_eq!(
            state.close(b"CUSTOM-ELEMENT-NAME-LONGER-THAN-INLINE"),
            Some(false)
        );
        assert!(state.frames.is_empty());
    }
}
