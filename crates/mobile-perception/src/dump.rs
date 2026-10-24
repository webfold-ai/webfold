//! The uiautomator XML parser.
//!
//! Ported from tapflow's `packages/android-agent/src/uiTree.ts` (MIT, Copyright (c) 2026 tapflow
//! contributors, commit b701b84; see `THIRD_PARTY/tapflow-MIT.txt`). The behaviour that matters is
//! kept rule for rule; the implementation (a real XML reader instead of regular expressions, bounds,
//! the richer node) is ours.

use computer_mobile_core::{
    DisplayInfo, Node, NodeFrame, NodePx, Role, Rotation, TreeError, TreeOrigin, UiTree,
};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

/// Largest XML accepted.
pub const MAX_XML_BYTES: usize = 8 * 1024 * 1024;
/// Most nodes read from one dump. A hostile app can build a huge view tree; past this the dump is
/// refused rather than truncated (a truncated tree would hide elements without saying so).
pub const MAX_NODES: usize = 20_000;
/// Longest text kept per attribute, in characters.
const MAX_TEXT_CHARS: usize = 1024;

/// The window's own decor. Android gives almost every view an id, the framework's included, so "an id
/// keeps a node" would otherwise put these full-width layers in every tree. Only these:
/// `android:id/` as a whole also covers real targets such as `android:id/progress`.
const DECOR_IDS: [&str; 3] = [
    "android:id/content",
    "android:id/statusBarBackground",
    "android:id/navigationBarBackground",
];

/// Ordered; first match wins. Composite names (ToggleButton, RadioButton, AutoCompleteTextView,
/// ImageButton) must hit their specific role before the generic Button/TextView/Image substrings.
fn role_of(class: &str) -> Role {
    const RULES: [(&[&str], Role); 9] = [
        (
            &["EditText", "AutoCompleteTextView", "SearchView"],
            Role::Input,
        ),
        (
            &["CheckBox", "CheckedTextView", "RadioButton"],
            Role::Checkbox,
        ),
        (&["Switch", "Toggle"], Role::Switch),
        (&["SeekBar", "RatingBar"], Role::Slider),
        (&["TabWidget", "TabLayout", "TabView"], Role::Tab),
        (&["Button"], Role::Button),
        (&["Image"], Role::Image),
        (
            &[
                "RecyclerView",
                "ListView",
                "GridView",
                "ScrollView",
                "ViewPager",
            ],
            Role::List,
        ),
        (&["TextView"], Role::Text),
    ];
    RULES
        .iter()
        .find(|(needles, _)| needles.iter().any(|n| class.contains(n)))
        .map_or(Role::Other, |(_, role)| *role)
}

#[derive(Default)]
struct Raw {
    text: String,
    desc: String,
    id: String,
    class: String,
    package: String,
    hint: String,
    bounds: Option<(i64, i64, i64, i64)>,
    clickable: bool,
    long_clickable: bool,
    checkable: bool,
    checked: bool,
    scrollable: bool,
    focused: bool,
    password: bool,
    /// `enabled` defaults to true: only an explicit "false" disables.
    disabled: bool,
}

fn parse_bounds(v: &str) -> Option<(i64, i64, i64, i64)> {
    // "[x1,y1][x2,y2]"
    let v = v.strip_prefix('[')?.strip_suffix(']')?;
    let (a, b) = v.split_once("][")?;
    let (x1, y1) = a.split_once(',')?;
    let (x2, y2) = b.split_once(',')?;
    Some((
        x1.parse().ok()?,
        y1.parse().ok()?,
        x2.parse().ok()?,
        y2.parse().ok()?,
    ))
}

fn bounded(s: &str) -> String {
    s.chars().take(MAX_TEXT_CHARS).collect()
}

fn read_node(e: &BytesStart<'_>) -> Raw {
    let mut r = Raw::default();
    for a in e.attributes().flatten() {
        let key = a.key.as_ref();
        // A value that does not unescape (a stray `&`, an invalid character reference) is kept raw
        // rather than failing the whole dump: the node is still on the screen.
        let val = match a.normalized_value(XmlVersion::Explicit1_0) {
            Ok(v) => v.into_owned(),
            Err(_) => String::from_utf8_lossy(&a.value).into_owned(),
        };
        let flag = val == "true";
        match key {
            b"text" => r.text = bounded(&val),
            b"content-desc" => r.desc = bounded(&val),
            b"resource-id" => r.id = bounded(&val),
            b"class" => r.class = bounded(&val),
            b"package" => r.package = bounded(&val),
            b"hint" => r.hint = bounded(&val),
            b"bounds" => r.bounds = parse_bounds(&val),
            b"clickable" => r.clickable = flag,
            b"long-clickable" => r.long_clickable = flag,
            b"checkable" => r.checkable = flag,
            b"checked" => r.checked = flag,
            b"scrollable" => r.scrollable = flag,
            b"focused" => r.focused = flag,
            b"password" => r.password = flag,
            b"enabled" => r.disabled = val == "false",
            _ => {}
        }
    }
    r
}

fn round4(n: f64) -> f64 {
    (n * 10_000.0).round() / 10_000.0
}

