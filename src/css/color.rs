//! CSS `<color>` parsing with alpha, `hsl()`, the full named-color table and compositing.
//!
//! `layout::parse_color` stays the renderer's parser (opaque RGB only, a subset of names);
//! this module is the accessibility/computed-style parser, where alpha matters because WCAG
//! contrast is computed on the *composited* colour.

/// sRGB colour with straight (non-premultiplied) alpha in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl Rgba {
    pub const BLACK: Rgba = Rgba::opaque(0, 0, 0);
    pub const WHITE: Rgba = Rgba::opaque(255, 255, 255);
    pub const TRANSPARENT: Rgba = Rgba {
        r: 0,
        g: 0,
        b: 0,
        a: 0.0,
    };

    pub const fn opaque(r: u8, g: u8, b: u8) -> Rgba {
        Rgba { r, g, b, a: 1.0 }
    }

    pub fn is_opaque(&self) -> bool {
        self.a >= 0.999
    }

    pub fn is_transparent(&self) -> bool {
        self.a <= 0.001
    }

    /// `self` painted over `backdrop` (standard source-over compositing).
    pub fn over(self, backdrop: Rgba) -> Rgba {
        let a = self.a.clamp(0.0, 1.0);
        let ba = backdrop.a.clamp(0.0, 1.0);
        let out_a = a + ba * (1.0 - a);
        if out_a <= 0.0 {
            return Rgba::TRANSPARENT;
        }
        let mix = |s: u8, b: u8| -> u8 {
            let v = (f32::from(s) * a + f32::from(b) * ba * (1.0 - a)) / out_a;
            v.round().clamp(0.0, 255.0) as u8
        };
        Rgba {
            r: mix(self.r, backdrop.r),
            g: mix(self.g, backdrop.g),
            b: mix(self.b, backdrop.b),
            a: out_a,
        }
    }

    /// Same colour with alpha multiplied by `factor` (used for `opacity`).
    pub fn with_alpha_scaled(self, factor: f32) -> Rgba {
        Rgba {
            a: (self.a * factor).clamp(0.0, 1.0),
            ..self
        }
    }
}

/// The computed-value serialisation: `rgb(r, g, b)`, or `rgba(r, g, b, a)` when not opaque.
pub fn serialize_color(c: Rgba) -> String {
    if c.is_opaque() {
        format!("rgb({}, {}, {})", c.r, c.g, c.b)
    } else {
        let a = (f64::from(c.a) * 1000.0).round() / 1000.0;
        format!("rgba({}, {}, {}, {})", c.r, c.g, c.b, a)
    }
}

/// Parse any CSS colour this module understands. `currentcolor` and `inherit` return `None`
/// (callers resolve them against the cascade); `transparent` returns alpha 0.
pub fn parse_css_color(input: &str) -> Option<Rgba> {
    let v = input.trim();
    if v.is_empty() {
        return None;
    }
    if let Some(hex) = v.strip_prefix('#') {
        return parse_hex(hex);
    }
    let lower = v.to_ascii_lowercase();
    if let Some(open) = lower.find('(') {
        let name = lower[..open].trim();
        let inner = lower[open + 1..].strip_suffix(')')?;
        return match name {
            "rgb" | "rgba" => parse_rgb(inner),
            "hsl" | "hsla" => parse_hsl(inner),
            _ => None,
        };
    }
    named(&lower)
}

fn parse_hex(h: &str) -> Option<Rgba> {
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let nib = |c: u8| -> u8 { (c as char).to_digit(16).unwrap_or(0) as u8 };
    let b = h.as_bytes();
    match b.len() {
        3 | 4 => {
            let a = if b.len() == 4 {
                f32::from(nib(b[3]) * 17) / 255.0
            } else {
                1.0
            };
            Some(Rgba {
                r: nib(b[0]) * 17,
                g: nib(b[1]) * 17,
                b: nib(b[2]) * 17,
                a,
            })
        }
        6 | 8 => {
            let byte = |i: usize| nib(b[i]) * 16 + nib(b[i + 1]);
            let a = if b.len() == 8 {
                f32::from(byte(6)) / 255.0
            } else {
                1.0
            };
            Some(Rgba {
                r: byte(0),
                g: byte(2),
                b: byte(4),
                a,
            })
        }
        _ => None,
    }
}

