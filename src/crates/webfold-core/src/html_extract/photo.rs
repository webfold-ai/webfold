//! A bounded literal public photo-story subset, without JavaScript execution.
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::fmt;

const MAX_SCRIPT: usize = 1024 * 1024;
const MAX_DEPTH: usize = 32;
const MAX_NODES: usize = 50_000;
const MAX_TEXT: usize = 32 * 1024;
const MAX_HTML: usize = 256 * 1024;
const LABEL: &str =
    "CometMediaViewerContextSectionActionWrapper_media$defer$media-viewer-context-section";

// Duplicate keys, excessive nesting and excessive node counts refuse the payload
// during deserialisation, before state fields are selected for authority.
struct Bounded<'a> {
    left: &'a mut usize,
    depth: usize,
}
impl<'de> DeserializeSeed<'de> for Bounded<'_> {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        if self.depth > MAX_DEPTH || *self.left == 0 {
            return Err(de::Error::custom("photo JSON bound"));
        }
        *self.left -= 1;
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Bounded<'_> {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded literal JSON")
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Value, E> {
        Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom("nonfinite JSON"))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.to_owned()))
    }
    fn visit_string<E: de::Error>(self, v: String) -> Result<Value, E> {
        Ok(Value::String(v))
    }
    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_none<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(v) = a.next_element_seed(Bounded {
            left: self.left,
            depth: self.depth + 1,
        })? {
            values.push(v);
        }
        Ok(Value::Array(values))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some(k) = a.next_key::<String>()? {
            if values.contains_key(&k) {
                return Err(de::Error::custom("duplicate photo JSON key"));
            }
            let v = a.next_value_seed(Bounded {
                left: self.left,
                depth: self.depth + 1,
            })?;
            values.insert(k, v);
        }
        Ok(Value::Object(values))
    }
}

/// The caller admits only visible, inline application/json data-sjs scripts.
/// The original document URL supplies identity independently of the HTML base.
/// An incremental Relay envelope can contain a complete literal message field;
/// neither the remaining stream nor photograph pixels or comments are recovered.
pub(super) fn page_html(script: &str, original_url: &str) -> Option<String> {
    if script.len() > MAX_SCRIPT || !script.contains("CometPhotoRootContentQueryRelayPreloader_") {
        return None;
    }
    let requested = photo_id(original_url)?;
    let mut left = MAX_NODES;
    let mut d = serde_json::Deserializer::from_str(script);
    let root = Bounded {
        left: &mut left,
        depth: 0,
    }
    .deserialize(&mut d)
    .ok()?;
    d.end().ok()?;
    let mut selected = None;
    for outer in root.get("require")?.as_array()? {
        let outer = outer.as_array()?;
        if outer.len() != 4
            || outer[0] != "ScheduledServerJS"
            || outer[1] != "handle"
            || !outer[2].is_null()
        {
            continue;
        }
        let arguments = outer[3].as_array()?;
        if arguments.is_empty()
            || arguments.len() > 3
            || !arguments[1..].iter().all(|arg| {
                arg.as_object().is_some_and(|map| {
                    map.len() == 1 && map.get("__bbox").is_some_and(Value::is_null)
                })
            })
        {
            return None;
        }
        for entry in arguments[0].pointer("/__bbox/require")?.as_array()? {
            let Some(entry) = entry.as_array() else {
                return None;
            };
            if entry.len() != 4 || entry[0] != "RelayPrefetchedStreamCache" || entry[1] != "next" {
                continue;
            }
            if !entry[2].as_array()?.is_empty() {
                return None;
            }
            let args = entry[3].as_array()?;
            if args.len() != 2 {
                return None;
            }
            if !args[0]
                .as_str()?
                .starts_with("adp_CometPhotoRootContentQueryRelayPreloader_")
            {
                continue;
            }
            let bbox = args[1].get("__bbox")?;
            bbox.get("complete")?.as_bool()?;
            let result = bbox.get("result")?;
            if result.get("label").and_then(Value::as_str) != Some(LABEL) {
                continue;
            }
            if result.get("path")? != &serde_json::json!(["currMedia"]) || !safe_errors(result) {
                return None;
            }
            let data = result.get("data")?;
            if data.get("__isMedia")?.as_str()? != "Photo" || data.get("id")?.as_str()? != requested
            {
                return None;
            }
            let text = data.pointer("/message/text")?.as_str()?;
            if text.trim().is_empty()
                || text.len() > MAX_TEXT
                || data.pointer("/message_preferred_body/text")?.as_str()? != text
            {
                return None;
            }
            let container = data.get("container_story")?;
            let creation = data.get("creation_story")?;
            if container.get("id")?.as_str()?.is_empty()
                || container.get("id")? != creation.get("id")?
                || !published_public(container)
                || !published_public(creation)
                || !public_photo(data)
            {
                return None;
            }
            if selected.replace(text.to_owned()).is_some() {
                return None;
            }
        }
    }
    escaped_paragraphs(&selected?)
}