/// Down, for a far edge: `x + width` must not reach past 1 by a rounding step.
fn floor4(n: f64) -> f64 {
    ((n * 10_000.0 + 1e-9).floor() / 10_000.0).max(0.0)
}

fn sanitize_for_error(s: &str) -> String {
    s.chars()
        .take(200)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Parses `uiautomator dump` XML into a [`UiTree`].
///
/// `dpi` is the display density (the dump does not carry it); `origin` records how the dump was
/// taken. Errors, never an empty tree: output that is not a hierarchy (for example "could not get
/// idle state") is [`TreeError::NotAHierarchy`], a hierarchy with no node is
/// [`TreeError::Parse`], and one whose nodes have no usable bounds is [`TreeError::NoUsableBounds`].
pub fn parse_uiautomator(xml: &str, dpi: u16, origin: TreeOrigin) -> Result<UiTree, TreeError> {
    if xml.len() > MAX_XML_BYTES {
        return Err(TreeError::Parse("the dump is too large".into()));
    }
    if !xml.contains("<hierarchy") {
        let shown = sanitize_for_error(xml);
        return Err(TreeError::NotAHierarchy(if shown.is_empty() {
            "(empty output)".into()
        } else {
            shown
        }));
    }

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut raws: Vec<Raw> = Vec::new();
    let mut rotation = 0u8;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match e.name().as_ref() {
                b"node" => {
                    if raws.len() >= MAX_NODES {
                        return Err(TreeError::Parse(format!(
                            "the dump has more than {MAX_NODES} nodes"
                        )));
                    }
                    raws.push(read_node(&e));
                }
                b"hierarchy" => {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"rotation" {
                            rotation = std::str::from_utf8(&a.value)
                                .ok()
                                .and_then(|v| v.parse().ok())
                                .filter(|r| *r <= 3)
                                .unwrap_or(0);
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(TreeError::Parse(format!("{e}"))),
        }
    }
    if raws.is_empty() {
        return Err(TreeError::Parse("the hierarchy has no node".into()));
    }

    // The root node spans the current display, so dumps normalise correctly in any orientation
    // without a separate size round trip. Fall back to the largest extents when the root reports a
    // degenerate frame.
    let (mut width, mut height) = raws[0].bounds.map_or((0, 0), |b| (b.2, b.3));
    if width <= 0 || height <= 0 {
        for b in raws.iter().filter_map(|r| r.bounds) {
            width = width.max(b.2);
            height = height.max(b.3);
        }
    }
    if width <= 0 || height <= 0 || width > i64::from(u16::MAX) || height > i64::from(u16::MAX) {
        return Err(TreeError::NoUsableBounds);
    }
    let (w, h) = (width as f64, height as f64);

    let mut nodes = Vec::new();
    for r in raws {
        let Some((bx1, by1, bx2, by2)) = r.bounds else {
            continue;
        };
        // Clip to the display so partially scrolled-out nodes never break the 0..1 contract;
        // fully off-screen nodes are dropped.
        let (x1, y1, x2, y2) = (bx1.max(0), by1.max(0), bx2.min(width), by2.min(height));
        if x2 <= x1 || y2 <= y1 {
            continue;
        }
        // A password field's text is never returned, whatever the dump holds.
        let label = if r.password {
            String::new()
        } else if !r.text.is_empty() {
            r.text.clone()
        } else {
            r.desc.clone()
        };
        let interactive = r.clickable || r.long_clickable || r.checkable || r.scrollable;
        // An id keeps a node: whoever named it can select it. Without this a node that is neither
        // clickable nor labelled was dropped even when the app named it.
        if !interactive
            && label.is_empty()
            && (r.id.is_empty() || DECOR_IDS.contains(&r.id.as_str()))
        {
            continue;
        }
        // The far edge is rounded down from the rounded near one, so x + width never passes 1:
        // a node flush with the bottom edge (2337/2400) rounded to 1.0001 when both were rounded.
        let fx = round4(x1 as f64 / w);
        let fy = round4(y1 as f64 / h);
        let mut fw = floor4(x2 as f64 / w - fx);
        let mut fh = floor4(y2 as f64 / h - fy);
        while fx + fw > 1.0 {
            fw = fw.next_down();
        }
        while fy + fh > 1.0 {
            fh = fh.next_down();
        }
        nodes.push(Node {
            index: nodes.len() as u32,
            role: role_of(&r.class),
            label,
            identifier: (!r.id.is_empty()).then_some(r.id),
            placeholder: (!r.hint.is_empty() && !r.password).then_some(r.hint),
            frame: NodeFrame {
                x: fx,
                y: fy,
                width: fw,
                height: fh,
            },
            px: NodePx {
                x1: x1 as i32,
                y1: y1 as i32,
                x2: x2 as i32,
                y2: y2 as i32,
            },
            enabled: !r.disabled,
            checked: r.checked,
            focused: r.focused,
            scrollable: r.scrollable,
            clickable: r.clickable,
            package: r.package,
            class: r.class,
        });
    }

    Ok(UiTree {
        display: DisplayInfo {
            width: width as u16,
            height: height as u16,
            rotation: Rotation::new(rotation).unwrap_or_default(),
            dpi,
        },
        nodes,
        source: origin,
    })
}