/// Split a function body into components on commas, whitespace and a `/` alpha separator.
fn components(inner: &str) -> Vec<&str> {
    inner
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_alpha(s: &str) -> Option<f32> {
    let v = if let Some(p) = s.strip_suffix('%') {
        p.parse::<f32>().ok()? / 100.0
    } else {
        s.parse::<f32>().ok()?
    };
    Some(v.clamp(0.0, 1.0))
}

fn parse_rgb(inner: &str) -> Option<Rgba> {
    let parts = components(inner);
    if parts.len() < 3 || parts.len() > 4 {
        return None;
    }
    let chan = |s: &str| -> Option<u8> {
        let v = if let Some(p) = s.strip_suffix('%') {
            p.parse::<f32>().ok()? * 2.55
        } else {
            s.parse::<f32>().ok()?
        };
        Some(v.round().clamp(0.0, 255.0) as u8)
    };
    let a = match parts.get(3) {
        Some(s) => parse_alpha(s)?,
        None => 1.0,
    };
    Some(Rgba {
        r: chan(parts[0])?,
        g: chan(parts[1])?,
        b: chan(parts[2])?,
        a,
    })
}

fn parse_hsl(inner: &str) -> Option<Rgba> {
    let parts = components(inner);
    if parts.len() < 3 || parts.len() > 4 {
        return None;
    }
    let hue_s = parts[0];
    let hue = if let Some(d) = hue_s.strip_suffix("deg") {
        d.parse::<f32>().ok()?
    } else if let Some(t) = hue_s.strip_suffix("turn") {
        t.parse::<f32>().ok()? * 360.0
    } else if let Some(r) = hue_s.strip_suffix("rad") {
        r.parse::<f32>().ok()?.to_degrees()
    } else {
        hue_s.parse::<f32>().ok()?
    };
    let pct = |s: &str| -> Option<f32> {
        Some((s.strip_suffix('%').unwrap_or(s).parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0))
    };
    let s = pct(parts[1])?;
    let l = pct(parts[2])?;
    let a = match parts.get(3) {
        Some(x) => parse_alpha(x)?,
        None => 1.0,
    };
    let h = hue.rem_euclid(360.0) / 360.0;
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let f = |mut t: f32| -> u8 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    Some(Rgba {
        r: f(h + 1.0 / 3.0),
        g: f(h),
        b: f(h - 1.0 / 3.0),
        a,
    })
}

/// CSS Color 4 named colours (all 148, plus `transparent`).
fn named(name: &str) -> Option<Rgba> {
    if name == "transparent" {
        return Some(Rgba::TRANSPARENT);
    }
    let (r, g, b) = match name {
        "aliceblue" => (240, 248, 255),
        "antiquewhite" => (250, 235, 215),
        "aqua" | "cyan" => (0, 255, 255),
        "aquamarine" => (127, 255, 212),
        "azure" => (240, 255, 255),
        "beige" => (245, 245, 220),
        "bisque" => (255, 228, 196),
        "black" => (0, 0, 0),
        "blanchedalmond" => (255, 235, 205),
        "blue" => (0, 0, 255),
        "blueviolet" => (138, 43, 226),
        "brown" => (165, 42, 42),
        "burlywood" => (222, 184, 135),
        "cadetblue" => (95, 158, 160),
        "chartreuse" => (127, 255, 0),
        "chocolate" => (210, 105, 30),
        "coral" => (255, 127, 80),
        "cornflowerblue" => (100, 149, 237),
        "cornsilk" => (255, 248, 220),
        "crimson" => (220, 20, 60),
        "darkblue" => (0, 0, 139),
        "darkcyan" => (0, 139, 139),
        "darkgoldenrod" => (184, 134, 11),
        "darkgray" | "darkgrey" => (169, 169, 169),
        "darkgreen" => (0, 100, 0),
        "darkkhaki" => (189, 183, 107),
        "darkmagenta" => (139, 0, 139),
        "darkolivegreen" => (85, 107, 47),
        "darkorange" => (255, 140, 0),
        "darkorchid" => (153, 50, 204),
        "darkred" => (139, 0, 0),
        "darksalmon" => (233, 150, 122),
        "darkseagreen" => (143, 188, 143),
        "darkslateblue" => (72, 61, 139),
        "darkslategray" | "darkslategrey" => (47, 79, 79),
        "darkturquoise" => (0, 206, 209),
        "darkviolet" => (148, 0, 211),
        "deeppink" => (255, 20, 147),
        "deepskyblue" => (0, 191, 255),
        "dimgray" | "dimgrey" => (105, 105, 105),
        "dodgerblue" => (30, 144, 255),
        "firebrick" => (178, 34, 34),
        "floralwhite" => (255, 250, 240),
        "forestgreen" => (34, 139, 34),
        "fuchsia" | "magenta" => (255, 0, 255),
        "gainsboro" => (220, 220, 220),
        "ghostwhite" => (248, 248, 255),
        "gold" => (255, 215, 0),
        "goldenrod" => (218, 165, 32),
        "gray" | "grey" => (128, 128, 128),
        "green" => (0, 128, 0),
        "greenyellow" => (173, 255, 47),
        "honeydew" => (240, 255, 240),
        "hotpink" => (255, 105, 180),
        "indianred" => (205, 92, 92),
        "indigo" => (75, 0, 130),
        "ivory" => (255, 255, 240),
        "khaki" => (240, 230, 140),
        "lavender" => (230, 230, 250),
        "lavenderblush" => (255, 240, 245),
        "lawngreen" => (124, 252, 0),
        "lemonchiffon" => (255, 250, 205),
        "lightblue" => (173, 216, 230),
        "lightcoral" => (240, 128, 128),
        "lightcyan" => (224, 255, 255),
        "lightgoldenrodyellow" => (250, 250, 210),
        "lightgray" | "lightgrey" => (211, 211, 211),
        "lightgreen" => (144, 238, 144),
        "lightpink" => (255, 182, 193),
        "lightsalmon" => (255, 160, 122),
        "lightseagreen" => (32, 178, 170),
        "lightskyblue" => (135, 206, 250),
        "lightslategray" | "lightslategrey" => (119, 136, 153),
        "lightsteelblue" => (176, 196, 222),
        "lightyellow" => (255, 255, 224),
        "lime" => (0, 255, 0),
        "limegreen" => (50, 205, 50),
        "linen" => (250, 240, 230),
        "maroon" => (128, 0, 0),
        "mediumaquamarine" => (102, 205, 170),
        "mediumblue" => (0, 0, 205),
        "mediumorchid" => (186, 85, 211),
        "mediumpurple" => (147, 112, 219),
        "mediumseagreen" => (60, 179, 113),
        "mediumslateblue" => (123, 104, 238),
        "mediumspringgreen" => (0, 250, 154),
        "mediumturquoise" => (72, 209, 204),
        "mediumvioletred" => (199, 21, 133),
        "midnightblue" => (25, 25, 112),
        "mintcream" => (245, 255, 250),
        "mistyrose" => (255, 228, 225),
        "moccasin" => (255, 228, 181),
        "navajowhite" => (255, 222, 173),
        "navy" => (0, 0, 128),
        "oldlace" => (253, 245, 230),
        "olive" => (128, 128, 0),
        "olivedrab" => (107, 142, 35),
        "orange" => (255, 165, 0),
        "orangered" => (255, 69, 0),
        "orchid" => (218, 112, 214),
        "palegoldenrod" => (238, 232, 170),
        "palegreen" => (152, 251, 152),
        "paleturquoise" => (175, 238, 238),
        "palevioletred" => (219, 112, 147),
        "papayawhip" => (255, 239, 213),
        "peachpuff" => (255, 218, 185),
        "peru" => (205, 133, 63),
        "pink" => (255, 192, 203),
        "plum" => (221, 160, 221),
        "powderblue" => (176, 224, 230),
        "purple" => (128, 0, 128),
        "rebeccapurple" => (102, 51, 153),
        "red" => (255, 0, 0),
        "rosybrown" => (188, 143, 143),
        "royalblue" => (65, 105, 225),
        "saddlebrown" => (139, 69, 19),
        "salmon" => (250, 128, 114),
        "sandybrown" => (244, 164, 96),
        "seagreen" => (46, 139, 87),
        "seashell" => (255, 245, 238),
        "sienna" => (160, 82, 45),
        "silver" => (192, 192, 192),
        "skyblue" => (135, 206, 235),
        "slateblue" => (106, 90, 205),
        "slategray" | "slategrey" => (112, 128, 144),
        "snow" => (255, 250, 250),
        "springgreen" => (0, 255, 127),
        "steelblue" => (70, 130, 180),
        "tan" => (210, 180, 140),
        "teal" => (0, 128, 128),
        "thistle" => (216, 191, 216),
        "tomato" => (255, 99, 71),
        "turquoise" => (64, 224, 208),
        "violet" => (238, 130, 238),
        "wheat" => (245, 222, 179),
        "white" => (255, 255, 255),
        "whitesmoke" => (245, 245, 245),
        "yellow" => (255, 255, 0),
        "yellowgreen" => (154, 205, 50),
        // System colours resolved to their Chromium light-scheme values.
        "canvas" | "field" | "window" => (255, 255, 255),
        "canvastext" | "fieldtext" | "windowtext" | "buttontext" => (0, 0, 0),
        "buttonface" => (239, 239, 239),
        "buttonborder" => (118, 118, 118),
        "graytext" => (109, 109, 109),
        "linktext" => (0, 0, 238),
        _ => return None,
    };
    Some(Rgba::opaque(r, g, b))
}

/// Parse a CSS length to pixels. `em`/`rem` use `font_px`/16, `pt` is 4/3 px, `%` is not a
/// length here. Unitless `0` is allowed.
pub fn parse_length_px(input: &str, font_px: f64) -> Option<f64> {
    let v = input.trim().to_ascii_lowercase();
    if v.is_empty() {
        return None;
    }
    let (num, unit) = match v.find(|c: char| c.is_ascii_alphabetic()) {
        Some(p) => (&v[..p], &v[p..]),
        None => (v.as_str(), ""),
    };
    let n = num.trim().parse::<f64>().ok()?;
    let px = match unit {
        "px" | "" if unit == "px" || n == 0.0 => n,
        "pt" => n * 4.0 / 3.0,
        "pc" => n * 16.0,
        "in" => n * 96.0,
        "cm" => n * 96.0 / 2.54,
        "mm" => n * 96.0 / 25.4,
        "em" => n * font_px,
        "rem" => n * 16.0,
        "ex" => n * font_px * 0.5,
        "ch" => n * font_px * 0.5,
        "vw" | "vh" | "vmin" | "vmax" => return None, // viewport units need a viewport
        _ => return None,
    };
    Some(px)
}
