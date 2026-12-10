//! Layout context: style resolution (UA + cascade + animation end state), the user-agent
//! stylesheet, keyframe scanning and absolutely positioned boxes.

use super::*;

/// The rich-mode user-agent stylesheet, as declarations applied *below* every author rule.
/// Loosely modelled on Chromium's `html.css` (em-based margins, real heading sizes); not a
/// pixel match, and documented as such.
pub(super) fn ua_decls(tag: &str, el: &crate::dom::Element) -> Vec<(&'static str, &'static str)> {
    let mut d: Vec<(&'static str, &'static str)> = Vec::new();
    match tag {
        "body" => d.push(("margin", "8px")),
        "h1" => d.extend([
            ("font-size", "2em"),
            ("font-weight", "bold"),
            ("margin", ".67em 0"),
        ]),
        "h2" => d.extend([
            ("font-size", "1.5em"),
            ("font-weight", "bold"),
            ("margin", ".83em 0"),
        ]),
        "h3" => d.extend([
            ("font-size", "1.17em"),
            ("font-weight", "bold"),
            ("margin", "1em 0"),
        ]),
        "h4" => d.extend([("font-weight", "bold"), ("margin", "1.33em 0")]),
        "h5" => d.extend([
            ("font-size", ".83em"),
            ("font-weight", "bold"),
            ("margin", "1.67em 0"),
        ]),
        "h6" => d.extend([
            ("font-size", ".67em"),
            ("font-weight", "bold"),
            ("margin", "2.33em 0"),
        ]),
        "p" | "dl" | "figure" | "menu" => d.push(("margin", "1em 0")),
        "ul" | "dir" => d.extend([
            ("margin", "1em 0"),
            ("padding-left", "40px"),
            ("list-style", "disc"),
        ]),
        "ol" => d.extend([
            ("margin", "1em 0"),
            ("padding-left", "40px"),
            ("list-style", "decimal"),
        ]),
        "blockquote" => d.push(("margin", "1em 40px")),
        "dd" => d.push(("margin-left", "40px")),
        "pre" => d.extend([
            ("font-family", "monospace"),
            ("font-size", ".8125em"),
            ("white-space", "pre"),
            ("margin", "1em 0"),
        ]),
        "code" | "kbd" | "samp" | "tt" => {
            d.extend([("font-family", "monospace"), ("font-size", ".8125em")])
        }
        "hr" => d.extend([
            ("margin", ".5em 0"),
            ("border-top", "1px solid #9a9a9a"),
            ("border-bottom", "1px solid #eeeeee"),
        ]),
        "b" | "strong" | "th" => d.push(("font-weight", "bold")),
        "i" | "em" | "cite" | "dfn" | "var" | "address" => d.push(("font-style", "italic")),
        "u" | "ins" => d.push(("text-decoration", "underline")),
        "s" | "strike" | "del" => d.push(("text-decoration", "line-through")),
        "small" => d.push(("font-size", ".83em")),
        "sub" => d.extend([("font-size", ".83em"), ("vertical-align", "sub")]),
        "sup" => d.extend([("font-size", ".83em"), ("vertical-align", "super")]),
        "big" => d.push(("font-size", "1.17em")),
        "center" => d.push(("text-align", "center")),
        "a" if el.attr("href").is_some() => {
            d.extend([("color", "#0000ee"), ("text-decoration", "underline")])
        }
        "li" => {}
        "fieldset" => d.extend([
            ("margin", "0 2px"),
            ("padding", ".35em .75em .625em"),
            ("border", "2px solid #c0c0c0"),
        ]),
        "input" | "button" | "select" | "textarea" => {
            d.extend([
                ("font-family", "sans-serif"),
                ("font-size", "13.3333px"),
                ("font-weight", "400"),
                ("font-style", "normal"),
                ("line-height", "normal"),
                ("text-align", "left"),
                ("text-decoration", "none"),
                ("text-transform", "none"),
                ("letter-spacing", "0"),
                ("color", "#000000"),
            ]);
            let ty = el
                .attr("type")
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            let button_like =
                tag == "button" || matches!(ty.as_str(), "submit" | "reset" | "button");
            if button_like {
                d.extend([
                    ("background-color", "#efefef"),
                    ("border", "1px solid #767676"),
                    ("border-radius", "3px"),
                    ("padding", "1px 6px"),
                    ("text-align", "center"),
                ]);
            } else if tag == "input"
                && matches!(
                    ty.as_str(),
                    "checkbox" | "radio" | "hidden" | "image" | "range" | "color" | "file"
                )
            {
                if ty == "hidden" {
                    d.push(("display", "none"));
                }
            } else if tag == "textarea" {
                d.extend([
                    ("font-family", "monospace"),
                    ("background-color", "#ffffff"),
                    ("border", "1px solid #767676"),
                    ("border-radius", "2px"),
                    ("padding", "2px"),
                ]);
            } else if tag == "select" {
                d.extend([
                    ("background-color", "#ffffff"),
                    ("border", "1px solid #767676"),
                    ("border-radius", "2px"),
                    ("padding", "1px 4px"),
                ]);
            } else {
                d.extend([
                    ("background-color", "#ffffff"),
                    ("border", "1px solid #767676"),
                    ("border-radius", "2px"),
                    ("padding", "2px 3px"),
                ]);
            }
        }
        _ => {}
    }
    if el.attr("hidden").is_some() {
        d.push(("display", "none"));
    }
    d
}

