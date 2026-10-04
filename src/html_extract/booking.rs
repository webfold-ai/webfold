//! A bounded public scheduling catalogue subset, without JavaScript execution.
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::collections::HashSet;
use std::fmt;

const MAX_SCRIPT: usize = 4 * 1024 * 1024;
const MAX_HTML: usize = 8 * 1024 * 1024;
const MAX_GROUPS: usize = 128;
const MAX_SERVICES: usize = 10_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Business {
    id: u64,
    owner_key: String,
    url: String,
    pretty_url: String,
    includes_admin_only: bool,
    is_expired: bool,
    business_context: String,
    appointment_type_context: serde_json::Value,
    hide_price: bool,
    hide_duration: bool,
    currency_abbreviation: String,
    #[serde(rename = "showBusinessName")]
    _show_business_name: bool,
    #[serde(rename = "showFullAppointmentDescriptions")]
    _show_full_appointment_descriptions: bool,
    appointment_types: Groups,
}

#[derive(Deserialize)]
struct Service {
    id: u64,
    name: String,
    description: String,
    duration: u32,
    price: String,
    category: String,
    active: bool,
    private: bool,
    #[serde(rename = "adminOnly", default)]
    admin_only: bool,
    #[serde(rename = "type")]
    kind: String,
}

// A map visitor keeps JSON category order rather than sorting object keys.
struct Groups(Vec<(String, Vec<Service>)>);

impl<'de> Deserialize<'de> for Groups {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Ordered;
        impl<'de> Visitor<'de> for Ordered {
            type Value = Groups;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("ordered public service groups")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Groups, M::Error> {
                let mut groups = Vec::new();
                let mut keys = HashSet::new();
                let mut total = 0usize;
                while let Some((key, services)) = map.next_entry::<String, Vec<Service>>()? {
                    total = total
                        .checked_add(services.len())
                        .ok_or_else(|| de::Error::custom("catalogue count overflow"))?;
                    if groups.len() >= MAX_GROUPS
                        || total > MAX_SERVICES
                        || !keys.insert(key.clone())
                    {
                        return Err(de::Error::custom("catalogue bounds or duplicate group"));
                    }
                    groups.push((key, services));
                }
                Ok(Groups(groups))
            }
        }
        deserializer.deserialize_map(Ordered)
    }
}

// The document URL is separate from the declared HTML base used for rendering.
pub(super) fn page_html(script: &str, page_url: &str) -> Option<String> {
    if script.len() > MAX_SCRIPT || !script.contains("BUSINESS") {
        return None;
    }
    let (owner, business) = declarations(script)?;
    if business.owner_key != owner
        || business.id == 0
        || business.includes_admin_only
        || business.is_expired
        || !business.business_context.is_empty()
        || !business
            .appointment_type_context
            .as_object()
            .is_some_and(|context| context.is_empty())
        || !schedule_matches(&business, page_url)
    {
        return None;
    }
    if business.currency_abbreviation.len() != 3
        || !business
            .currency_abbreviation
            .bytes()
            .all(|b| b.is_ascii_uppercase())
    {
        return None;
    }
    let mut output = Output(String::new());
    let mut ids = HashSet::new();
    for (category, services) in &business.appointment_types.0 {
        if category.len() > 512 {
            return None;
        }
        if !category.is_empty() && !services.is_empty() {
            output.push("<h2>")?;
            output.escaped(category)?;
            output.push("</h2>")?;
        }
        for service in services {
            if !service.active || service.private || service.admin_only || service.kind != "service"
            {
                return None;
            }
            if service.id == 0
                || !ids.insert(service.id)
                || service.category != *category
                || service.name.trim().is_empty()
                || service.name.len() > 512
                || service.description.len() > 64 * 1024
                || service.duration == 0
                || !decimal_price(&service.price)
            {
                return None;
            }
            output.push("<h3>")?;
            output.escaped(&service.name)?;
            output.push("</h3>")?;
            if !business.hide_duration {
                output.push("<p>Duration (minutes): ")?;
                output.escaped(&service.duration.to_string())?;
                output.push("</p>")?;
            }
            if !business.hide_price {
                output.push("<p>Price: ")?;
                output.escaped(&business.currency_abbreviation)?;
                output.push(" ")?;
                output.escaped(&service.price)?;
                output.push("</p>")?;
            }
            if !service.description.is_empty() {
                output.push("<p>")?;
                // Full declared descriptions are catalogue state, even when
                // the initial UI is collapsed. No UI parity is asserted.
                for (index, line) in service.description.split('\n').enumerate() {
                    if index != 0 {
                        output.push("<br>")?;
                    }
                    output.escaped(line)?;
                }
                output.push("</p>")?;
            }
        }
    }
    (!ids.is_empty()).then_some(output.0)
}

fn decimal_price(value: &str) -> bool {
    let Some((whole, fraction)) = value.split_once('.') else {
        return false;
    };
    !whole.is_empty()
        && value.len() <= 64
        && whole.bytes().all(|b| b.is_ascii_digit())
        && fraction.len() == 2
        && fraction.bytes().all(|b| b.is_ascii_digit())
}

struct Address<'a> {
    host: &'a str,
    path: &'a str,
    query: &'a str,
}

