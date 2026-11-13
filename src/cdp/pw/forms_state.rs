//! Form controls as page scripts see them: the live state (`Element::live`, dom.rs) apart from what the markup says.
//!
//! `input.value = x` changes the value, not the `value` attribute; `defaultValue` is the attribute. A checkbox's `checked`,
//! an option's `selected` and a textarea's value follow the same split until something writes them (the "dirty" flags of the
//! HTML spec), after which `setAttribute` no longer moves them; `form.reset()` puts every control back. Radio buttons of one
//! group exclude each other, a single `<select>` has exactly one selected option (or none, when it was set so), and the
//! value of an input is sanitized for its type (`number`, `range`, `date`, ...).

use super::eval::*;
use super::host::*;
use super::value::*;

/// Every element below `root` (not `root` itself), document order.
fn below(d: &crate::dom::Document, root: usize) -> Vec<usize> {
    let mut out = Vec::new();
    d.walk_children(root, &mut |i, _| out.push(i));
    out
}

/// The topmost ancestor of `i` (the tree it is in, attached or not).
fn tree_root(d: &crate::dom::Document, i: usize) -> usize {
    let mut cur = i;
    while let Some(p) = d.elements.get(cur).and_then(|e| e.node.parent) {
        cur = p;
    }
    cur
}

fn input_ty(d: &crate::dom::Document, i: usize) -> String {
    d.elements
        .get(i)
        .and_then(|e| e.content_attr("type"))
        .unwrap_or("text")
        .to_ascii_lowercase()
}

/// The other radio buttons of `i`'s group: same name, same form owner, same tree.
pub(super) fn radio_peers(d: &crate::dom::Document, i: usize) -> Vec<usize> {
    let Some(name) = d
        .elements
        .get(i)
        .and_then(|e| e.content_attr("name"))
        .filter(|n| !n.is_empty())
        .map(str::to_string)
    else {
        return Vec::new();
    };
    let owner = crate::cdp::input::owner_form(d, i);
    let root = tree_root(d, i);
    let mut all = below(d, root);
    all.push(root);
    all.into_iter()
        .filter(|&r| {
            r != i
                && d.elements.get(r).is_some_and(|e| {
                    e.tag_name.eq_ignore_ascii_case("input")
                        && e.content_attr("name") == Some(name.as_str())
                })
                && input_ty(d, r) == "radio"
                && crate::cdp::input::owner_form(d, r) == owner
        })
        .collect()
}

fn is_date(y: i64, m: i64, day: i64) -> bool {
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let dim = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + i64::from(leap),
        _ => return false,
    };
    y >= 1 && (1..=dim).contains(&day)
}

/// Days since 1970-01-01 of a valid civil date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_date(s: &str) -> Option<(i64, i64, i64)> {
    let mut it = s.split('-');
    let (y, m, d) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some()
        || y.len() < 4
        || m.len() != 2
        || d.len() != 2
        || !(y
            .bytes()
            .chain(m.bytes())
            .chain(d.bytes())
            .all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let (y, m, d) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    is_date(y, m, d).then_some((y, m, d))
}

fn parse_month(s: &str) -> Option<(i64, i64)> {
    let (y, m) = s.split_once('-')?;
    if y.len() < 4 || m.len() != 2 || !y.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (y, m): (i64, i64) = (y.parse().ok()?, m.parse().ok()?);
    ((1..=12).contains(&m) && y >= 1).then_some((y, m))
}

fn parse_time(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: &[u8]| r.iter().all(u8::is_ascii_digit);
    if b.len() < 5 || b[2] != b':' || !digits(&b[..2]) || !digits(&b[3..5]) {
        return false;
    }
    let (h, m): (u32, u32) = (s[..2].parse().unwrap_or(99), s[3..5].parse().unwrap_or(99));
    if h > 23 || m > 59 {
        return false;
    }
    match &s[5..] {
        "" => true,
        rest => {
            let r = rest.as_bytes();
            r.len() >= 3
                && r[0] == b':'
                && digits(&r[1..3])
                && r[1..3]
                    .iter()
                    .fold(0u32, |a, c| a * 10 + u32::from(c - b'0'))
                    <= 59
        }
    }
}