impl<'a> Cx<'a> {
    /// Record that something reaches `(right, bottom)` inside the current block.
    pub(super) fn ext_add(&mut self, right: i64, bottom: i64) {
        if let Some(top) = self.ext_stack.last_mut() {
            top.0 = top.0.max(right);
            top.1 = top.1.max(bottom);
        }
    }

    pub(super) fn new(doc: &'a Document, opts: &'a LayoutOptions<'a>) -> Cx<'a> {
        let mut sheet = rich_stylesheet(doc);
        if let Some(extra) = opts.extra_sheet {
            let shift = extra.rules.len();
            for r in &mut sheet.rules {
                r.source_order += shift;
            }
            let mut rules = extra.rules.clone();
            rules.append(&mut sheet.rules);
            sheet.rules = rules;
        }
        let mut cx = Cx {
            doc,
            sheet: style::LayoutSheet::new(sheet),
            viewport: (opts.viewport_w, opts.viewport_h),
            rich: opts.rich,
            ops: Vec::new(),
            geo: HashMap::new(),
            outlined: std::collections::HashSet::new(),
            cache: HashMap::new(),
            keyframes: HashMap::new(),
            frames: Vec::new(),
            z_stack: Vec::new(),
            z_seq: 0,
            lists: Vec::new(),
            inline_w: opts.viewport_w,
            propagate_el: None,
            max_line: 0,
            max_fixed: 0,
            flex_force: HashMap::new(),
            measure_root: None,
            last_baseline: None,
            ext_stack: Vec::new(),
            bfcs: Vec::new(),
            flex_grid_items: Default::default(),
        };
        if cx.rich.is_some() {
            cx.collect_keyframes();
        }
        cx
    }

    pub(super) fn collect_keyframes(&mut self) {
        let mut css = String::new();
        for (i, el) in self.doc.elements.iter().enumerate() {
            if el.tag_name.eq_ignore_ascii_case("style") {
                css.push_str(&self.doc.inner_text(i));
                css.push('\n');
            }
        }
        self.keyframes = parse_keyframes(&css);
    }

    /// Resolve `el_idx`'s style given the containing block width `avail_w` (for `%`) and the
    /// parent's inherited properties.
    pub(super) fn resolve(&mut self, el_idx: usize, avail_w: i64, parent: &Inh) -> Rc<Resolved> {
        if let Some(r) = self.cache.get(&(el_idx, avail_w)) {
            return r.clone();
        }
        let r = Rc::new(self.resolve_uncached(el_idx, avail_w, parent));
        self.cache.insert((el_idx, avail_w), r.clone());
        r
    }

    pub(super) fn resolve_uncached(&self, el_idx: usize, avail_w: i64, parent: &Inh) -> Resolved {
        let Some(el) = self.doc.elements.get(el_idx) else {
            return Resolved {
                style: BoxStyle::default(),
                rich: RichStyle::default(),
                own: parent.clone(),
                display: Display::None,
            };
        };
        let tag = el.tag_name.to_ascii_lowercase();
        if self.rich.is_none() {
            let (style, vars) =
                style::resolve_layout_style(self.doc, el_idx, &self.sheet, &parent.vars);
            let mut own = parent.clone();
            own.vars = std::rc::Rc::new(vars);
            return Resolved {
                style,
                rich: RichStyle::default(),
                own,
                display: display_for(&tag),
            };
        }
        // Declarations in increasing precedence: UA, author cascade, inline.
        let mut decls: Vec<(String, String)> = ua_decls(&tag, el)
            .into_iter()
            .map(|(p, v)| (p.to_string(), v.to_string()))
            .collect();
        decls.extend(style::cascade_ordered(
            self.doc,
            el_idx,
            &self.sheet,
            Some(self.sheet.index()),
        ));
        // Custom properties inherit, then cascade on this element; every other declaration's
        // `var()` is substituted against the result before it is applied (an unresolvable
        // reference makes that property compute to `unset`, see `substitute_declarations`).
        let vars = style::custom_properties(
            &parent.vars,
            decls.iter().map(|(p, v)| (p.as_str(), v.as_str())),
        );
        let decls = style::substitute_declarations(&decls, &vars);
        // `font-size` first: every other relative length resolves against the element's own.
        let mut own_px = parent.px;
        for (p, v) in &decls {
            if p == "font-size" {
                if let Some(px) = resolve_font_px(v, parent.px, parent.rem) {
                    own_px = px;
                }
            } else if p == "font" {
                if let Some(px) = font_shorthand_size(v, parent.px, parent.rem) {
                    own_px = px;
                }
            }
        }
        let ctx = LenCtx {
            em: own_px,
            rem: parent.rem,
            vw: self.viewport.0 as f32,
            vh: self.viewport.1 as f32,
            pct_base: Some(avail_w as f32),
        };
        let mut style = BoxStyle::default();
        let mut rich = RichStyle::default();
        let apply_all = |style: &mut BoxStyle, rich: &mut RichStyle, ds: &[(String, String)]| {
            for (p, v) in ds {
                if p != "font-size" {
                    apply_declaration(style, p, v, Some(&ctx));
                }
                apply_rich(rich, p, v, &ctx, own_px, parent.rem);
            }
        };
        apply_all(&mut style, &mut rich, &decls);
        // CSS animations: render the settled end state (or the first frame).
        if let (Some(rich_env), Some(name)) = (self.rich, rich.anim_name.clone()) {
            if let Some((first, last)) = self.keyframes.get(&name) {
                let chosen = match rich_env.animation {
                    AnimationMode::Initial => Some(first),
                    AnimationMode::Settled => (!rich.anim_infinite
                        && matches!(rich.anim_fill, AnimFill::Forwards | AnimFill::Both))
                    .then_some(last),
                };
                if let Some(ds) = chosen {
                    let ds: Vec<(String, String)> = ds.clone();
                    apply_all(&mut style, &mut rich, &ds);
                }
            }
        }
        style.font_size_px = Some(own_px.round() as i64);
        let mut own = parent.clone();
        own.px = own_px;
        own.vars = std::rc::Rc::new(vars);
        if let Some(f) = &rich.family {
            own.family = f.clone();
        }
        if let Some(w) = rich.weight {
            own.weight = w;
        }
        if let Some(i) = rich.italic {
            own.italic = i;
        }
        if let Some(c) = rich.color {
            own.color = c;
        }
        if let Some(l) = rich.line_height {
            own.line_h = l;
        }
        if let Some(a) = rich.text_align {
            own.align = a;
        }
        if let Some(w) = rich.white_space {
            own.ws = w;
        }
        if let Some(t) = rich.text_transform {
            own.tt = t;
        }
        if let Some(l) = rich.letter_spacing {
            own.ls = l;
        }
        if let Some(h) = rich.visibility_hidden {
            own.hidden = h;
        }
        if let Some(l) = rich.list_style {
            own.list = l;
        }
        own.deco = parent.deco | rich.text_deco.unwrap_or(0);
        own.shift = parent.shift
            + match rich.valign {
                Some(1) => (parent.px * 0.33).round() as i64,
                Some(-1) => -((parent.px * 0.2).round() as i64),
                _ => 0,
            };
        let default_display = display_rich(&tag);
        let display = match (default_display, rich.display) {
            (Display::Replaced, Some(Display::None)) => Display::None,
            (Display::Replaced, _) => Display::Replaced,
            (_, Some(d)) => d,
            (d, None) => d,
        };
        Resolved {
            style,
            rich,
            own,
            display,
        }
    }

    /// Root/body background that paints the canvas (`html` first, else `body`).
    pub(super) fn canvas_background(&mut self, root: usize) -> Option<((Color, u8), usize)> {
        let inh = Inh::default();
        let w = self.viewport.0;
        let r = self.resolve(root, w, &inh);
        let pick = |res: &Resolved| {
            res.style
                .background
                .map(|c| (c, res.rich.bg_alpha.unwrap_or(255)))
                .filter(|(_, a)| *a > 0)
        };
        if let Some(bg) = pick(&r) {
            return Some((bg, root));
        }
        let body = self.doc.get_elements_by_tag_name("body").first().copied()?;
        let b = self.resolve(body, w, &r.own);
        pick(&b).map(|bg| (bg, body))
    }

    pub(super) fn display_of(
        &mut self,
        idx: usize,
        tag: &str,
        avail_w: i64,
        parent: &Inh,
    ) -> Display {
        if self.rich.is_some() {
            self.resolve(idx, avail_w, parent).display
        } else {
            display_for(tag)
        }
    }

    /// Insert the z-ordered items collected for a stacking context: negative z right at
    /// `neg_at` (or the start of the context's ops), the rest at the end, each group sorted by
    /// (z, document order).
    pub(super) fn splice_z(&mut self, mut items: Vec<ZItem>, neg_at: Option<usize>) {
        if items.is_empty() {
            return;
        }
        items.sort_by_key(|(z, seq, _)| (*z, *seq));
        let mut at = neg_at.unwrap_or(0).min(self.ops.len());
        let mut tail: Vec<PaintOp> = Vec::new();
        for (z, _, ops) in items {
            if z < 0 {
                let n = ops.len();
                self.ops.splice(at..at, ops);
                at += n;
            } else {
                tail.extend(ops);
            }
        }
        self.ops.extend(tail);
    }
}

/// `font` shorthand: the size token.
pub(super) fn font_shorthand_size(v: &str, parent_px: f32, rem: f32) -> Option<f32> {
    for t in style::split_ws_top(v) {
        let size = t.split('/').next().unwrap_or(t);
        let tl = size.to_ascii_lowercase();
        if matches!(
            tl.as_str(),
            "normal" | "italic" | "oblique" | "bold" | "small-caps" | "bolder" | "lighter"
        ) || tl.parse::<u16>().is_ok()
        {
            continue;
        }
        return resolve_font_px(size, parent_px, rem);
    }
    None
}

/// `@keyframes name { from {..} 50% {..} to {..} }` → name → (first frame, last frame)
/// declarations (lowest and highest percentage).
pub(super) fn parse_keyframes(
    css: &str,
) -> HashMap<String, (Vec<(String, String)>, Vec<(String, String)>)> {
    let mut out = HashMap::new();
    let lower = css.to_ascii_lowercase();
    let mut from = 0;
    while let Some(rel) = lower[from..].find("@keyframes") {
        let at = from + rel + "@keyframes".len();
        let Some(open_rel) = css[at..].find('{') else {
            break;
        };
        let name = css[at..at + open_rel].trim().to_string();
        let body_start = at + open_rel + 1;
        // Balanced end of the @keyframes block.
        let mut depth = 1i32;
        let mut end = body_start;
        for (i, c) in css[body_start..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = body_start + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        if depth != 0 {
            break;
        }
        let body = &css[body_start..end];
        let mut frames: Vec<(f32, Vec<(String, String)>)> = Vec::new();
        let mut rest = body;
        while let Some(o) = rest.find('{') {
            let sel = rest[..o].trim();
            let Some(c) = rest[o..].find('}') else { break };
            let decls_src = &rest[o + 1..o + c];
            let ds: Vec<(String, String)> = split_declarations(decls_src)
                .into_iter()
                .map(|(p, v, _)| (p.to_ascii_lowercase(), v.to_string()))
                .collect();
            for s in sel.split(',') {
                let s = s.trim().to_ascii_lowercase();
                let pct = match s.as_str() {
                    "from" => Some(0.0),
                    "to" => Some(100.0),
                    p => p.trim_end_matches('%').parse::<f32>().ok(),
                };
                if let Some(p) = pct {
                    frames.push((p, ds.clone()));
                }
            }
            rest = &rest[o + c + 1..];
        }
        if !frames.is_empty() {
            let min = frames
                .iter()
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|f| f.1.clone())
                .unwrap_or_default();
            let max = frames
                .iter()
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map(|f| f.1.clone())
                .unwrap_or_default();
            out.insert(name, (min, max));
        }
        from = end;
    }
    out
}

impl<'a> Cx<'a> {
    /// Lay out the absolutely positioned descendants queued on `frame`, against its now-known
    /// containing block.
    pub(super) fn layout_deferred(&mut self, frame: Frame, _inh: &Inh) {
        for d in frame.deferred {
            self.layout_abs(&d, frame.rect);
        }
    }