fn address(url: &str) -> Option<Address<'_>> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "http" | "https")
        || !url.is_ascii()
        || url.bytes().any(|b| b.is_ascii_whitespace() || b == b'\\')
        || rest.contains('#')
    {
        return None;
    }
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let host = &rest[..end];
    if host.is_empty() || host.contains(['@', ':', '%']) {
        return None;
    }
    let (path, query) = rest[end..].split_once('?').unwrap_or((&rest[end..], ""));
    Some(Address { host, path, query })
}

fn schedule_matches(business: &Business, page_url: &str) -> bool {
    let Some(page) = address(page_url) else {
        return false;
    };
    let Some(pretty) = address(&business.pretty_url) else {
        return false;
    };
    let Some(canonical) = address(&business.url) else {
        return false;
    };
    let owner_query = format!("owner={}", business.id);
    if !canonical
        .host
        .eq_ignore_ascii_case("app.acuityscheduling.com")
        || canonical.path != "/schedule.php"
        || canonical.query != owner_query
        || !pretty.host.to_ascii_lowercase().ends_with(".as.me")
        || !matches!(pretty.path, "" | "/")
        || !pretty.query.is_empty()
    {
        return false;
    }
    (page.host.eq_ignore_ascii_case(pretty.host)
        && page.query.is_empty()
        && (matches!(page.path, "" | "/")
            || page.path == format!("/schedule/{}", business.owner_key)))
        || (page.host.eq_ignore_ascii_case(canonical.host)
            && page.path == canonical.path
            && page.query == owner_query)
}

fn declarations(script: &str) -> Option<(&str, Business)> {
    let bytes = script.as_bytes();
    let (mut i, mut depth, mut start) = (0usize, 0usize, true);
    let (mut owner, mut business) = (None, None);
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes.get(i..i + 2) == Some(b"//") {
            i += 2;
            while i < bytes.len() && !matches!(bytes[i], b'\r' | b'\n') {
                i += 1;
            }
            continue;
        }
        if bytes.get(i..i + 2) == Some(b"/*") {
            i += 2;
            while i < bytes.len() && bytes.get(i..i + 2) != Some(b"*/") {
                i += 1;
            }
            if i == bytes.len() {
                return None;
            }
            i += 2;
            continue;
        }
        if bytes.get(i..i + 4) == Some(b"<!--") || bytes.get(i..i + 3) == Some(b"-->") {
            return None;
        }
        if start
            && depth == 0
            && bytes.get(i..i + 3) == Some(b"var")
            && bytes.get(i + 3).is_some_and(u8::is_ascii_whitespace)
        {
            let mut at = i + 3;
            while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                at += 1;
            }
            let name_start = at;
            while bytes
                .get(at)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                at += 1;
            }
            let name = &script[name_start..at];
            if matches!(name, "OWNER_KEY" | "BUSINESS") {
                while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                    at += 1;
                }
                if bytes.get(at) != Some(&b'=') {
                    return None;
                }
                at += 1;
                while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                    at += 1;
                }
                if name == "OWNER_KEY" {
                    if owner.is_some() {
                        return None;
                    }
                    let quote = *bytes.get(at)?;
                    if !matches!(quote, b'\'' | b'"') {
                        return None;
                    }
                    at += 1;
                    let first = at;
                    while bytes
                        .get(at)
                        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                    {
                        at += 1;
                    }
                    if at == first || at - first > 64 || bytes.get(at) != Some(&quote) {
                        return None;
                    }
                    owner = Some(&script[first..at]);
                    at += 1;
                } else {
                    if business.is_some() || owner.is_none() || bytes.get(at) != Some(&b'{') {
                        return None;
                    }
                    let mut values =
                        serde_json::Deserializer::from_str(&script[at..]).into_iter::<Business>();
                    business = Some(values.next()?.ok()?);
                    at += values.byte_offset();
                }
                while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                    at += 1;
                }
                if bytes.get(at) != Some(&b';') {
                    return None;
                }
                i = at + 1;
                start = true;
                continue;
            }
        }
        match bytes[i] {
            b'`' | b'/' => return None,
            b'\'' | b'"' => {
                let quote = bytes[i];
                i += 1;
                loop {
                    let byte = *bytes.get(i)?;
                    i += 1;
                    if byte == b'\\' {
                        i += 1;
                    } else if byte == quote {
                        break;
                    }
                }
                start = false;
            }
            b'{' | b'[' | b'(' => {
                depth += 1;
                i += 1;
                start = false;
            }
            b'}' | b']' | b')' => {
                depth = depth.checked_sub(1)?;
                i += 1;
                start = false;
            }
            b';' => {
                start = depth == 0;
                i += 1;
            }
            _ => {
                start = false;
                i += 1;
            }
        }
    }
    if depth != 0 {
        return None;
    }
    Some((owner?, business?))
}

struct Output(String);
impl Output {
    fn push(&mut self, text: &str) -> Option<()> {
        if self.0.len().checked_add(text.len())? > MAX_HTML {
            return None;
        }
        self.0.push_str(text);
        Some(())
    }
    fn escaped(&mut self, text: &str) -> Option<()> {
        for ch in text.chars() {
            match ch {
                '&' => self.push("&amp;")?,
                '<' => self.push("&lt;")?,
                '>' => self.push("&gt;")?,
                '"' => self.push("&quot;")?,
                _ => self.push(ch.encode_utf8(&mut [0; 4]))?,
            }
        }
        Some(())
    }
}