/// A valid floating-point number string (what `type=number` accepts), as `f64`.
fn parse_float(s: &str) -> Option<f64> {
    let t = s.trim_matches(|c: char| c.is_ascii_whitespace());
    if t != s
        || s.is_empty()
        || s.starts_with('+')
        || s.ends_with('.')
        || s.starts_with('.') && s.len() == 1
    {
        return None;
    }
    if s.bytes()
        .any(|b| !(b.is_ascii_digit() || matches!(b, b'-' | b'.' | b'e' | b'E' | b'+')))
    {
        return None;
    }
    s.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// The value sanitization algorithm of an `<input>` of type `ty`.
pub(super) fn sanitize_value(ty: &str, attrs: &dyn Fn(&str) -> Option<String>, s: &str) -> String {
    match ty {
        "text" | "search" | "tel" | "password" => {
            s.chars().filter(|c| !matches!(c, '\n' | '\r')).collect()
        }
        "email" | "url" => s
            .chars()
            .filter(|c| !matches!(c, '\n' | '\r'))
            .collect::<String>()
            .trim_matches(|c: char| c.is_ascii_whitespace())
            .to_string(),
        "number" => {
            if parse_float(s).is_some() {
                s.to_string()
            } else {
                String::new()
            }
        }
        "range" => {
            let num = |n: &str| attrs(n).as_deref().and_then(parse_float);
            let min = num("min").unwrap_or(0.0);
            let max = num("max").unwrap_or(100.0).max(min);
            let step = match attrs("step") {
                Some(st) if st.trim().eq_ignore_ascii_case("any") => None,
                Some(st) => Some(parse_float(st.trim()).filter(|n| *n > 0.0).unwrap_or(1.0)),
                None => Some(1.0),
            };
            let mut v = parse_float(s).unwrap_or(min + (max - min) / 2.0);
            if let Some(st) = step {
                v = min + ((v - min) / st + 0.5).floor() * st;
                if v > max {
                    v = min + ((max - min) / st).floor() * st;
                }
            }
            num_to_string(v.clamp(min, max))
        }
        "color" => {
            let hex =
                s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit());
            if hex {
                s.to_ascii_lowercase()
            } else {
                "#000000".to_string()
            }
        }
        "date" => {
            if parse_date(s).is_some() {
                s.to_string()
            } else {
                String::new()
            }
        }
        "month" => {
            if parse_month(s).is_some() {
                s.to_string()
            } else {
                String::new()
            }
        }
        "time" => {
            if parse_time(s) {
                s.to_string()
            } else {
                String::new()
            }
        }
        "datetime-local" => {
            let ok = s
                .split_once(['T', ' '])
                .is_some_and(|(d, t)| parse_date(d).is_some() && parse_time(t));
            if ok {
                s.to_string()
            } else {
                String::new()
            }
        }
        _ => s.to_string(),
    }
}

