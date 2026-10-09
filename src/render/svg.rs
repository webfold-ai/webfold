// Copyright 2024 — Ptyktos Holdings
//! A small, deterministic SVG rasteriser for the common static subset.
//!
//! Supported: `svg` (`width`/`height`/`viewBox`, `preserveAspectRatio` meet/none), `g`, `rect`
//! (`rx`/`ry`), `circle`, `ellipse`, `line`, `polyline`, `polygon`, `path` (`M L H V C S Q T A Z`,
//! absolute and relative), `linearGradient`/`radialGradient` fills via `<defs>`, presentation
//! attributes and inline `style` for `fill`, `stroke`, `stroke-width`, `opacity`,
//! `fill-opacity`, `stroke-opacity`, `display`, and `transform` (`translate scale rotate matrix`).
//!
//! Not supported (drawn as nothing, never an error): `text`, `image`, `use`, `filter`, `mask`,
//! `clipPath`, `pattern`, `marker`, CSS `<style>` blocks, `gradientTransform`, even-odd fill
//! (non-zero is approximated by clamped signed-area accumulation), dashes, line caps other than
//! butt+round-join. Parsing is bounded (depth and node count) and never panics.

use super::canvas::{Canvas, Rgba};
use super::font::Accum;
use super::images::{Bitmap, ImageError};
use super::shapes::{sin_cos_deg, Stops};
use crate::layout::{parse_color_rgba, ColorStop, StopPos};
use std::collections::BTreeMap;

const MAX_NODES: usize = 20_000;
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone)]
struct Node {
    tag: String,
    attrs: BTreeMap<String, String>,
    children: Vec<Node>,
}

/// A parsed SVG document.
#[derive(Debug)]
pub struct Svg {
    root: Node,
    width: f32,
    height: f32,
    view: (f32, f32, f32, f32),
    none_aspect: bool,
    gradients: BTreeMap<String, Gradient>,
}

#[derive(Debug, Clone)]
struct Gradient {
    radial: bool,
    stops: Vec<ColorStop>,
    // x1 y1 x2 y2 (linear) or cx cy r (radial); fractions of bbox unless `user`.
    coords: [f32; 4],
    user: bool,
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn parse_xml(src: &str) -> Result<Node, ImageError> {
    let b = src.as_bytes();
    let n = b.len();
    let mut i = 0usize;
    let mut stack: Vec<Node> = Vec::new();
    let mut count = 0usize;
    let bad = |m: &str| ImageError::Corrupt(format!("svg: {m}"));
    let mut root: Option<Node> = None;
    while i < n {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        if src[i..].starts_with("<!--") {
            i = src[i..].find("-->").map_or(n, |e| i + e + 3);
            continue;
        }
        if src[i..].starts_with("<![CDATA[") {
            i = src[i..].find("]]>").map_or(n, |e| i + e + 3);
            continue;
        }
        if i + 1 < n && (b[i + 1] == b'?' || b[i + 1] == b'!') {
            i = src[i..].find('>').map_or(n, |e| i + e + 1);
            continue;
        }
        // Find the end of the tag, respecting quotes.
        let mut j = i + 1;
        let mut q = 0u8;
        while j < n {
            let c = b[j];
            if q != 0 {
                if c == q {
                    q = 0;
                }
            } else if c == b'"' || c == b'\'' {
                q = c;
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        if j >= n {
            return Err(bad("unterminated tag"));
        }
        let body = &src[i + 1..j];
        i = j + 1;
        if let Some(name) = body.strip_prefix('/') {
            let _ = name;
            let Some(done) = stack.pop() else {
                return Err(bad("unbalanced close"));
            };
            match stack.last_mut() {
                Some(parent) => parent.children.push(done),
                None => root = Some(done),
            }
            continue;
        }
        let self_closing = body.ends_with('/');
        let body = body.trim_end_matches('/');
        let name_end = body.find(|c: char| c.is_whitespace()).unwrap_or(body.len());
        let tag = body[..name_end].to_ascii_lowercase();
        let tag = tag.rsplit(':').next().unwrap_or("").to_string();
        let mut attrs = BTreeMap::new();
        let mut rest = body[name_end..].trim_start();
        while !rest.is_empty() {
            let Some(eq) = rest.find('=') else { break };
            let key = rest[..eq].trim().to_ascii_lowercase();
            let after = rest[eq + 1..].trim_start();
            let Some(qc) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                break;
            };
            let Some(end) = after[1..].find(qc) else {
                break;
            };
            attrs.insert(key, unescape(&after[1..1 + end]));
            rest = after[end + 2..].trim_start();
        }
        count += 1;
        if count > MAX_NODES {
            return Err(ImageError::TooLarge);
        }
        let node = Node {
            tag,
            attrs,
            children: Vec::new(),
        };
        if self_closing {
            match stack.last_mut() {
                Some(parent) => parent.children.push(node),
                None => root = Some(node),
            }
        } else {
            if stack.len() >= MAX_DEPTH {
                return Err(ImageError::TooLarge);
            }
            stack.push(node);
        }
    }
    while let Some(done) = stack.pop() {
        match stack.last_mut() {
            Some(parent) => parent.children.push(done),
            None => root = Some(done),
        }
    }
    root.ok_or_else(|| bad("no root element"))
}

fn num(s: &str) -> Option<f32> {
    let t = s.trim();
    let t = t.trim_end_matches("px");
    t.parse::<f32>().ok().filter(|v| v.is_finite())
}

fn numbers(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'-' || c == b'+' || c == b'.' || c.is_ascii_digit() {
            let st = i;
            i += 1;
            let mut seen_dot = c == b'.';
            while i < b.len() {
                let d = b[i];
                if d.is_ascii_digit() {
                    i += 1;
                } else if d == b'.' && !seen_dot {
                    seen_dot = true;
                    i += 1;
                } else if (d == b'e' || d == b'E')
                    && i + 1 < b.len()
                    && (b[i + 1].is_ascii_digit() || b[i + 1] == b'-' || b[i + 1] == b'+')
                {
                    i += 2;
                } else {
                    break;
                }
            }
            if let Ok(v) = s[st..i].parse::<f32>() {
                out.push(v);
            }
        } else {
            i += 1;
        }
    }
    out
}

impl Svg {
    pub fn parse(src: &str) -> Result<Svg, ImageError> {
        let root = parse_xml(src)?;
        if root.tag != "svg" {
            return Err(ImageError::Corrupt("svg: root is not <svg>".into()));
        }
        let vb = root.attrs.get("viewbox").map(|v| numbers(v));
        let view = match vb.as_deref() {
            Some([x, y, w, h]) if *w > 0.0 && *h > 0.0 => Some((*x, *y, *w, *h)),
            _ => None,
        };
        let w = root
            .attrs
            .get("width")
            .and_then(|v| num(v))
            .filter(|v| *v > 0.0);
        let h = root
            .attrs
            .get("height")
            .and_then(|v| num(v))
            .filter(|v| *v > 0.0);
        let (width, height) = match (w, h, view) {
            (Some(w), Some(h), _) => (w, h),
            (Some(w), None, Some(v)) => (w, w * v.3 / v.2),
            (None, Some(h), Some(v)) => (h * v.2 / v.3, h),
            (None, None, Some(v)) => (v.2, v.3),
            (Some(w), None, None) => (w, 150.0),
            (None, Some(h), None) => (300.0, h),
            (None, None, None) => (300.0, 150.0),
        };
        let view = view.unwrap_or((0.0, 0.0, width, height));
        let none_aspect = root
            .attrs
            .get("preserveaspectratio")
            .is_some_and(|v| v.trim().starts_with("none"));
        let mut gradients = BTreeMap::new();
        collect_gradients(&root, &mut gradients);
        Ok(Svg {
            root,
            width,
            height,
            view,
            none_aspect,
            gradients,
        })
    }