    pub(super) fn layout_abs(&mut self, d: &Deferred, cb: (i64, i64, i64, i64)) {
        let r = self.resolve(d.idx, cb.2, &d.inh);
        let (left, right, top, bottom) = (
            r.rich.off_left,
            r.rich.off_right,
            r.rich.off_top,
            r.rich.off_bottom,
        );
        let (mt, mr, mb, ml) = r.style.margin.resolve((0, 0, 0, 0));
        let both_h = left.is_some() && right.is_some();
        let trial_avail = if both_h {
            (cb.2 - left.unwrap_or(0) - right.unwrap_or(0)).max(0)
        } else {
            (cb.2 - left.unwrap_or(0)).max(0)
        };
        // Trial layout at the origin: natural height and (for shrink-to-fit) max-content width.
        let z_len = self.z_stack.last().map(Vec::len);
        let saved_ops = std::mem::take(&mut self.ops);
        let saved_geo = std::mem::take(&mut self.geo);
        let saved_max = std::mem::replace(&mut self.max_line, 0);
        let saved_bfcs = super::float::mark(self);
        self.ext_stack.push((0, 0));
        let h_box = layout_block(self, d.idx, 0, 0, trial_avail, &d.inh);
        super::float::restore(self, saved_bfcs);
        self.ext_stack.pop();
        let fit = self.max_line;
        self.ops = saved_ops;
        self.geo = saved_geo;
        self.max_line = saved_max;
        if let (Some(top), Some(n)) = (self.z_stack.last_mut(), z_len) {
            top.truncate(n);
        }
        let (pt, pr, pb, pl) = r.style.padding.resolve((0, 0, 0, 0));
        let borders = r.rich.resolved_borders(r.own.ink());
        let extra_w = pl + pr + borders[1].0 + borders[3].0;
        let final_avail = if r.style.width.is_some() || both_h {
            trial_avail
        } else {
            (fit + extra_w + ml + mr).min(trial_avail).max(0)
        };
        let box_w = if r.style.width.is_some() || both_h {
            apply_axis(
                r.style.width,
                r.style.min_width,
                r.style.max_width,
                extra_w,
                r.style.border_box,
                (trial_avail - ml - mr - extra_w).max(0),
            ) + extra_w
                + ml
                + mr
        } else {
            final_avail
        };
        let _ = (pt, pb);
        let x = match (left, right) {
            (Some(l), _) => cb.0 + l,
            (None, Some(rr)) => cb.0 + cb.2 - rr - box_w,
            (None, None) => d.static_x,
        };
        let y = match (top, bottom) {
            (Some(t), _) => cb.1 + t,
            (None, Some(b)) => cb.1 + cb.3 - b - h_box,
            (None, None) => d.static_y,
        };
        let _ = (mt, mb);
        layout_block(self, d.idx, x, y, final_avail, &d.inh);
    }
}

/// The document's `<style>` blocks as one stylesheet, like `css::collect_stylesheet`, but with
/// `;`, `{` and `}` inside parentheses/quotes protected from the declaration splitter so
/// `url(data:image/png;base64,...)` and `url("a;b.png")` survive intact.
pub(super) fn rich_stylesheet(doc: &Document) -> crate::css::Stylesheet {
    // `<style>` blocks and fetched `<link rel=stylesheet>` text, in document order.
    let css = crate::css::collected_css(doc);
    // `css::parse_declarations` strips `!important` and forgets it; swap the marker for a
    // sentinel it leaves alone so `style::cascade_ordered` can still apply the precedence.
    let css = replace_important(&css);
    let mut protected = String::with_capacity(css.len());
    let (mut depth, mut quote) = (0i32, None::<char>);
    for c in css.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = (depth - 1).max(0),
            _ => {}
        }
        let inside = depth > 0 || quote.is_some();
        protected.push(match c {
            ';' if inside => '\u{E000}',
            '{' if inside => '\u{E001}',
            '}' if inside => '\u{E002}',
            c => c,
        });
    }
    let mut sheet = crate::css::parse_stylesheet(&protected);
    for rule in &mut sheet.rules {
        for (_, v) in &mut rule.declarations {
            if v.contains(['\u{E000}', '\u{E001}', '\u{E002}']) {
                *v = v
                    .replace('\u{E000}', ";")
                    .replace('\u{E001}', "{")
                    .replace('\u{E002}', "}");
            }
        }
    }
    sheet
}

/// Replace every ASCII-case-insensitive `!important` with `style::IMPORTANT_MARK`.
fn replace_important(css: &str) -> String {
    let lower = css.to_ascii_lowercase();
    let mut out = String::with_capacity(css.len());
    let mut last = 0;
    while let Some(rel) = lower[last..].find("!important") {
        let at = last + rel;
        out.push_str(&css[last..at]);
        out.push(' ');
        out.push(style::IMPORTANT_MARK);
        last = at + "!important".len();
    }
    out.push_str(&css[last..]);
    out
}