impl Interp<'_> {
    /// The content attribute `name` (what `getAttribute` answers), apart from the live state of a control.
    pub(super) fn content_attr(&self, idx: usize, name: &str) -> Option<String> {
        self.with_doc(|d| {
            d.elements
                .get(idx)
                .and_then(|e| e.content_attr(name).map(ToString::to_string))
        })
        .flatten()
    }

    /// The `<select>` an `<option>` belongs to (through an `<optgroup>`).
    fn option_select(&self, opt: usize) -> Option<usize> {
        self.with_doc(|d| {
            let mut cur = d.elements.get(opt).and_then(|e| e.node.parent);
            while let Some(p) = cur {
                let el = d.elements.get(p)?;
                if el.tag_name.eq_ignore_ascii_case("select") {
                    return Some(p);
                }
                if !el.tag_name.eq_ignore_ascii_case("optgroup") {
                    return None;
                }
                cur = el.node.parent;
            }
            None
        })
        .flatten()
    }

    /// `option.selected`: chosen in its single select (the last marked one wins, or the default first), marked in a multiple one.
    fn option_selected(&self, opt: usize) -> bool {
        match self.option_select(opt) {
            Some(sel) => self
                .with_doc(|d| {
                    let opts = crate::engine::select_options(d, sel);
                    crate::engine::selected_positions(d, sel)
                        .into_iter()
                        .any(|p| opts.get(p) == Some(&opt))
                })
                .unwrap_or(false),
            None => self.attr(opt, "selected").is_some(),
        }
    }

    /// `input.value`: the value as stored (live, else the attribute), sanitized for the type; a checkbox or radio without
    /// one answers `on`.
    pub(super) fn input_value(&self, i: usize) -> String {
        self.with_doc(|d| {
            let e = d.elements.get(i)?;
            let ty = input_ty(d, i);
            let attrs = |n: &str| e.content_attr(n).map(ToString::to_string);
            Some(match e.attr("value") {
                Some(raw) => sanitize_value(&ty, &attrs, raw),
                None if matches!(ty.as_str(), "checkbox" | "radio") => "on".to_string(),
                None => sanitize_value(&ty, &attrs, ""),
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Reads of the properties of a form control that the markup's attributes do not answer. `None`: not one of them.
    pub(super) fn form_get(&mut self, i: usize, tag: &str, key: &str) -> Option<V> {
        if !matches!(
            key,
            "selected"
                | "selectedOptions"
                | "selectedIndex"
                | "defaultChecked"
                | "defaultSelected"
                | "defaultValue"
                | "type"
                | "valueAsNumber"
                | "textLength"
        ) {
            return None;
        }
        Some(match (tag, key) {
            ("option", "selected") => V::Bool(self.option_selected(i)),
            ("option", "defaultSelected") => V::Bool(self.content_attr(i, "selected").is_some()),
            ("input", "defaultChecked") => V::Bool(self.content_attr(i, "checked").is_some()),
            ("input", "defaultValue") => V::str(&self.content_attr(i, "value").unwrap_or_default()),
            ("select", "selectedIndex") => V::Num(
                self.with_doc(|d| {
                    crate::engine::selected_positions(d, i)
                        .first()
                        .map_or(-1.0, |&p| p as f64)
                })
                .unwrap_or(-1.0),
            ),
            ("select", "selectedOptions") => {
                let picked: Vec<usize> = self
                    .with_doc(|d| {
                        let opts = crate::engine::select_options(d, i);
                        crate::engine::selected_positions(d, i)
                            .into_iter()
                            .filter_map(|p| opts.get(p).copied())
                            .collect()
                    })
                    .unwrap_or_default();
                V::array(
                    picked
                        .into_iter()
                        .map(|o| V::host(Host::Element(o)))
                        .collect(),
                )
            }
            ("select", "length") => V::Num(
                self.with_doc(|d| crate::engine::select_options(d, i).len())
                    .unwrap_or(0) as f64,
            ),
            ("form", "enctype") => {
                let e = self
                    .content_attr(i, "enctype")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                V::str(
                    if matches!(e.as_str(), "multipart/form-data" | "text/plain") {
                        &e
                    } else {
                        "application/x-www-form-urlencoded"
                    },
                )
            }
            ("form", "target") => V::str(&self.content_attr(i, "target").unwrap_or_default()),
            ("button", "type") => {
                let t = self
                    .content_attr(i, "type")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                V::str(if matches!(t.as_str(), "reset" | "button") {
                    &t
                } else {
                    "submit"
                })
            }
            ("textarea", "rows" | "cols") => {
                let dflt = if key == "rows" { 2.0 } else { 20.0 };
                let n = self
                    .content_attr(i, key)
                    .and_then(|a| a.trim().parse::<f64>().ok())
                    .filter(|n| *n > 0.0)
                    .unwrap_or(dflt);
                V::Num(n.trunc())
            }
            ("textarea", "wrap") => V::str(&self.content_attr(i, "wrap").unwrap_or_default()),
            ("select", "type") => V::str(if self.content_attr(i, "multiple").is_some() {
                "select-multiple"
            } else {
                "select-one"
            }),
            ("input", "type") => {
                let t = self
                    .content_attr(i, "type")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                const KNOWN: &[&str] = &[
                    "hidden",
                    "text",
                    "search",
                    "tel",
                    "url",
                    "email",
                    "password",
                    "date",
                    "month",
                    "week",
                    "time",
                    "datetime-local",
                    "number",
                    "range",
                    "color",
                    "checkbox",
                    "radio",
                    "file",
                    "submit",
                    "image",
                    "reset",
                    "button",
                ];
                V::str(if KNOWN.contains(&t.as_str()) {
                    &t
                } else {
                    "text"
                })
            }
            ("input", "valueAsNumber") => {
                let ty = self.with_doc(|d| input_ty(d, i)).unwrap_or_default();
                let v = self.input_value(i);
                V::Num(match ty.as_str() {
                    "number" | "range" => parse_float(&v).unwrap_or(f64::NAN),
                    "date" => parse_date(&v).map_or(f64::NAN, |(y, m, d)| {
                        days_from_civil(y, m, d) as f64 * 86_400_000.0
                    }),
                    "month" => {
                        parse_month(&v).map_or(f64::NAN, |(y, m)| ((y - 1970) * 12 + m - 1) as f64)
                    }
                    _ => f64::NAN,
                })
            }
            ("textarea", "textLength") => {
                let v = self.element_value(i);
                V::Num(v.encode_utf16().count() as f64)
            }
            _ => return None,
        })
    }

    /// Writes of the same properties. `true` when handled here.
    pub(super) fn form_set(&mut self, i: usize, tag: &str, key: &str, v: &V) -> R<bool> {
        if !matches!(
            key,
            "value"
                | "checked"
                | "selected"
                | "selectedIndex"
                | "defaultValue"
                | "defaultChecked"
                | "defaultSelected"
                | "valueAsNumber"
        ) {
            return Ok(false);
        }
        match (tag, key) {
            ("input" | "textarea", "value") => {
                let ty = self.with_doc(|d| input_ty(d, i)).unwrap_or_default();
                // checkboxes, radios, hidden fields and buttons keep their value in the attribute
                if tag == "input"
                    && matches!(
                        ty.as_str(),
                        "checkbox" | "radio" | "hidden" | "submit" | "reset" | "button" | "image"
                    )
                {
                    let s = if matches!(v, V::Null) {
                        String::new()
                    } else {
                        self.to_str(v)?
                    };
                    self.set_attr(i, "value", Some(s));
                    return Ok(true);
                }
                if tag == "input" && ty == "file" {
                    return Ok(true);
                }
                let s = if matches!(v, V::Null) {
                    String::new()
                } else {
                    self.to_str(v)?
                };
                let s = if tag == "textarea" {
                    s.replace("\r\n", "\n").replace('\r', "\n")
                } else {
                    s
                };
                self.mutate(|d| {
                    if let Some(e) = d.elements.get_mut(i) {
                        e.set_control_value(&s);
                    }
                });
                Ok(true)
            }
            ("select", "length") => {
                let n = self.to_num(v)?.max(0.0) as usize;
                let opts = self
                    .with_doc(|d| crate::engine::select_options(d, i))
                    .unwrap_or_default();
                if n < opts.len() {
                    for &o in &opts[n..] {
                        let node = self.elem(o);
                        self.dom_remove_self(&node);
                    }
                } else {
                    for _ in opts.len()..n.min(100_000) {
                        let o = self.create_element_node("option");
                        self.dom_insert(i, &o, None)?;
                    }
                }
                Ok(true)
            }
            ("input", "valueAsNumber") => {
                let n = self.to_num(v)?;
                let ty = self.with_doc(|d| input_ty(d, i)).unwrap_or_default();
                let s = match ty.as_str() {
                    "number" | "range" if n.is_finite() => num_to_string(n),
                    "date" if n.is_finite() => {
                        let days = (n / 86_400_000.0).floor() as i64;
                        let z = days + 719_468;
                        let era = z.div_euclid(146_097);
                        let doe = z - era * 146_097;
                        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
                        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
                        let mp = (5 * doy + 2) / 153;
                        let d = doy - (153 * mp + 2) / 5 + 1;
                        let m = if mp < 10 { mp + 3 } else { mp - 9 };
                        let y = yoe + era * 400 + i64::from(m <= 2);
                        format!("{y:04}-{m:02}-{d:02}")
                    }
                    _ => String::new(),
                };
                self.mutate(|d| {
                    if let Some(e) = d.elements.get_mut(i) {
                        e.set_control_value(&s);
                    }
                });
                Ok(true)
            }
            ("input", "defaultValue") => {
                let s = if v.is_nullish() {
                    String::new()
                } else {
                    self.to_str(v)?
                };
                self.set_attr(i, "value", Some(s));
                Ok(true)
            }
            ("textarea", "defaultValue") => {
                let s = self.to_str(v)?;
                self.mutate(|d| d.set_text_content(i, &s));
                Ok(true)
            }
            ("input", "defaultChecked") | ("option", "defaultSelected") => {
                let name = if key == "defaultChecked" {
                    "checked"
                } else {
                    "selected"
                };
                self.set_attr(
                    i,
                    name,
                    if v.truthy() {
                        Some(String::new())
                    } else {
                        None
                    },
                );
                Ok(true)
            }
            ("input", "checked") => {
                let on = v.truthy();
                self.mutate(|d| {
                    let radio = input_ty(d, i) == "radio";
                    let peers = if radio && on {
                        radio_peers(d, i)
                    } else {
                        Vec::new()
                    };
                    for p in peers {
                        if let Some(e) = d.elements.get_mut(p) {
                            e.set_control_checked(false);
                        }
                    }
                    if let Some(e) = d.elements.get_mut(i) {
                        e.set_control_checked(on);
                    }
                });
                Ok(true)
            }
            ("option", "selected") => {
                let on = v.truthy();
                let sel = self.option_select(i);
                self.mutate(|d| {
                    if let Some(s) = sel {
                        let multiple = d
                            .elements
                            .get(s)
                            .is_some_and(|e| e.attr("multiple").is_some());
                        if on {
                            if !multiple {
                                for o in crate::engine::select_options(d, s) {
                                    if o != i {
                                        if let Some(e) = d.elements.get_mut(o) {
                                            e.set_control_selected(false);
                                        }
                                    }
                                }
                            }
                            if let Some(e) = d.elements.get_mut(s) {
                                if let Some(l) = e.live.as_mut() {
                                    l.no_default = false;
                                }
                            }
                        }
                    }
                    if let Some(e) = d.elements.get_mut(i) {
                        e.set_control_selected(on);
                    }
                });
                Ok(true)
            }
            ("select", "selectedIndex" | "value") => {
                let target = if key == "selectedIndex" {
                    let n = self.to_num(v)?;
                    if n.is_nan() || n < 0.0 {
                        None
                    } else {
                        Some(n as usize)
                    }
                } else if matches!(v, V::Undef) {
                    // `select.value = undefined` is the string "undefined": an option with that value, normally none
                    let opts = self
                        .with_doc(|d| crate::engine::select_options(d, i))
                        .unwrap_or_default();
                    opts.iter()
                        .position(|&o| self.element_value(o) == "undefined")
                } else {
                    let s = if matches!(v, V::Null) {
                        String::new()
                    } else {
                        self.to_str(v)?
                    };
                    let opts = self
                        .with_doc(|d| crate::engine::select_options(d, i))
                        .unwrap_or_default();
                    opts.iter().position(|&o| self.element_value(o) == s)
                };
                self.mutate(|d| {
                    let opts = crate::engine::select_options(d, i);
                    let pick = target.filter(|&t| t < opts.len());
                    for (k, o) in opts.into_iter().enumerate() {
                        if let Some(e) = d.elements.get_mut(o) {
                            e.set_control_selected(Some(k) == pick);
                        }
                    }
                    if let Some(e) = d.elements.get_mut(i) {
                        e.live.get_or_insert_with(Default::default).no_default = pick.is_none();
                    }
                });
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// The default action of `form.reset()`: every control goes back to what the markup says.
    pub(super) fn form_reset(&mut self, form: usize) {
        self.mutate(|d| {
            for c in below(d, form) {
                if let Some(e) = d.elements.get_mut(c) {
                    e.clear_live();
                }
            }
        });
    }

    /// Before a click is dispatched on a checkbox or radio its state changes (the listeners see the new one); the returned
    /// undo puts it back if a listener cancels the click. `None`: not a checkable control, or nothing changes.
    pub(super) fn toggle_before_click(&mut self, i: usize) -> Option<Vec<(usize, bool)>> {
        let plan = self
            .with_doc(|d| {
                let e = d.elements.get(i)?;
                if !e.tag_name.eq_ignore_ascii_case("input") || e.attr("disabled").is_some() {
                    return None;
                }
                let ty = input_ty(d, i);
                let was = e.attr("checked").is_some();
                match ty.as_str() {
                    "checkbox" => Some((false, was, Vec::new())),
                    "radio" if !was => {
                        let peers = radio_peers(d, i)
                            .into_iter()
                            .map(|p| {
                                (
                                    p,
                                    d.elements
                                        .get(p)
                                        .is_some_and(|x| x.attr("checked").is_some()),
                                )
                            })
                            .collect();
                        Some((true, was, peers))
                    }
                    _ => None,
                }
            })
            .flatten()?;
        let (radio, was, peers) = plan;
        self.mutate(|d| {
            for (p, _) in &peers {
                if let Some(e) = d.elements.get_mut(*p) {
                    e.set_control_checked(false);
                }
            }
            if let Some(e) = d.elements.get_mut(i) {
                e.set_control_checked(radio || !was);
            }
        });
        let mut undo = vec![(i, was)];
        undo.extend(peers);
        Some(undo)
    }

    /// A cancelled click: the states `toggle_before_click` saved.
    pub(super) fn undo_toggle(&mut self, undo: &[(usize, bool)]) {
        self.mutate(|d| {
            for &(i, was) in undo {
                if let Some(e) = d.elements.get_mut(i) {
                    e.set_control_checked(was);
                }
            }
        });
    }
}