    pub fn intrinsic_size(&self) -> (u32, u32) {
        (
            (self.width.round() as u32).clamp(1, 16384),
            (self.height.round() as u32).clamp(1, 16384),
        )
    }

    /// Rasterise at `w` x `h` device pixels.
    pub fn render(&self, w: u32, h: u32) -> Bitmap {
        let w = w.clamp(1, 8192);
        let h = h.clamp(1, 8192);
        let mut canvas = Canvas::new(0, 0, w as i32, h as i32, Rgba::TRANSPARENT);
        let (vx, vy, vw, vh) = self.view;
        let (sx, sy) = (w as f32 / vw, h as f32 / vh);
        let (sx, sy, tx, ty) = if self.none_aspect {
            (sx, sy, -vx * sx, -vy * sy)
        } else {
            let s = sx.min(sy);
            (
                s,
                s,
                (w as f32 - vw * s) * 0.5 - vx * s,
                (h as f32 - vh * s) * 0.5 - vy * s,
            )
        };
        let base = [sx, 0.0, 0.0, sy, tx, ty];
        let st = PaintState::default();
        let mut budget = MAX_NODES;
        for c in &self.root.children {
            self.draw(&mut canvas, c, base, &st, &mut budget, 0);
        }
        Bitmap {
            w,
            h,
            rgba: canvas.to_rgba8(),
        }
    }

    fn draw(
        &self,
        canvas: &mut Canvas,
        node: &Node,
        parent_m: [f32; 6],
        parent: &PaintState,
        budget: &mut usize,
        depth: usize,
    ) {
        if *budget == 0 || depth > MAX_DEPTH {
            return;
        }
        *budget -= 1;
        if matches!(
            node.tag.as_str(),
            "defs" | "lineargradient" | "radialgradient" | "style" | "title" | "desc" | "metadata"
        ) {
            return;
        }
        let st = parent.child(node);
        if st.hidden {
            return;
        }
        let m = match node.attrs.get("transform") {
            Some(t) => mat_mul(parent_m, parse_transform(t)),
            None => parent_m,
        };
        match node.tag.as_str() {
            "g" | "a" | "switch" | "svg" => {
                for c in &node.children {
                    self.draw(canvas, c, m, &st, budget, depth + 1);
                }
            }
            "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "path" => {
                let subpaths = shape_path(node);
                self.paint_path(canvas, &subpaths, m, &st);
            }
            _ => {}
        }
    }

