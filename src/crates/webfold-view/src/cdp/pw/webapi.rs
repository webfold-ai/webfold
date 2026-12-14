//! Web platform objects beyond the DOM: storage, history, `location` writes, `URL`, `URLSearchParams` and `Date`.

use super::eval::*;
use super::host::arg;
use super::value::*;
use std::rc::Rc;

const STORAGE_METHODS: &[&str] = &["getItem", "setItem", "removeItem", "clear", "key"];
const HISTORY_METHODS: &[&str] = &["pushState", "replaceState", "back", "forward", "go"];

// ───────────────────────────── civil time ─────────────────────────────

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Broken-down UTC time of `ms`: (year, month 0-11, day, hour, minute, second, millisecond, weekday 0=Sunday).
fn civil(ms: f64) -> (i64, i64, i64, i64, i64, i64, i64, i64) {
    let t = ms.floor() as i64;
    let days = t.div_euclid(86_400_000);
    let rem = t.rem_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    (
        y,
        m - 1,
        d,
        rem / 3_600_000,
        rem / 60_000 % 60,
        rem / 1000 % 60,
        rem % 1000,
        (days + 4).rem_euclid(7),
    )
}

fn make_time(y: f64, mo: f64, d: f64, h: f64, mi: f64, s: f64, ms: f64) -> f64 {
    let ym = y + (mo / 12.0).floor();
    let mn = mo.rem_euclid(12.0);
    let days = days_from_civil(ym as i64, mn as i64 + 1, 1) as f64 + d - 1.0;
    days * 86_400_000.0 + h * 3_600_000.0 + mi * 60_000.0 + s * 1000.0 + ms
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Parse the forms `Date.parse` meets in practice: ISO 8601 and `YYYY-MM-DD HH:MM:SS`.
fn parse_date(s: &str) -> f64 {
    let s = s.trim();
    let (date, time) = match s.find(['T', ' ']) {
        Some(p) => (&s[..p], &s[p + 1..]),
        None => (s, ""),
    };
    let dp: Vec<&str> = date.split('-').collect();
    let num = |x: Option<&&str>| x.and_then(|v| v.parse::<f64>().ok());
    let (Some(y), mo, d) = (
        num(dp.first()),
        num(dp.get(1)).unwrap_or(1.0),
        num(dp.get(2)).unwrap_or(1.0),
    ) else {
        return f64::NAN;
    };
    let mut offset = 0.0;
    let mut clock = time.trim_end_matches('Z').to_string();
    if let Some(p) = clock.rfind(['+', '-']) {
        let tz = clock[p..].to_string();
        let sign = if tz.starts_with('-') { -1.0 } else { 1.0 };
        let digits: String = tz[1..].chars().filter(char::is_ascii_digit).collect();
        if digits.len() >= 4 {
            let hh: f64 = digits[..2].parse().unwrap_or(0.0);
            let mm: f64 = digits[2..4].parse().unwrap_or(0.0);
            offset = sign * (hh * 60.0 + mm) * 60_000.0;
        }
        clock.truncate(p);
    }
    let tp: Vec<&str> = clock.split(':').collect();
    let h = num(tp.first()).unwrap_or(0.0);
    let mi = num(tp.get(1)).unwrap_or(0.0);
    let sec_part = tp.get(2).copied().unwrap_or("0");
    let sec: f64 = sec_part.parse().unwrap_or(0.0);
    make_time(
        y,
        mo - 1.0,
        d,
        h,
        mi,
        sec.floor(),
        ((sec - sec.floor()) * 1000.0).round(),
    ) - offset
}

fn iso_string(ms: f64) -> String {
    let (y, mo, d, h, mi, s, milli, _) = civil(ms);
    format!(
        "{y:04}-{:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{milli:03}Z",
        mo + 1
    )
}

impl Interp<'_> {
    // ───────────────────────────── Date ─────────────────────────────

    fn date_ms(this: &V) -> f64 {
        match this.own("%date") {
            Some(V::Num(n)) => n,
            _ => f64::NAN,
        }
    }

    pub(super) fn date_object(ms: f64) -> V {
        let d = V::object(vec![("%date", V::Num(ms))]);
        d
    }

    pub(super) fn construct_date(&mut self, args: &[V]) -> R {
        let ms = match args {
            [] => {
                self.w().clock_reads += 1;
                self.wall_ms().floor()
            }
            [one] => match one {
                V::Str(s) => parse_date(s),
                v if v.own("%date").is_some() => Self::date_ms(v),
                v => self.to_num(v)?,
            },
            many => {
                let mut n = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
                for (i, a) in many.iter().take(7).enumerate() {
                    n[i] = self.to_num(a)?;
                }
                let y = if (0.0..100.0).contains(&n[0]) {
                    1900.0 + n[0]
                } else {
                    n[0]
                };
                make_time(y, n[1], n[2], n[3], n[4], n[5], n[6])
            }
        };
        Ok(Self::date_object(ms))
    }

    /// `Date(...)` called without `new`: the current time as a string.
    pub(super) fn date_string_now(&mut self) -> V {
        self.w().clock_reads += 1;
        let ms = self.wall_ms().floor();
        V::str(&Self::date_to_string(ms))
    }

    pub(super) fn date_to_string(ms: f64) -> String {
        if ms.is_nan() {
            return "Invalid Date".into();
        }
        let (y, mo, d, h, mi, s, _, wd) = civil(ms);
        format!(
            "{} {} {d:02} {y:04} {h:02}:{mi:02}:{s:02} GMT+0000 (Coordinated Universal Time)",
            DAYS[wd as usize], MONTHS[mo as usize]
        )
    }

    pub(super) fn date_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let ms = Self::date_ms(this);
        let parts = if ms.is_nan() {
            (0, 0, 0, 0, 0, 0, 0, 0)
        } else {
            civil(ms)
        };
        let n = |v: i64| {
            if ms.is_nan() {
                V::Num(f64::NAN)
            } else {
                V::Num(v as f64)
            }
        };
        Ok(Some(match name {
            "getTime" | "valueOf" => V::Num(ms),
            "getFullYear" | "getUTCFullYear" => n(parts.0),
            "getMonth" | "getUTCMonth" => n(parts.1),
            "getDate" | "getUTCDate" => n(parts.2),
            "getHours" | "getUTCHours" => n(parts.3),
            "getMinutes" | "getUTCMinutes" => n(parts.4),
            "getSeconds" | "getUTCSeconds" => n(parts.5),
            "getMilliseconds" | "getUTCMilliseconds" => n(parts.6),
            "getDay" | "getUTCDay" => n(parts.7),
            "getTimezoneOffset" => V::Num(0.0),
            "toISOString" | "toJSON" => {
                if ms.is_nan() {
                    if name == "toJSON" {
                        V::Null
                    } else {
                        return throw(self, "RangeError", "Invalid time value").map(Some);
                    }
                } else {
                    V::str(&iso_string(ms))
                }
            }
            "toString" | "toUTCString" | "toGMTString" => V::str(&Self::date_to_string(ms)),
            "toDateString" => {
                let s = Self::date_to_string(ms);
                V::str(s.get(..15).unwrap_or(&s))
            }
            "toTimeString" => {
                let s = Self::date_to_string(ms);
                V::str(s.get(16..).unwrap_or(&s))
            }
            "toLocaleDateString" => V::str(&format!("{}/{}/{}", parts.1 + 1, parts.2, parts.0)),
            "toLocaleTimeString" => {
                let h12 = if parts.3 % 12 == 0 { 12 } else { parts.3 % 12 };
                V::str(&format!(
                    "{h12}:{:02}:{:02} {}",
                    parts.4,
                    parts.5,
                    if parts.3 < 12 { "AM" } else { "PM" }
                ))
            }
            "toLocaleString" => {
                let h12 = if parts.3 % 12 == 0 { 12 } else { parts.3 % 12 };
                V::str(&format!(
                    "{}/{}/{}, {h12}:{:02}:{:02} {}",
                    parts.1 + 1,
                    parts.2,
                    parts.0,
                    parts.4,
                    parts.5,
                    if parts.3 < 12 { "AM" } else { "PM" }
                ))
            }
            "setTime" => {
                let v = self.to_num(&arg(args, 0))?;
                this.set_own("%date", V::Num(v));
                V::Num(v)
            }
            "setFullYear" | "setMonth" | "setDate" | "setHours" | "setMinutes" | "setSeconds"
            | "setMilliseconds" | "setUTCFullYear" | "setUTCMonth" | "setUTCDate"
            | "setUTCHours" | "setUTCMinutes" | "setUTCSeconds" | "setUTCMilliseconds" => {
                let v = self.to_num(&arg(args, 0))?;
                let mut f = [
                    parts.0 as f64,
                    parts.1 as f64,
                    parts.2 as f64,
                    parts.3 as f64,
                    parts.4 as f64,
                    parts.5 as f64,
                    parts.6 as f64,
                ];
                let slot = match name.trim_start_matches("setUTC").trim_start_matches("set") {
                    "FullYear" => 0,
                    "Month" => 1,
                    "Date" => 2,
                    "Hours" => 3,
                    "Minutes" => 4,
                    "Seconds" => 5,
                    _ => 6,
                };
                f[slot] = v;
                let t = make_time(f[0], f[1], f[2], f[3], f[4], f[5], f[6]);
                this.set_own("%date", V::Num(t));
                V::Num(t)
            }
            _ => return Ok(None),
        }))
    }

    pub(super) fn date_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "parse" => {
                let s = self.to_str(&arg(args, 0))?;
                V::Num(parse_date(&s))
            }
            "UTC" => {
                let mut n = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
                for (i, a) in args.iter().take(7).enumerate() {
                    n[i] = self.to_num(a)?;
                }
                V::Num(make_time(n[0], n[1], n[2], n[3], n[4], n[5], n[6]))
            }
            _ => return Ok(None),
        }))
    }

    // ───────────────────────────── URLSearchParams ─────────────────────────────

    fn usp_pairs(this: &V) -> Vec<(String, String)> {
        this.own("%usp")
            .and_then(|a| a.array_items())
            .unwrap_or_default()
            .iter()
            .filter_map(|p| {
                let it = p.array_items()?;
                let s = |v: Option<&V>| match v {
                    Some(V::Str(s)) => s.to_string(),
                    _ => String::new(),
                };
                Some((s(it.first()), s(it.get(1))))
            })
            .collect()
    }

    fn usp_store(this: &V, pairs: &[(String, String)]) {
        this.set_own(
            "%usp",
            V::array(
                pairs
                    .iter()
                    .map(|(k, v)| V::array(vec![V::str(k), V::str(v)]))
                    .collect(),
            ),
        );
    }

    pub(super) fn construct_usp(&mut self, init: &V) -> R {
        let obj = V::object(vec![]);
        let mut pairs: Vec<(String, String)> = Vec::new();
        match init {
            V::Str(s) => {
                let q = s.strip_prefix('?').unwrap_or(s);
                pairs = url::form_urlencoded::parse(q.as_bytes())
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect();
            }
            V::Obj(_) if init.own("%usp").is_some() => pairs = Self::usp_pairs(init),
            V::Obj(_) if init.is_array() => {
                for p in self.iterate(init)? {
                    let kv = self.iterate(&p)?;
                    pairs.push((self.to_str(&arg(&kv, 0))?, self.to_str(&arg(&kv, 1))?));
                }
            }
            V::Obj(_) => {
                for (k, v) in self.own_entries(init) {
                    pairs.push((k, self.to_str(&v)?));
                }
            }
            _ => {}
        }
        Self::usp_store(&obj, &pairs);
        Ok(obj)
    }

    pub(super) fn usp_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let mut pairs = Self::usp_pairs(this);
        let a0 = if args.is_empty() {
            String::new()
        } else {
            self.to_str(&args[0])?
        };
        Ok(Some(match name {
            "get" => pairs
                .iter()
                .find(|(k, _)| *k == a0)
                .map_or(V::Null, |(_, v)| V::str(v)),
            "getAll" => V::array(
                pairs
                    .iter()
                    .filter(|(k, _)| *k == a0)
                    .map(|(_, v)| V::str(v))
                    .collect(),
            ),
            "has" => V::Bool(pairs.iter().any(|(k, _)| *k == a0)),
            "append" => {
                pairs.push((a0, self.to_str(&arg(args, 1))?));
                Self::usp_store(this, &pairs);
                V::Undef
            }
            "set" => {
                let v = self.to_str(&arg(args, 1))?;
                if let Some(pos) = pairs.iter().position(|(k, _)| *k == a0) {
                    pairs[pos].1 = v;
                    let mut seen = false;
                    pairs.retain(|(k, _)| {
                        if *k == a0 {
                            let keep = !seen;
                            seen = true;
                            keep
                        } else {
                            true
                        }
                    });
                } else {
                    pairs.push((a0, v));
                }
                Self::usp_store(this, &pairs);
                V::Undef
            }
            "delete" => {
                pairs.retain(|(k, _)| *k != a0);
                Self::usp_store(this, &pairs);
                V::Undef
            }
            "sort" => {
                pairs.sort_by(|a, b| a.0.cmp(&b.0));
                Self::usp_store(this, &pairs);
                V::Undef
            }
            "toString" => {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                for (k, v) in &pairs {
                    ser.append_pair(k, v);
                }
                V::str(&ser.finish())
            }
            "keys" => V::array(pairs.iter().map(|(k, _)| V::str(k)).collect()),
            "values" => V::array(pairs.iter().map(|(_, v)| V::str(v)).collect()),
            "entries" => V::array(
                pairs
                    .iter()
                    .map(|(k, v)| V::array(vec![V::str(k), V::str(v)]))
                    .collect(),
            ),
            "forEach" => {
                for (k, v) in pairs {
                    self.call(
                        &arg(args, 0),
                        V::Undef,
                        vec![V::str(&v), V::str(&k), this.clone()],
                    )?;
                }
                V::Undef
            }
            _ => return Ok(None),
        }))
    }

    // ───────────────────────────── URL ─────────────────────────────

    fn url_object(&mut self, u: &url::Url) -> R {
        let search = u.query().map_or(String::new(), |q| format!("?{q}"));
        let hash = u.fragment().map_or(String::new(), |f| format!("#{f}"));
        let port = u.port().map_or(String::new(), |p| p.to_string());
        let host = match u.port() {
            Some(p) => format!("{}:{p}", u.host_str().unwrap_or("")),
            None => u.host_str().unwrap_or("").to_string(),
        };
        let params = self.construct_usp(&V::str(&search))?;
        Ok(V::object(vec![
            ("href", V::str(u.as_str())),
            ("origin", V::str(&u.origin().ascii_serialization())),
            ("protocol", V::str(&format!("{}:", u.scheme()))),
            ("username", V::str(u.username())),
            ("password", V::str(u.password().unwrap_or(""))),
            ("host", V::str(&host)),
            ("hostname", V::str(u.host_str().unwrap_or(""))),
            ("port", V::str(&port)),
            ("pathname", V::str(u.path())),
            ("search", V::str(if search == "?" { "" } else { &search })),
            ("hash", V::str(&hash)),
            ("searchParams", params),
            ("%url", V::Bool(true)),
        ]))
    }

    pub(super) fn construct_url(&mut self, args: &[V]) -> R {
        let raw = self.to_str(&arg(args, 0))?;
        let parsed = match args.get(1).filter(|b| !b.is_nullish()) {
            Some(base) => {
                let b = self.to_str(base)?;
                url::Url::parse(&b).and_then(|b| b.join(&raw))
            }
            None => url::Url::parse(&raw),
        };
        match parsed {
            Ok(u) => self.url_object(&u),
            Err(_) => throw(
                self,
                "TypeError",
                &format!("Failed to construct 'URL': Invalid URL"),
            ),
        }
    }

    pub(super) fn url_method(&mut self, this: &V, name: &str) -> R<Option<V>> {
        Ok(match name {
            "toString" | "toJSON" => Some(this.own("href").unwrap_or(V::Undef)),
            _ => None,
        })
    }

    // ───────────────────────────── storage ─────────────────────────────

    pub(super) fn storage_get(&mut self, local: bool, this: &V, key: &str) -> R {
        let page = self.env.page;
        if key == "length" {
            return Ok(V::Num(self.engine.storage_items(page, local).len() as f64));
        }
        if STORAGE_METHODS.contains(&key) {
            return Ok(V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))));
        }
        Ok(self
            .engine
            .storage_items(page, local)
            .into_iter()
            .find(|(k, _)| k == key)
            .map_or(V::Undef, |(_, v)| V::str(&v)))
    }

    /// Change one key (`None` removes it; an empty key with `None` clears the area) and raise `storage` in the origin's other pages.
    fn storage_change(&mut self, local: bool, key: &str, value: Option<&str>) {
        let page = self.env.page;
        let old = self
            .engine
            .storage_items(page, local)
            .into_iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v);
        self.engine.storage_set(page, local, key, value);
        if !local || old.as_deref() == value && !key.is_empty() {
            return;
        }
        let origin = crate::syscall::url_to_origin(&self.env.url);
        let url = self.env.url.clone();
        let key = key.to_string();
        let new = value.map(str::to_string);
        for other in self.engine.pages_of_origin(&origin, page) {
            let (key, old, new, url) = (key.clone(), old.clone(), new.clone(), url.clone());
            self.with_page(other, move |it| {
                let opt = |s: Option<String>| s.map_or(V::Null, |s| V::str(&s));
                let k = if key.is_empty() {
                    V::Null
                } else {
                    V::str(&key)
                };
                let ev = it.make_event(
                    "storage",
                    false,
                    false,
                    vec![
                        ("key".into(), k),
                        ("oldValue".into(), opt(old)),
                        ("newValue".into(), opt(new)),
                        ("url".into(), V::str(&url)),
                    ],
                );
                if let Err(Ctl::Throw(e)) = it.dispatch_event_world(super::world::Tgt::Window, &ev)
                {
                    it.report_uncaught(&e);
                }
            });
        }
    }

    pub(super) fn storage_put(&mut self, local: bool, key: &str, v: V) -> R<()> {
        let s = self.to_str(&v)?;
        self.storage_change(local, key, Some(&s));
        Ok(())
    }

    pub(super) fn storage_method(&mut self, local: bool, name: &str, args: &[V]) -> R<Option<V>> {
        let page = self.env.page;
        Ok(Some(match name {
            "getItem" => {
                let k = self.to_str(&arg(args, 0))?;
                self.engine
                    .storage_items(page, local)
                    .into_iter()
                    .find(|(x, _)| *x == k)
                    .map_or(V::Null, |(_, v)| V::str(&v))
            }
            "setItem" => {
                let k = self.to_str(&arg(args, 0))?;
                let v = self.to_str(&arg(args, 1))?;
                self.storage_change(local, &k, Some(&v));
                V::Undef
            }
            "removeItem" => {
                let k = self.to_str(&arg(args, 0))?;
                if !k.is_empty() {
                    self.storage_change(local, &k, None);
                }
                V::Undef
            }
            "clear" => {
                self.storage_change(local, "", None);
                V::Undef
            }
            "key" => {
                let i = self.to_num(&arg(args, 0))? as usize;
                self.engine
                    .storage_items(page, local)
                    .get(i)
                    .map_or(V::Null, |(k, _)| V::str(k))
            }
            _ => return Ok(None),
        }))
    }

    // ───────────────────────────── history and location ─────────────────────────────

    pub(super) fn history_get(&mut self, this: &V, key: &str) -> R {
        Ok(match key {
            "length" => V::Num(self.engine.history_len(self.env.page) as f64),
            "state" => self
                .get_expando(&super::world::Tgt::Window, "%history_state")
                .unwrap_or(V::Null),
            "scrollRestoration" => self
                .get_expando(&super::world::Tgt::Window, "%scroll_restoration")
                .unwrap_or_else(|| V::str("auto")),
            k if HISTORY_METHODS.contains(&k) => {
                V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(k))))
            }
            _ => V::Undef,
        })
    }

    pub(super) fn history_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let page = self.env.page;
        Ok(Some(match name {
            "pushState" | "replaceState" => {
                let state = arg(args, 0);
                let url = match args.get(2).filter(|u| !u.is_nullish()) {
                    Some(u) => {
                        let raw = self.to_str(u)?;
                        crate::cdp::input::resolve_url(&self.env.url, &raw)
                    }
                    None => self.env.url.clone(),
                };
                let same_origin = crate::syscall::url_to_origin(&url)
                    == crate::syscall::url_to_origin(&self.env.url);
                if !same_origin {
                    return throw(self, "SecurityError", "A history state object with URL cannot be created in a document with a different origin.").map(Some);
                }
                if name == "pushState" {
                    self.engine.push_same_document_entry(page, &url);
                } else {
                    self.engine.replace_history_entry(page, &url);
                }
                self.engine.note(
                    page,
                    crate::engine::PageNote::WithinDocument(url.clone(), "historyApi"),
                );
                self.env.url = url;
                let (idx, _) = self.engine.history_position(page);
                self.set_expando(
                    super::world::Tgt::Window,
                    &format!("__hs:{idx}"),
                    state.clone(),
                );
                self.set_expando(super::world::Tgt::Window, "%history_state", state);
                V::Undef
            }
            "back" => {
                self.engine.request_history_navigation(page, -1);
                V::Undef
            }
            "forward" => {
                self.engine.request_history_navigation(page, 1);
                V::Undef
            }
            "go" => {
                let n = self.to_num(&arg(args, 0))? as i64;
                if n != 0 {
                    self.engine.request_history_navigation(page, n);
                }
                V::Undef
            }
            _ => return Ok(None),
        }))
    }

    /// `location.<key> = value` and the methods that navigate.
    pub(super) fn location_set(&mut self, key: &str, v: V) -> R<()> {
        let page = self.env.page;
        let s = self.to_str(&v)?;
        match key {
            "href" => {
                let url = crate::cdp::input::resolve_url(&self.env.url, &s);
                self.navigate_or_hash(&url, false)
            }
            "hash" => {
                let base = self.env.url.split('#').next().unwrap_or("").to_string();
                let frag = s.strip_prefix('#').unwrap_or(&s);
                let url = if frag.is_empty() {
                    base
                } else {
                    format!("{base}#{frag}")
                };
                self.navigate_or_hash(&url, false)
            }
            "search" | "pathname" => {
                let mut u = url::Url::parse(&self.env.url)
                    .map_err(|e| Ctl::Throw(self.make_error("Error", &e.to_string())))?;
                if key == "search" {
                    u.set_query(Some(s.strip_prefix('?').unwrap_or(&s)));
                } else {
                    u.set_path(&s);
                }
                self.engine.request_navigation(page, u.as_str(), false);
                Ok(())
            }
            other => Err(Ctl::Unsupported(format!("setting location.{other}"))),
        }
    }

    /// A change only to the fragment stays in the document (`hashchange`); anything else loads a new one.
    pub(super) fn navigate_or_hash(&mut self, url: &str, replace: bool) -> R<()> {
        let page = self.env.page;
        let old = self.env.url.clone();
        let strip = |u: &str| u.split('#').next().unwrap_or("").to_string();
        if strip(&old) == strip(url) && url.contains('#')
            || (strip(&old) == strip(url) && !url.contains('#') && old.contains('#'))
        {
            if replace {
                self.engine.replace_history_entry(page, url);
            } else {
                self.engine.push_same_document_entry(page, url);
            }
            self.env.url = url.to_string();
            self.engine.note(
                page,
                crate::engine::PageNote::WithinDocument(url.to_string(), "fragment"),
            );
            let ev = self.make_event(
                "hashchange",
                false,
                false,
                vec![
                    ("oldURL".into(), V::str(&old)),
                    ("newURL".into(), V::str(url)),
                ],
            );
            self.dispatch_event_world(super::world::Tgt::Window, &ev)?;
            return Ok(());
        }
        if old == url {
            // assigning the current URL reloads the document
            self.engine.request_navigation(page, url, replace);
            return Ok(());
        }
        self.engine.request_navigation(page, url, replace);
        Ok(())
    }

    pub(super) fn location_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(match name {
            "assign" | "replace" => {
                let s = self.to_str(&arg(args, 0))?;
                let url = crate::cdp::input::resolve_url(&self.env.url, &s);
                self.navigate_or_hash(&url, name == "replace")?;
                Some(V::Undef)
            }
            "reload" => {
                let url = self.env.url.clone();
                let page = self.env.page;
                self.engine.request_navigation(page, &url, true);
                Some(V::Undef)
            }
            "toString" => Some(V::str(&self.env.url)),
            _ => None,
        })
    }
}