fn published_public(story: &Value) -> bool {
    let Some(id) = story.get("id").and_then(Value::as_str) else {
        return false;
    };
    let Some(meta) = story
        .pointer("/comet_sections/metadata")
        .and_then(Value::as_array)
    else {
        return false;
    };
    if meta.len() != 2 {
        return false;
    }
    let published = &meta[0]["story"];
    let scope = &meta[1]["story"];
    published["id"] == id
        && scope["id"] == id
        && published["unpublished_content_type"] == "PUBLISHED"
        && scope
            .pointer("/privacy_scope/icon_image/name")
            .and_then(Value::as_str)
            == Some("everyone")
        && scope
            .pointer("/privacy_scope/description")
            .and_then(Value::as_str)
            == Some("Public")
}

fn public_photo(data: &Value) -> bool {
    let Some(p) = data.pointer("/privacy_scope/privacy_scope_renderer") else {
        return false;
    };
    p["privacy_row_input"]["base_state"] == "EVERYONE"
        && p["privacy_row_input"]["allow"]
            .as_array()
            .is_some_and(Vec::is_empty)
        && p["privacy_row_input"]["deny"]
            .as_array()
            .is_some_and(Vec::is_empty)
        && p.pointer("/privacy_row_input/privacy_targeting")
            .is_some_and(Value::is_null)
        && p.pointer("/scope_for_exposure/icon_image/name")
            .and_then(Value::as_str)
            == Some("everyone")
        && p.pointer("/entry_point_renderer/source/scope/description")
            .and_then(Value::as_str)
            == Some("Public")
}

fn safe_errors(result: &Value) -> bool {
    let Some(errors) = result.get("errors") else {
        return true;
    };
    let Some(errors) = errors.as_array() else {
        return false;
    };
    errors.iter().all(|error| {
        let Some(path) = error.get("path").and_then(Value::as_array) else {
            return false;
        };
        path.len() == 4
            && path[0] == "currMedia"
            && (path[1] == "container_story" || path[1] == "creation_story")
            && path[2] == "save_info"
            && path[3] == "save_flow"
    })
}

fn photo_id(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    let host = host.strip_suffix(":443").unwrap_or(host);
    if !matches!(host, "facebook.com" | "www.facebook.com" | "m.facebook.com")
        || path.contains(['?', '#'])
    {
        return None;
    }
    let (owner, photo) = path.split_once("/photos/")?;
    if owner.is_empty()
        || !owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return None;
    }
    let photo = photo.strip_suffix('/').unwrap_or(photo);
    let (slug, id) = photo.split_once('/')?;
    if slug.is_empty() || id.is_empty() || id.len() > 32 || !id.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some(id)
}

fn escaped_paragraphs(text: &str) -> Option<String> {
    let mut output = String::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        append(&mut output, "<p>")?;
        for ch in line.chars() {
            let escaped = match ch {
                '&' => "&amp;",
                '<' => "&lt;",
                '>' => "&gt;",
                '\"' => "&quot;",
                '\'' => "&#39;",
                _ => {
                    let mut bytes = [0; 4];
                    append(&mut output, ch.encode_utf8(&mut bytes))?;
                    continue;
                }
            };
            append(&mut output, escaped)?;
        }
        append(&mut output, "</p>")?;
    }
    Some(output)
}
fn append(output: &mut String, value: &str) -> Option<()> {
    if output.len().checked_add(value.len())? > MAX_HTML {
        return None;
    }
    output.push_str(value);
    Some(())
}