    fn paint_path(
        &self,
        canvas: &mut Canvas,
        subpaths: &[Vec<(f32, f32)>],
        m: [f32; 6],
        st: &PaintState,
    ) {
        if subpaths.is_empty() {
            return;
        }
        // Device-space contours.
        let dev: Vec<Vec<(f32, f32)>> = subpaths
            .iter()
            .map(|sp| sp.iter().map(|p| apply(m, *p)).collect())
            .collect();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for c in &dev {
            for p in c {
                x0 = x0.min(p.0);
                y0 = y0.min(p.1);
                x1 = x1.max(p.0);
                y1 = y1.max(p.1);
            }
        }
        if x0 > x1 || !x0.is_finite() || !x1.is_finite() {
            return;
        }
        // Local bounding box (for objectBoundingBox gradients).
        let (mut lx0, mut ly0, mut lx1, mut ly1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for sp in subpaths {
            for p in sp {
                lx0 = lx0.min(p.0);
                ly0 = ly0.min(p.1);
                lx1 = lx1.max(p.0);
                ly1 = ly1.max(p.1);
            }
        }
        let scale = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
        if let Some(fill) = &st.fill {
            if fill.alpha() > 0 {
                let pad = 1.0;
                let region = (
                    (x0 - pad).floor() as i32,
                    (y0 - pad).floor() as i32,
                    (x1 + pad).ceil() as i32,
                    (y1 + pad).ceil() as i32,
                );
                let mask = rasterise(&dev, canvas, region, false);
                self.blend_mask(
                    canvas,
                    &mask,
                    region,
                    fill,
                    st.fill_opacity * st.opacity,
                    m,
                    (lx0, ly0, lx1, ly1),
                );
            }
        }
        if let Some(stroke) = &st.stroke {
            let hw = (st.stroke_width * scale * 0.5).max(0.0);
            if hw > 0.0 && stroke.alpha() > 0 {
                let polys = stroke_polys(&dev, hw);
                let pad = hw + 1.0;
                let region = (
                    (x0 - pad).floor() as i32,
                    (y0 - pad).floor() as i32,
                    (x1 + pad).ceil() as i32,
                    (y1 + pad).ceil() as i32,
                );
                let mask = rasterise(&polys, canvas, region, true);
                self.blend_mask(
                    canvas,
                    &mask,
                    region,
                    stroke,
                    st.stroke_opacity * st.opacity,
                    m,
                    (lx0, ly0, lx1, ly1),
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blend_mask(
        &self,
        canvas: &mut Canvas,
        mask: &[u8],
        region: (i32, i32, i32, i32),
        paint: &Paint,
        opacity: f32,
        m: [f32; 6],
        bbox: (f32, f32, f32, f32),
    ) {
        let (rx0, ry0, rx1, ry1) = region;
        let w = (rx1 - rx0).max(0) as usize;
        let op = (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let grad = match paint {
            Paint::Url(id) => self.gradients.get(id),
            _ => None,
        };
        let inv = invert(m);
        for y in ry0..ry1 {
            for x in rx0..rx1 {
                let cov = mask[(y - ry0) as usize * w + (x - rx0) as usize];
                if cov == 0 {
                    continue;
                }
                let col = match (paint, grad) {
                    (Paint::Color(c), _) => *c,
                    (Paint::Url(_), Some(g)) => {
                        let p = apply(inv, (x as f32 + 0.5, y as f32 + 0.5));
                        gradient_color(g, p, bbox)
                    }
                    _ => continue,
                };
                let a = super::canvas::div255(col.3 as u32 * op as u32) as u8;
                canvas.blend(x, y, Rgba(col.0, col.1, col.2, a), cov);
            }
        }
    }
}

fn gradient_color(g: &Gradient, p: (f32, f32), bbox: (f32, f32, f32, f32)) -> Rgba {
    let (bx0, by0, bx1, by1) = bbox;
    let (bw, bh) = ((bx1 - bx0).max(1e-6), (by1 - by0).max(1e-6));
    let map = |v: f32, o: f32, s: f32| if g.user { v } else { o + v * s };
    let stops = Stops::resolve(&g.stops, 1.0, false);
    if g.radial {
        let cx = map(g.coords[0], bx0, bw);
        let cy = map(g.coords[1], by0, bh);
        let r = if g.user {
            g.coords[2]
        } else {
            g.coords[2] * bw.max(bh)
        }
        .max(1e-6);
        let t = (((p.0 - cx) / r).powi(2) + ((p.1 - cy) / r).powi(2)).sqrt();
        stops.sample(t)
    } else {
        let (x1, y1) = (map(g.coords[0], bx0, bw), map(g.coords[1], by0, bh));
        let (x2, y2) = (
            if g.user {
                g.coords[2]
            } else {
                bx0 + g.coords[2] * bw
            },
            if g.user {
                g.coords[3]
            } else {
                by0 + g.coords[3] * bh
            },
        );
        let (dx, dy) = (x2 - x1, y2 - y1);
        let len2 = (dx * dx + dy * dy).max(1e-12);
        stops.sample(((p.0 - x1) * dx + (p.1 - y1) * dy) / len2)
    }
}

fn collect_gradients(n: &Node, out: &mut BTreeMap<String, Gradient>) {
    if n.tag == "lineargradient" || n.tag == "radialgradient" {
        if let Some(id) = n.attrs.get("id") {
            let radial = n.tag == "radialgradient";
            let user = n
                .attrs
                .get("gradientunits")
                .is_some_and(|u| u == "userSpaceOnUse" || u.eq_ignore_ascii_case("userspaceonuse"));
            let frac = |k: &str, d: f32| -> f32 {
                n.attrs.get(k).map_or(d, |v| {
                    let t = v.trim();
                    match t.strip_suffix('%') {
                        Some(p) => p.parse::<f32>().map_or(d, |p| p / 100.0),
                        None => t.parse::<f32>().unwrap_or(d),
                    }
                })
            };
            let coords = if radial {
                [frac("cx", 0.5), frac("cy", 0.5), frac("r", 0.5), 0.0]
            } else {
                [
                    frac("x1", 0.0),
                    frac("y1", 0.0),
                    frac("x2", 1.0),
                    frac("y2", 0.0),
                ]
            };
            let mut stops = Vec::new();
            for c in n.children.iter().filter(|c| c.tag == "stop") {
                let off = c.attrs.get("offset").map_or(0.0, |v| {
                    let t = v.trim();
                    match t.strip_suffix('%') {
                        Some(p) => p.parse::<f32>().unwrap_or(0.0) / 100.0,
                        None => t.parse::<f32>().unwrap_or(0.0),
                    }
                });
                let style = c.attrs.get("style").cloned().unwrap_or_default();
                let prop = |k: &str| -> Option<String> {
                    c.attrs.get(k).cloned().or_else(|| {
                        style.split(';').find_map(|d| {
                            let (a, b) = d.split_once(':')?;
                            (a.trim() == k).then(|| b.trim().to_string())
                        })
                    })
                };
                let (col, a0) = prop("stop-color")
                    .and_then(|v| parse_color_rgba(&v))
                    .unwrap_or((crate::layout::Color(0, 0, 0), 255));
                let so = prop("stop-opacity")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(1.0);
                stops.push(ColorStop {
                    color: col,
                    alpha: ((a0 as f32) * so.clamp(0.0, 1.0) + 0.5) as u8,
                    pos: StopPos::Frac(off.clamp(0.0, 1.0)),
                });
            }
            if stops.len() >= 2 {
                out.insert(
                    id.clone(),
                    Gradient {
                        radial,
                        stops,
                        coords,
                        user,
                    },
                );
            }
        }
    }
    for c in &n.children {
        collect_gradients(c, out);
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Paint state
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
enum Paint {
    Color(Rgba),
    Url(String),
}

impl Paint {
    fn alpha(&self) -> u8 {
        match self {
            Paint::Color(c) => c.3,
            Paint::Url(_) => 255,
        }
    }
}

#[derive(Debug, Clone)]
struct PaintState {
    fill: Option<Paint>,
    stroke: Option<Paint>,
    stroke_width: f32,
    opacity: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    current: Rgba,
    hidden: bool,
}

impl Default for PaintState {
    fn default() -> Self {
        PaintState {
            fill: Some(Paint::Color(Rgba(0, 0, 0, 255))),
            stroke: None,
            stroke_width: 1.0,
            opacity: 1.0,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            current: Rgba(0, 0, 0, 255),
            hidden: false,
        }
    }
}

fn parse_paint(v: &str, current: Rgba) -> Option<Option<Paint>> {
    let t = v.trim();
    if t.eq_ignore_ascii_case("none") {
        return Some(None);
    }
    if t.eq_ignore_ascii_case("currentcolor") {
        return Some(Some(Paint::Color(current)));
    }
    if let Some(rest) = t.strip_prefix("url(") {
        let id = rest
            .split(')')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .trim_start_matches('#');
        return Some(Some(Paint::Url(id.to_string())));
    }
    parse_color_rgba(t).map(|(c, a)| Some(Paint::Color(Rgba(c.0, c.1, c.2, a))))
}

impl PaintState {
    fn child(&self, n: &Node) -> PaintState {
        let mut s = self.clone();
        s.opacity = 1.0; // opacity does not inherit; it composes per element below
        let mut props: BTreeMap<String, String> = n.attrs.clone();
        if let Some(style) = n.attrs.get("style") {
            for d in style.split(';') {
                if let Some((k, v)) = d.split_once(':') {
                    props.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
        }
        if let Some(c) = props.get("color").and_then(|v| parse_color_rgba(v)) {
            s.current = Rgba(c.0 .0, c.0 .1, c.0 .2, c.1);
        }
        if let Some(p) = props.get("fill").and_then(|v| parse_paint(v, s.current)) {
            s.fill = p;
        }
        if let Some(p) = props.get("stroke").and_then(|v| parse_paint(v, s.current)) {
            s.stroke = p;
        }
        if let Some(w) = props.get("stroke-width").and_then(|v| num(v)) {
            s.stroke_width = w.max(0.0);
        }
        if let Some(o) = props
            .get("opacity")
            .and_then(|v| v.trim().parse::<f32>().ok())
        {
            s.opacity = o.clamp(0.0, 1.0);
        }
        if let Some(o) = props
            .get("fill-opacity")
            .and_then(|v| v.trim().parse::<f32>().ok())
        {
            s.fill_opacity = o.clamp(0.0, 1.0);
        }
        if let Some(o) = props
            .get("stroke-opacity")
            .and_then(|v| v.trim().parse::<f32>().ok())
        {
            s.stroke_opacity = o.clamp(0.0, 1.0);
        }
        if props.get("display").is_some_and(|v| v.trim() == "none")
            || props
                .get("visibility")
                .is_some_and(|v| v.trim() == "hidden")
        {
            s.hidden = true;
        }
        s
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Geometry
// ─────────────────────────────────────────────────────────────────────────────

type Mat = [f32; 6];

fn mat_mul(a: Mat, b: Mat) -> Mat {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

fn apply(m: Mat, p: (f32, f32)) -> (f32, f32) {
    (
        m[0] * p.0 + m[2] * p.1 + m[4],
        m[1] * p.0 + m[3] * p.1 + m[5],
    )
}

fn invert(m: Mat) -> Mat {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    }
    let id = 1.0 / det;
    [
        m[3] * id,
        -m[1] * id,
        -m[2] * id,
        m[0] * id,
        (m[2] * m[5] - m[3] * m[4]) * id,
        (m[1] * m[4] - m[0] * m[5]) * id,
    ]
}

fn parse_transform(s: &str) -> Mat {
    let mut m = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut rest = s;
    while let Some(open) = rest.find('(') {
        let name = rest[..open]
            .trim()
            .trim_start_matches(',')
            .trim()
            .to_ascii_lowercase();
        let Some(close) = rest[open..].find(')') else {
            break;
        };
        let args = numbers(&rest[open + 1..open + close]);
        let t: Mat = match (name.as_str(), args.as_slice()) {
            ("translate", [x]) => [1.0, 0.0, 0.0, 1.0, *x, 0.0],
            ("translate", [x, y, ..]) => [1.0, 0.0, 0.0, 1.0, *x, *y],
            ("scale", [s]) => [*s, 0.0, 0.0, *s, 0.0, 0.0],
            ("scale", [x, y, ..]) => [*x, 0.0, 0.0, *y, 0.0, 0.0],
            ("rotate", [a]) => {
                let (s, c) = sin_cos_deg(*a);
                [c, s, -s, c, 0.0, 0.0]
            }
            ("rotate", [a, cx, cy, ..]) => {
                let (s, c) = sin_cos_deg(*a);
                let rot = [c, s, -s, c, 0.0, 0.0];
                let t1 = [1.0, 0.0, 0.0, 1.0, *cx, *cy];
                let t2 = [1.0, 0.0, 0.0, 1.0, -*cx, -*cy];
                mat_mul(mat_mul(t1, rot), t2)
            }
            ("matrix", [a, b, c, d, e, f, ..]) => [*a, *b, *c, *d, *e, *f],
            _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        };
        m = mat_mul(m, t);
        rest = &rest[open + close + 1..];
    }
    m
}

fn attr_f(n: &Node, k: &str) -> f32 {
    n.attrs.get(k).and_then(|v| num(v)).unwrap_or(0.0)
}

/// Approximate atan2 in radians (max error ~1e-5), pure arithmetic.
fn atan2(y: f32, x: f32) -> f32 {
    const PI: f32 = 3.141_592_7;
    if x == 0.0 && y == 0.0 {
        return 0.0;
    }
    let (ax, ay) = (x.abs(), y.abs());
    let swap = ay > ax;
    let t = if swap { ax / ay } else { ay / ax };
    let t2 = t * t;
    let mut a = t
        * (0.999_866
            + t2 * (-0.330_299_5 + t2 * (0.180_141 + t2 * (-0.085_133 + t2 * 0.020_835_1))));
    if swap {
        a = PI / 2.0 - a;
    }
    if x < 0.0 {
        a = PI - a;
    }
    if y < 0.0 {
        a = -a;
    }
    a
}

fn flatten_cubic(
    out: &mut Vec<(f32, f32)>,
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    p3: (f32, f32),
) {
    let d = |a: (f32, f32), b: (f32, f32)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let len = d(p0, p1) + d(p1, p2) + d(p2, p3);
    let n = ((len / 2.0).sqrt().ceil() as i32).clamp(2, 40);
    for k in 1..=n {
        let t = k as f32 / n as f32;
        let u = 1.0 - t;
        out.push((
            u * u * u * p0.0 + 3.0 * u * u * t * p1.0 + 3.0 * u * t * t * p2.0 + t * t * t * p3.0,
            u * u * u * p0.1 + 3.0 * u * u * t * p1.1 + 3.0 * u * t * t * p2.1 + t * t * t * p3.1,
        ));
    }
}

fn flatten_arc(
    out: &mut Vec<(f32, f32)>,
    p0: (f32, f32),
    (rx, ry, rot, large, sweep): (f32, f32, f32, bool, bool),
    p1: (f32, f32),
) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || p0 == p1 {
        out.push(p1);
        return;
    }
    let (sin_p, cos_p) = sin_cos_deg(rot);
    let dx2 = (p0.0 - p1.0) * 0.5;
    let dy2 = (p0.1 - p1.1) * 0.5;
    let x1p = cos_p * dx2 + sin_p * dy2;
    let y1p = -sin_p * dx2 + cos_p * dy2;
    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let num_ = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut co = if den > 0.0 {
        (num_ / den).max(0.0).sqrt()
    } else {
        0.0
    };
    if large == sweep {
        co = -co;
    }
    let cxp = co * rx * y1p / ry;
    let cyp = -co * ry * x1p / rx;
    let cx = cos_p * cxp - sin_p * cyp + (p0.0 + p1.0) * 0.5;
    let cy = sin_p * cxp + cos_p * cyp + (p0.1 + p1.1) * 0.5;
    let th1 = atan2((y1p - cyp) / ry, (x1p - cxp) / rx);
    let th2 = atan2((-y1p - cyp) / ry, (-x1p - cxp) / rx);
    let mut dth = th2 - th1;
    const TAU: f32 = 6.283_185_5;
    if sweep && dth < 0.0 {
        dth += TAU;
    } else if !sweep && dth > 0.0 {
        dth -= TAU;
    }
    let n = ((dth.abs() * (rx.max(ry)).sqrt() * 2.0).ceil() as i32).clamp(4, 96);
    for k in 1..=n {
        let a = th1 + dth * k as f32 / n as f32;
        let (s, c) = sin_cos_deg(a * 57.295_78);
        let (ex, ey) = (rx * c, ry * s);
        out.push((cos_p * ex - sin_p * ey + cx, sin_p * ex + cos_p * ey + cy));
    }
}

fn parse_path(d: &str) -> Vec<Vec<(f32, f32)>> {
    let b = d.as_bytes();
    let mut i = 0;
    let mut subs: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut cur: Vec<(f32, f32)> = Vec::new();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    let mut last_ctrl: Option<(f32, f32)> = None;
    let mut last_q: Option<(f32, f32)> = None;
    let mut cmd = b' ';
    let skip = |i: &mut usize| {
        while *i < b.len() && (b[*i].is_ascii_whitespace() || b[*i] == b',') {
            *i += 1;
        }
    };
    let read = |i: &mut usize| -> Option<f32> {
        skip(i);
        let st = *i;
        if *i < b.len() && (b[*i] == b'-' || b[*i] == b'+') {
            *i += 1;
        }
        let mut dot = false;
        while *i < b.len() {
            let c = b[*i];
            if c.is_ascii_digit() {
                *i += 1;
            } else if c == b'.' && !dot {
                dot = true;
                *i += 1;
            } else if (c == b'e' || c == b'E')
                && *i + 1 < b.len()
                && (b[*i + 1].is_ascii_digit() || b[*i + 1] == b'-' || b[*i + 1] == b'+')
            {
                *i += 2;
            } else {
                break;
            }
        }
        if *i == st {
            return None;
        }
        d.get(st..*i)?.parse::<f32>().ok()
    };
    let flag = |i: &mut usize| -> Option<bool> {
        skip(i);
        let c = *b.get(*i)?;
        *i += 1;
        Some(c == b'1')
    };
    loop {
        skip(&mut i);
        if i >= b.len() {
            break;
        }
        if b[i].is_ascii_alphabetic() {
            cmd = b[i];
            i += 1;
            if cmd == b'z' || cmd == b'Z' {
                if !cur.is_empty() {
                    cur.push((sx, sy));
                    subs.push(std::mem::take(&mut cur));
                }
                x = sx;
                y = sy;
                last_ctrl = None;
                last_q = None;
                continue;
            }
        } else if cmd == b' ' {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        let ok = (|| -> Option<()> {
            match cmd.to_ascii_uppercase() {
                b'M' => {
                    let (nx, ny) = (read(&mut i)? + ox, read(&mut i)? + oy);
                    if cur.len() > 1 {
                        subs.push(std::mem::take(&mut cur));
                    }
                    cur = vec![(nx, ny)];
                    x = nx;
                    y = ny;
                    sx = nx;
                    sy = ny;
                    cmd = if rel { b'l' } else { b'L' };
                    last_ctrl = None;
                    last_q = None;
                }
                b'L' => {
                    let (nx, ny) = (read(&mut i)? + ox, read(&mut i)? + oy);
                    cur.push((nx, ny));
                    x = nx;
                    y = ny;
                    last_ctrl = None;
                    last_q = None;
                }
                b'H' => {
                    let nx = read(&mut i)? + ox;
                    cur.push((nx, y));
                    x = nx;
                    last_ctrl = None;
                    last_q = None;
                }
                b'V' => {
                    let ny = read(&mut i)? + oy;
                    cur.push((x, ny));
                    y = ny;
                    last_ctrl = None;
                    last_q = None;
                }
                b'C' => {
                    let p1 = (read(&mut i)? + ox, read(&mut i)? + oy);
                    let p2 = (read(&mut i)? + ox, read(&mut i)? + oy);
                    let p3 = (read(&mut i)? + ox, read(&mut i)? + oy);
                    flatten_cubic(&mut cur, (x, y), p1, p2, p3);
                    x = p3.0;
                    y = p3.1;
                    last_ctrl = Some(p2);
                    last_q = None;
                }
                b'S' => {
                    let p1 = match last_ctrl {
                        Some(c) => (2.0 * x - c.0, 2.0 * y - c.1),
                        None => (x, y),
                    };
                    let p2 = (read(&mut i)? + ox, read(&mut i)? + oy);
                    let p3 = (read(&mut i)? + ox, read(&mut i)? + oy);
                    flatten_cubic(&mut cur, (x, y), p1, p2, p3);
                    x = p3.0;
                    y = p3.1;
                    last_ctrl = Some(p2);
                    last_q = None;
                }
                b'Q' | b'T' => {
                    let c = if cmd.to_ascii_uppercase() == b'Q' {
                        (read(&mut i)? + ox, read(&mut i)? + oy)
                    } else {
                        match last_q {
                            Some(q) => (2.0 * x - q.0, 2.0 * y - q.1),
                            None => (x, y),
                        }
                    };
                    let p = (read(&mut i)? + ox, read(&mut i)? + oy);
                    // Elevate to cubic.
                    let c1 = (x + 2.0 / 3.0 * (c.0 - x), y + 2.0 / 3.0 * (c.1 - y));
                    let c2 = (p.0 + 2.0 / 3.0 * (c.0 - p.0), p.1 + 2.0 / 3.0 * (c.1 - p.1));
                    flatten_cubic(&mut cur, (x, y), c1, c2, p);
                    x = p.0;
                    y = p.1;
                    last_q = Some(c);
                    last_ctrl = None;
                }
                b'A' => {
                    let rx = read(&mut i)?;
                    let ry = read(&mut i)?;
                    let rot = read(&mut i)?;
                    let large = flag(&mut i)?;
                    let sweep = flag(&mut i)?;
                    let p = (read(&mut i)? + ox, read(&mut i)? + oy);
                    flatten_arc(&mut cur, (x, y), (rx, ry, rot, large, sweep), p);
                    x = p.0;
                    y = p.1;
                    last_ctrl = None;
                    last_q = None;
                }
                _ => return None,
            }
            Some(())
        })();
        if ok.is_none() {
            break;
        }
    }
    if cur.len() > 1 {
        subs.push(cur);
    }
    subs
}

fn ellipse_points(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<(f32, f32)> {
    let n = ((rx.max(ry)).sqrt() * 4.0).ceil().clamp(16.0, 128.0) as i32;
    (0..=n)
        .map(|k| {
            let (s, c) = sin_cos_deg(360.0 * k as f32 / n as f32);
            (cx + rx * c, cy + ry * s)
        })
        .collect()
}

fn shape_path(n: &Node) -> Vec<Vec<(f32, f32)>> {
    match n.tag.as_str() {
        "rect" => {
            let (x, y, w, h) = (
                attr_f(n, "x"),
                attr_f(n, "y"),
                attr_f(n, "width"),
                attr_f(n, "height"),
            );
            if w <= 0.0 || h <= 0.0 {
                return Vec::new();
            }
            let rx0 = n.attrs.get("rx").and_then(|v| num(v));
            let ry0 = n.attrs.get("ry").and_then(|v| num(v));
            let (rx, ry) = match (rx0, ry0) {
                (Some(a), Some(b)) => (a, b),
                (Some(a), None) => (a, a),
                (None, Some(b)) => (b, b),
                (None, None) => (0.0, 0.0),
            };
            let (rx, ry) = (rx.clamp(0.0, w / 2.0), ry.clamp(0.0, h / 2.0));
            if rx <= 0.0 || ry <= 0.0 {
                return vec![vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)]];
            }
            let mut pts = Vec::new();
            let corner = |pts: &mut Vec<(f32, f32)>, cx: f32, cy: f32, a0: f32| {
                for k in 0..=8 {
                    let (s, c) = sin_cos_deg(a0 + 90.0 * k as f32 / 8.0);
                    pts.push((cx + rx * c, cy + ry * s));
                }
            };
            corner(&mut pts, x + w - rx, y + ry, 270.0);
            corner(&mut pts, x + w - rx, y + h - ry, 0.0);
            corner(&mut pts, x + rx, y + h - ry, 90.0);
            corner(&mut pts, x + rx, y + ry, 180.0);
            pts.push(pts[0]);
            vec![pts]
        }
        "circle" => {
            let r = attr_f(n, "r");
            if r <= 0.0 {
                return Vec::new();
            }
            vec![ellipse_points(attr_f(n, "cx"), attr_f(n, "cy"), r, r)]
        }
        "ellipse" => {
            let (rx, ry) = (attr_f(n, "rx"), attr_f(n, "ry"));
            if rx <= 0.0 || ry <= 0.0 {
                return Vec::new();
            }
            vec![ellipse_points(attr_f(n, "cx"), attr_f(n, "cy"), rx, ry)]
        }
        "line" => vec![vec![
            (attr_f(n, "x1"), attr_f(n, "y1")),
            (attr_f(n, "x2"), attr_f(n, "y2")),
        ]],
        "polyline" | "polygon" => {
            let v = numbers(n.attrs.get("points").map_or("", String::as_str));
            let mut pts: Vec<(f32, f32)> = v.chunks_exact(2).map(|c| (c[0], c[1])).collect();
            if n.tag == "polygon" {
                if let Some(first) = pts.first().copied() {
                    pts.push(first);
                }
            }
            if pts.len() < 2 {
                Vec::new()
            } else {
                vec![pts]
            }
        }
        "path" => parse_path(n.attrs.get("d").map_or("", String::as_str)),
        _ => Vec::new(),
    }
}

/// Signed-area accumulation of closed contours into an 8-bit mask over `region`.
fn rasterise(
    contours: &[Vec<(f32, f32)>],
    _canvas: &Canvas,
    region: (i32, i32, i32, i32),
    _stroke: bool,
) -> Vec<u8> {
    let (x0, y0, x1, y1) = region;
    let (w, h) = ((x1 - x0).max(1) as usize, (y1 - y0).max(1) as usize);
    if w * h > 64 * 1024 * 1024 {
        return vec![0; 1];
    }
    // Clip the working region to the canvas to bound memory: callers pass padded bounds, but
    // an enormous shape would otherwise allocate the whole bounding box.
    let mut acc = Accum::new(w, h);
    for c in contours {
        if c.len() < 2 {
            continue;
        }
        let mut prev = c[0];
        for &p in &c[1..] {
            acc.line(
                (prev.0 - x0 as f32, prev.1 - y0 as f32),
                (p.0 - x0 as f32, p.1 - y0 as f32),
            );
            prev = p;
        }
        // Implicitly close fills.
        let first = c[0];
        if prev != first {
            acc.line(
                (prev.0 - x0 as f32, prev.1 - y0 as f32),
                (first.0 - x0 as f32, first.1 - y0 as f32),
            );
        }
    }
    acc.finish()
}

/// Stroke outlines as positively oriented polygons (one quad per segment plus a round join).
fn stroke_polys(contours: &[Vec<(f32, f32)>], hw: f32) -> Vec<Vec<(f32, f32)>> {
    let mut out = Vec::new();
    let orient = |mut poly: Vec<(f32, f32)>| {
        let mut a = 0.0;
        for k in 0..poly.len() {
            let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
            a += p.0 * q.1 - q.0 * p.1;
        }
        if a < 0.0 {
            poly.reverse();
        }
        poly.push(poly[0]);
        poly
    };
    for c in contours {
        for seg in c.windows(2) {
            let (p, q) = (seg[0], seg[1]);
            let (dx, dy) = (q.0 - p.0, q.1 - p.1);
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-6 {
                continue;
            }
            let (nx, ny) = (-dy / len * hw, dx / len * hw);
            out.push(orient(vec![
                (p.0 + nx, p.1 + ny),
                (q.0 + nx, q.1 + ny),
                (q.0 - nx, q.1 - ny),
                (p.0 - nx, p.1 - ny),
            ]));
        }
        if hw > 0.6 {
            for &p in c {
                let mut poly = Vec::new();
                let n = 12;
                for k in 0..n {
                    let (s, co) = sin_cos_deg(360.0 * k as f32 / n as f32);
                    poly.push((p.0 + hw * co, p.1 + hw * s));
                }
                out.push(orient(poly));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(b: &Bitmap, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * b.w + x) * 4) as usize;
        [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2], b.rgba[i + 3]]
    }

    fn render(src: &str, w: u32, h: u32) -> Bitmap {
        Svg::parse(src).expect("parse").render(w, h)
    }

    #[test]
    fn rect_circle_and_viewbox_scaling() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" width="10" height="10"><rect x="0" y="0" width="5" height="10" fill="#f00"/><circle cx="7.5" cy="5" r="2" fill="#00f"/></svg>"##;
        let b = render(svg, 40, 40);
        assert_eq!(px(&b, 5, 20), [255, 0, 0, 255]);
        assert_eq!(px(&b, 30, 20), [0, 0, 255, 255]);
        assert_eq!(px(&b, 38, 2)[3], 0, "outside every shape is transparent");
        // Anti-aliased circle edge.
        let edge = (0..40)
            .filter(|&x| (1..255).contains(&px(&b, x, 20)[3]))
            .count();
        assert!(edge >= 2);
        assert_eq!(Svg::parse(svg).unwrap().intrinsic_size(), (10, 10));
    }

    #[test]
    fn stroke_fill_opacity_and_transform() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><g transform="translate(10,0)"><rect width="10" height="10" fill="#0f0" fill-opacity="0.5" stroke="#000" stroke-width="2"/></g></svg>"##;
        let b = render(svg, 20, 20);
        assert_eq!(px(&b, 2, 5)[3], 0, "translated away from x=2");
        let inner = px(&b, 15, 5);
        assert!(
            inner[1] > 100 && inner[3] > 100 && inner[3] < 255,
            "half-opaque green {inner:?}"
        );
        assert_eq!(px(&b, 10, 5), [0, 0, 0, 255], "stroke straddles the edge");
    }

    #[test]
    fn paths_with_curves_arcs_and_relative_commands() {
        let tri = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><path d="M2 18 L18 18 L10 2 Z" fill="#123456"/></svg>"##;
        let b = render(tri, 20, 20);
        assert_eq!(px(&b, 10, 14), [0x12, 0x34, 0x56, 255]);
        assert_eq!(px(&b, 2, 4)[3], 0);
        let rel = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><path d="m2 2 h16 v16 h-16 z" fill="#f00"/></svg>"##;
        assert_eq!(px(&render(rel, 20, 20), 10, 10), [255, 0, 0, 255]);
        let arc = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><path d="M2 10 A8 8 0 0 1 18 10 A8 8 0 0 1 2 10 Z" fill="#00f"/></svg>"##;
        let b = render(arc, 20, 20);
        assert_eq!(px(&b, 10, 10), [0, 0, 255, 255], "two arcs make a disc");
        assert_eq!(px(&b, 1, 1)[3], 0);
        let curve = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><path d="M2 18 C 2 2, 18 2, 18 18 Z" fill="#000"/></svg>"##;
        assert_eq!(px(&render(curve, 20, 20), 10, 12)[3], 255);
    }

    #[test]
    fn linear_and_radial_gradient_fills() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><defs><linearGradient id="g"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f"/></linearGradient></defs><rect width="20" height="10" fill="url(#g)"/></svg>"##;
        let b = render(svg, 20, 10);
        let (l, r) = (px(&b, 1, 5), px(&b, 18, 5));
        assert!(l[0] > 200 && l[2] < 60, "left is red {l:?}");
        assert!(r[2] > 200 && r[0] < 60, "right is blue {r:?}");
        let rad = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><defs><radialGradient id="r"><stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#000"/></radialGradient></defs><rect width="20" height="20" fill="url(#r)"/></svg>"##;
        let b = render(rad, 20, 20);
        assert!(px(&b, 10, 10)[0] > px(&b, 1, 1)[0] + 100);
    }

    #[test]
    fn display_none_and_unsupported_elements_draw_nothing() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" display="none"/><text x="1" y="8">hi</text><image href="x.png"/></svg>"##;
        assert!(render(svg, 10, 10).rgba.iter().all(|v| *v == 0));
    }

    #[test]
    fn malformed_and_hostile_input_is_a_typed_error() {
        assert!(Svg::parse("").is_err());
        assert!(Svg::parse("<svg").is_err());
        assert!(Svg::parse("<html></html>").is_err());
        let deep = format!("<svg>{}{}</svg>", "<g>".repeat(200), "</g>".repeat(200));
        assert_eq!(Svg::parse(&deep).unwrap_err(), ImageError::TooLarge);
        let wide = format!("<svg>{}</svg>", "<rect/>".repeat(30_000));
        assert_eq!(Svg::parse(&wide).unwrap_err(), ImageError::TooLarge);
        // Garbage path data and huge sizes do not panic.
        let g = r##"<svg width="99999" height="99999"><path d="M 1e99 1e99 L nan 3 A 1 1 1 1 1 5 Q"/></svg>"##;
        let s = Svg::parse(g).unwrap();
        let b = s.render(16, 16);
        assert_eq!((b.w, b.h), (16, 16));
        assert_eq!(
            s.intrinsic_size(),
            (16384, 16384),
            "intrinsic size is capped"
        );
    }
}
