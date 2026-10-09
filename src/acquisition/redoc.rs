//! Bounded extraction for a Redoc shell that points to a same-origin OpenAPI 3 JSON document.
//!
//! This path reads only the operation named by the caller's Redoc fragment. It does not execute
//! the Redoc JavaScript bundle, fetch external schema references, or turn an unrelated operation
//! summary into a successful result.

use crate::fetch::{FetchBackend, FetchOptions, FetchResponse, FetchedResponse};
use crate::html_extract::{render, to_blocks};
use serde_json::Value;
use std::collections::HashSet;

const MAX_SPEC_BYTES: usize = 8 * 1024 * 1024;
const MAX_SPEC_URL_BYTES: usize = 4096;
const MAX_SHELL_BYTES: usize = 2 * 1024 * 1024;
const MAX_ANCESTORS: usize = 64;
const MAX_OUTPUT_BYTES: usize = 64 * 1024;
const MAX_PATHS: usize = 4096;
const MAX_PARAMETERS: usize = 64;
const MAX_RESPONSES: usize = 16;
const MAX_MEDIA_TYPES: usize = 8;
const MAX_PROPERTIES: usize = 24;
const MAX_SCHEMA_REFS: usize = 32;
const MAX_SCHEMA_DEPTH: usize = 3;
const MAX_FIELD_CHARS: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Selector {
    tag: String,
    operation_id: String,
}

pub(crate) struct SelectedOperation {
    pub tag: String,
    pub operation_id: String,
    pub method: String,
    pub path: String,
}

pub(crate) struct RedocRecovery {
    pub markdown: String,
    pub selected_operation: SelectedOperation,
    pub spec_request_url: String,
    pub fetched_spec: FetchedResponse,
}

/// Fetch and render the selected operation when `html` is a recognized Redoc shell.
///
/// `Ok(None)` means the page is not a Redoc shell and the caller can continue its existing
/// extraction path. Once a shell is recognized, all invalid input and acquisition failures are
/// returned explicitly so the caller cannot silently substitute unrelated page content.
/// Reserve one top-level acquisition action only after a literal specification
/// pointer and the requested selector have passed validation. This budget does
/// not count transport redirects, retries or auxiliary backend requests.
pub(crate) async fn recover_with_budget<B: FetchBackend>(
    backend: &B,
    page_url: &str,
    html: &str,
    remaining: &mut u32,
) -> Result<Option<RedocRecovery>, String> {
    let Some(pointer) = redoc_spec_url(html)? else {
        return Ok(None);
    };
    let spec_url = resolve_spec_url(page_url, &pointer)?;
    let selector = selector_from_page_url(page_url)?;
    if !crate::acquisition::core::action_eligible(*remaining, true) {
        return Err("acquisition action budget exhausted before specification fetch".into());
    }
    *remaining = crate::acquisition::core::reserve_action(*remaining, true);
    let options = FetchOptions {
        follow_redirects: false,
        max_redirects: 0,
        timeout_ms: 30_000,
        ..FetchOptions::default()
    };
    let fetched_spec = backend.fetch_with_metadata(&spec_url, &options).await?;
    let spec_json = checked_json_body(&fetched_spec.response)?;
    let (markdown, selected_operation) =
        render_selected_operation_with_details(&spec_json, &selector, page_url)?;
    Ok(Some(RedocRecovery {
        markdown,
        selected_operation,
        spec_request_url: spec_url,
        fetched_spec,
    }))
}

/// Render a captured Redoc shell against a previously acquired OpenAPI JSON document.
///
/// This supports deterministic offline conversion and uses the same shell, URL, selector,
/// operation and renderer code as [`recover_with_budget`]. The caller remains responsible for the status
/// and response-header checks that are available only when acquiring the document.
pub fn render_saved_spec(
    html: &str,
    page_url: &str,
    spec_body: &[u8],
) -> Result<Option<String>, String> {
    let Some(pointer) = redoc_spec_url(html)? else {
        return Ok(None);
    };
    let _spec_url = resolve_spec_url(page_url, &pointer)?;
    let selector = selector_from_page_url(page_url)?;
    if spec_body.len() > MAX_SPEC_BYTES {
        return Err(format!(
            "Redoc OpenAPI document exceeds {MAX_SPEC_BYTES} bytes"
        ));
    }
    let json = std::str::from_utf8(spec_body)
        .map_err(|_| "Redoc OpenAPI document is not valid UTF-8".to_string())?;
    let spec: Value = serde_json::from_str(json)
        .map_err(|error| format!("invalid Redoc OpenAPI JSON: {error}"))?;
    validate_openapi(&spec)?;
    render_selected_operation(&spec, &selector, page_url).map(Some)
}

fn checked_json_body(response: &FetchResponse) -> Result<Value, String> {
    if !(200..300).contains(&response.status) {
        return Err(format!(
            "Redoc OpenAPI request returned HTTP {}",
            response.status
        ));
    }
    if response.body.len() > MAX_SPEC_BYTES {
        return Err(format!(
            "Redoc OpenAPI document exceeds {MAX_SPEC_BYTES} bytes"
        ));
    }
    let content_type = response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.split(';').next().unwrap_or("").trim());
    if !content_type.is_some_and(|value| value.eq_ignore_ascii_case("application/json")) {
        return Err("Redoc OpenAPI response is not application/json".to_string());
    }
    let body = std::str::from_utf8(&response.body)
        .map_err(|_| "Redoc OpenAPI document is not valid UTF-8".to_string())?;
    let spec: Value = serde_json::from_str(body)
        .map_err(|error| format!("invalid Redoc OpenAPI JSON: {error}"))?;
    validate_openapi(&spec)?;
    Ok(spec)
}

fn validate_openapi(spec: &Value) -> Result<(), String> {
    let version = spec
        .get("openapi")
        .and_then(Value::as_str)
        .ok_or_else(|| "Redoc document has no OpenAPI version".to_string())?;
    if !version.starts_with("3.") {
        return Err(format!("unsupported Redoc OpenAPI version: {version}"));
    }
    let paths = spec
        .get("paths")
        .and_then(Value::as_object)
        .ok_or_else(|| "Redoc OpenAPI document has no paths object".to_string())?;
    if paths.len() > MAX_PATHS {
        return Err(format!("Redoc OpenAPI document exceeds {MAX_PATHS} paths"));
    }
    Ok(())
}

fn selector_from_page_url(page_url: &str) -> Result<Selector, String> {
    if page_url.len() > MAX_SPEC_URL_BYTES {
        return Err("Redoc page URL exceeds the URL size limit".to_string());
    }
    let fragment = page_url
        .split_once('#')
        .map(|(_, fragment)| fragment)
        .filter(|fragment| !fragment.is_empty())
        .ok_or_else(|| "Redoc page URL must select an operation fragment".to_string())?;
    let parts: Vec<_> = fragment.split('/').collect();
    if parts.len() != 4 || parts[0] != "tag" || parts[2] != "operation" {
        return Err(format!("malformed Redoc operation fragment: #{fragment}"));
    }
    if !valid_selector_token(parts[1]) || !valid_selector_token(parts[3]) {
        return Err(format!("malformed Redoc operation fragment: #{fragment}"));
    }
    Ok(Selector {
        tag: parts[1].to_string(),
        operation_id: parts[3].to_string(),
    })
}

fn valid_selector_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 256
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

#[derive(Debug, PartialEq, Eq)]
struct Origin {
    host: String,
}

fn https_origin(url: &str) -> Result<(Origin, &str), String> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| "Redoc URLs must use HTTPS".to_string())?;
    if !scheme.eq_ignore_ascii_case("https") {
        return Err("Redoc URLs must use HTTPS".to_string());
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') || authority.starts_with('[') {
        return Err("Redoc URL has an invalid or credential-bearing authority".to_string());
    }
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(host, port)| (host, Some(port)));
    if port.is_some_and(|port| port != "443") {
        return Err("Redoc URL must use the default HTTPS port 443".to_string());
    }
    if host.len() > 253
        || !host.contains('.')
        || host.ends_with('.')
        || host.parse::<std::net::IpAddr>().is_ok()
        || ["localhost", "local", "internal", "test"]
            .iter()
            .any(|suffix| {
                host.eq_ignore_ascii_case(suffix)
                    || host.to_ascii_lowercase().ends_with(&format!(".{suffix}"))
            })
    {
        return Err("Redoc URL host fails the conservative DNS-name filter".to_string());
    }
    let valid = host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label.as_bytes()[0].is_ascii_alphanumeric()
            && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    });
    if !valid {
        return Err("Redoc URL host is not valid DNS-name syntax".to_string());
    }
    let tail = &rest[authority_end..];
    Ok((
        Origin {
            host: host.to_ascii_lowercase(),
        },
        tail,
    ))
}

fn validate_spec_path(path: &str) -> Result<(), String> {
    if path.is_empty()
        || path.len() > MAX_SPEC_URL_BYTES
        || !path.starts_with('/')
        || path.starts_with("//")
        || path.bytes().any(|byte| {
            byte.is_ascii_control()
                || byte.is_ascii_whitespace()
                || matches!(byte, b'<' | b'>' | b'"' | b'\\' | b'?' | b'#')
        })
    {
        return Err("Redoc spec-url has an invalid path or query/fragment".to_string());
    }
    let bytes = path.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if !bytes.get(index + 1).is_some_and(u8::is_ascii_hexdigit)
                || !bytes.get(index + 2).is_some_and(u8::is_ascii_hexdigit)
            {
                return Err("Redoc spec-url contains an invalid percent escape".to_string());
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    Ok(())
}

fn resolve_spec_url(page_url: &str, pointer: &str) -> Result<String, String> {
    let (page_origin, _) = https_origin(page_url)?;
    if pointer.len() > MAX_SPEC_URL_BYTES {
        return Err("Redoc spec-url exceeds the URL size limit".to_string());
    }
    let resolved = if pointer.starts_with('/') && !pointer.starts_with("//") {
        format!("https://{}{pointer}", page_origin.host)
    } else if pointer
        .split_once("://")
        .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("https"))
    {
        pointer.to_string()
    } else {
        return Err("Redoc spec-url must be an absolute HTTPS or root-relative URL".to_string());
    };
    let (spec_origin, tail) = https_origin(&resolved)?;
    if spec_origin != page_origin {
        return Err("Redoc spec-url must remain on the page origin".to_string());
    }
    validate_spec_path(tail)?;
    Ok(resolved)
}

fn redoc_spec_url(html: &str) -> Result<Option<String>, String> {
    let bytes = html.as_bytes();
    if bytes.len() > MAX_SHELL_BYTES {
        // The bounded detector declines authority on a large document and leaves the existing
        // non-Redoc extraction path in charge. It never scans a partial prefix for a pointer.
        return Ok(None);
    }
    let mut index = 0;
    let mut ancestors: Vec<(Vec<u8>, bool)> = Vec::new();
    let mut selected: Option<String> = None;
    while index < bytes.len() {
        let Some(offset) = bytes[index..].iter().position(|&byte| byte == b'<') else {
            break;
        };
        index += offset;
        if bytes.get(index..index + 4) == Some(b"<!--") {
            index = find_bytes(bytes, index + 4, b"-->").map_or(bytes.len(), |end| end + 3);
            continue;
        }
        if bytes
            .get(index + 1)
            .is_some_and(|byte| matches!(byte, b'!' | b'?'))
        {
            index = tag_end(bytes, index + 1).map_or(bytes.len(), |end| end + 1);
            continue;
        }
        let mut name_start = index + 1;
        let closing = bytes.get(name_start) == Some(&b'/');
        if closing {
            name_start += 1;
        }
        if !bytes.get(name_start).is_some_and(u8::is_ascii_alphabetic) {
            index += 1;
            continue;
        }
        let mut name_end = name_start;
        while bytes
            .get(name_end)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b':'))
        {
            name_end += 1;
        }
        let Some(end) = tag_end(bytes, name_end) else {
            break;
        };
        let name = &bytes[name_start..name_end];
        if !closing && name.eq_ignore_ascii_case(b"redoc") {
            let attrs = &bytes[name_end..end];
            if !ancestors.iter().any(|(_, hidden)| *hidden) && !is_hidden_wrapper(name, attrs)? {
                if let Some(pointer) = parse_spec_url_attribute(attrs)? {
                    if selected.is_some() {
                        return Err(
                            "page contains multiple visible Redoc spec pointers".to_string()
                        );
                    }
                    selected = Some(pointer);
                }
            }
        }
        if closing {
            if let Some(position) = ancestors
                .iter()
                .rposition(|(ancestor, _)| ancestor.eq_ignore_ascii_case(name))
            {
                ancestors.truncate(position);
            }
        } else if !is_void_tag(name) {
            // In HTML, the trailing slash is ignored on non-void elements. Treating it as
            // self-closing would drop hidden/template ancestry and could authorize inert markup.
            let attrs = &bytes[name_end..end];
            let hidden = is_hidden_wrapper(name, attrs)?;
            if ancestors.len() >= MAX_ANCESTORS {
                return if selected.is_some() {
                    Err(format!(
                        "Redoc shell exceeds the {MAX_ANCESTORS}-ancestor scanner bound"
                    ))
                } else {
                    Ok(None)
                };
            }
            ancestors.push((name.to_ascii_lowercase(), hidden));
        }
        index = end + 1;
        if !closing && is_raw_text_tag(name) {
            if name.eq_ignore_ascii_case(b"plaintext") {
                index = bytes.len();
            } else {
                index = find_raw_text_end(bytes, index, &name.to_ascii_lowercase())
                    .unwrap_or(bytes.len());
            }
        }
    }
    Ok(selected)
}

fn parse_spec_url_attribute(attrs: &[u8]) -> Result<Option<String>, String> {
    let mut result = None;
    for (name, value) in parse_attributes(attrs)? {
        if name.eq_ignore_ascii_case(b"spec-url") {
            if result.is_some() {
                return Err("Redoc element has duplicate spec-url attributes".to_string());
            }
            let value = value.unwrap_or_default();
            if value.is_empty() {
                return Err("Redoc element has an empty spec-url attribute".to_string());
            }
            result = Some(value);
        }
    }
    Ok(result)
}

fn parse_attributes(attrs: &[u8]) -> Result<Vec<(Vec<u8>, Option<String>)>, String> {
    if attrs.len() > MAX_SPEC_URL_BYTES {
        return Err("Redoc element attributes exceed the size limit".to_string());
    }
    let mut index = 0;
    let mut output = Vec::new();
    while index < attrs.len() {
        while attrs.get(index).is_some_and(u8::is_ascii_whitespace)
            || attrs.get(index) == Some(&b'/')
        {
            index += 1;
        }
        if index >= attrs.len() {
            break;
        }
        let start = index;
        while attrs
            .get(index)
            .is_some_and(|byte| !byte.is_ascii_whitespace() && !matches!(byte, b'=' | b'/' | b'>'))
        {
            index += 1;
        }
        if index == start {
            index += 1;
            continue;
        }
        let name = &attrs[start..index];
        while attrs.get(index).is_some_and(u8::is_ascii_whitespace) {
            index += 1;
        }
        let value = if attrs.get(index) == Some(&b'=') {
            index += 1;
            while attrs.get(index).is_some_and(u8::is_ascii_whitespace) {
                index += 1;
            }
            if matches!(attrs.get(index), Some(b'\'' | b'"')) {
                let quote = attrs[index];
                index += 1;
                let value_start = index;
                while attrs.get(index).is_some_and(|byte| *byte != quote) {
                    index += 1;
                }
                if index >= attrs.len() {
                    return Err("Redoc spec-url attribute has an unterminated quote".to_string());
                }
                let value = std::str::from_utf8(&attrs[value_start..index])
                    .map_err(|_| "Redoc spec-url is not valid UTF-8".to_string())?
                    .to_string();
                index += 1;
                Some(value)
            } else {
                let value_start = index;
                while attrs
                    .get(index)
                    .is_some_and(|byte| !byte.is_ascii_whitespace() && *byte != b'>')
                {
                    index += 1;
                }
                Some(
                    std::str::from_utf8(&attrs[value_start..index])
                        .map_err(|_| "Redoc spec-url is not valid UTF-8".to_string())?
                        .to_string(),
                )
            }
        } else {
            None
        };
        output.push((name.to_ascii_lowercase(), value));
    }
    Ok(output)
}

fn is_hidden_wrapper(tag: &[u8], attrs: &[u8]) -> Result<bool, String> {
    if tag.eq_ignore_ascii_case(b"template") {
        return Ok(true);
    }
    let Ok(attributes) = parse_attributes(attrs) else {
        return Ok(true);
    };
    for (name, value) in attributes {
        let value = value.unwrap_or_default();
        if name.eq_ignore_ascii_case(b"hidden")
            || (name.eq_ignore_ascii_case(b"aria-hidden") && value.eq_ignore_ascii_case("true"))
        {
            return Ok(true);
        }
        if name.eq_ignore_ascii_case(b"class")
            && value.split_ascii_whitespace().any(|class| {
                ["private", "is-private", "d-none", "hidden"]
                    .iter()
                    .any(|candidate| class.eq_ignore_ascii_case(candidate))
            })
        {
            return Ok(true);
        }
        if name.eq_ignore_ascii_case(b"style")
            && value.split(';').any(|declaration| {
                let Some((property, value)) = declaration.split_once(':') else {
                    return false;
                };
                let value = value
                    .split_once('!')
                    .map_or(value.trim(), |(value, _)| value.trim());
                (property.trim().eq_ignore_ascii_case("display")
                    && value.eq_ignore_ascii_case("none"))
                    || (property.trim().eq_ignore_ascii_case("visibility")
                        && value.eq_ignore_ascii_case("hidden"))
            })
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn is_void_tag(tag: &[u8]) -> bool {
    [
        b"area".as_slice(),
        b"base",
        b"br",
        b"col",
        b"embed",
        b"hr",
        b"img",
        b"input",
        b"link",
        b"meta",
        b"param",
        b"source",
        b"track",
        b"wbr",
    ]
    .iter()
    .any(|void| tag.eq_ignore_ascii_case(void))
}

fn is_raw_text_tag(tag: &[u8]) -> bool {
    [
        b"script".as_slice(),
        b"style",
        b"textarea",
        b"title",
        b"xmp",
        b"iframe",
        b"noembed",
        b"noframes",
        b"noscript",
        b"plaintext",
    ]
    .iter()
    .any(|raw_text| tag.eq_ignore_ascii_case(raw_text))
}

fn tag_end(bytes: &[u8], from: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, &byte) in bytes.get(from..)?.iter().enumerate() {
        if let Some(active) = quote {
            if byte == active {
                quote = None;
            }
        } else if matches!(byte, b'\'' | b'"') {
            quote = Some(byte);
        } else if byte == b'>' {
            return Some(from + offset);
        }
    }
    None
}

fn find_bytes(bytes: &[u8], from: usize, pattern: &[u8]) -> Option<usize> {
    bytes
        .get(from..)?
        .windows(pattern.len())
        .position(|part| part == pattern)
        .map(|offset| from + offset)
}

fn find_bytes_case_insensitive(bytes: &[u8], from: usize, pattern: &[u8]) -> Option<usize> {
    bytes
        .get(from..)?
        .windows(pattern.len())
        .position(|part| part.eq_ignore_ascii_case(pattern))
        .map(|offset| from + offset)
}

fn find_raw_text_end(bytes: &[u8], from: usize, tag_name: &[u8]) -> Option<usize> {
    let closing_tag = [b"</".as_slice(), tag_name].concat();
    let mut search_from = from;
    while let Some(found) = find_bytes_case_insensitive(bytes, search_from, &closing_tag) {
        let after_name = found + closing_tag.len();
        if bytes
            .get(after_name)
            .is_some_and(|byte| byte.is_ascii_whitespace() || matches!(byte, b'/' | b'>'))
        {
            return Some(found);
        }
        search_from = found + 2;
    }
    None
}

fn render_selected_operation(
    spec: &Value,
    selector: &Selector,
    page_url: &str,
) -> Result<String, String> {
    render_selected_operation_with_details(spec, selector, page_url).map(|(markdown, _)| markdown)
}

fn render_selected_operation_with_details(
    spec: &Value,
    selector: &Selector,
    page_url: &str,
) -> Result<(String, SelectedOperation), String> {
    validate_openapi(spec)?;
    let paths = spec
        .get("paths")
        .and_then(Value::as_object)
        .ok_or_else(|| "Redoc OpenAPI document has no paths object".to_string())?;
    let mut found: Option<(&str, &str, &Value)> = None;
    let methods = [
        "get", "put", "post", "delete", "options", "head", "patch", "trace",
    ];
    for (path, path_item) in paths {
        if let Some(item) = path_item.as_object() {
            for method in methods {
                let Some(operation) = item.get(method) else {
                    continue;
                };
                if operation.get("operationId").and_then(Value::as_str)
                    == Some(selector.operation_id.as_str())
                {
                    if found.is_some() {
                        return Err(format!(
                            "OpenAPI operationId '{}' is not unique",
                            selector.operation_id
                        ));
                    }
                    found = Some((path, method, operation));
                }
            }
        }
    }
    let (path, method, operation) = found.ok_or_else(|| {
        format!(
            "OpenAPI operationId '{}' was not found",
            selector.operation_id
        )
    })?;
    let tags = operation.get("tags").and_then(Value::as_array);
    if !tags.is_some_and(|tags| {
        tags.iter()
            .any(|tag| tag.as_str() == Some(selector.tag.as_str()))
    }) {
        return Err(format!(
            "OpenAPI operationId '{}' is not tagged '{}'",
            selector.operation_id, selector.tag
        ));
    }

    let mut html = String::with_capacity(4096);
    push_html(&mut html, "<main>")?;
    push_element(&mut html, "h1", &selector.tag)?;
    let summary = operation
        .get("summary")
        .and_then(Value::as_str)
        .filter(|summary| !summary.trim().is_empty());
    if let Some(summary) = summary {
        push_element(&mut html, "h2", &bounded_text(summary, MAX_FIELD_CHARS))?;
    }
    push_html(&mut html, "<p><code>")?;
    push_html_escaped(&mut html, method.to_ascii_uppercase().as_str())?;
    push_html(&mut html, " ")?;
    push_html_escaped(&mut html, &bounded_text(path, MAX_FIELD_CHARS))?;
    push_html(&mut html, "</code></p><p>Operation ID: <code>")?;
    push_html_escaped(&mut html, &selector.operation_id)?;
    push_html(&mut html, "</code></p>")?;

    render_parameters(operation, &mut html)?;
    let mut reference_budget = MAX_SCHEMA_REFS;
    let mut visited = HashSet::new();
    render_responses(
        spec,
        operation,
        &mut html,
        &mut reference_budget,
        &mut visited,
    )?;
    let source_url = source_reference_url(page_url)?;
    push_html(&mut html, "<p>Source: <a href=\"")?;
    push_html_attribute(&mut html, &source_url)?;
    push_html(&mut html, "\">")?;
    push_html_escaped(&mut html, &bounded_text(&source_url, MAX_FIELD_CHARS))?;
    push_html(&mut html, "</a></p></main>")?;

    let blocks = to_blocks(&html, page_url);
    let (markdown, _, _) = render(&blocks, None, 1);
    if markdown.trim().is_empty() {
        return Err("selected Redoc operation produced no readable output".to_string());
    }
    let markdown = finalize_markdown(markdown)?;
    Ok((
        markdown,
        SelectedOperation {
            tag: selector.tag.clone(),
            operation_id: selector.operation_id.clone(),
            method: method.to_ascii_uppercase(),
            path: path.to_string(),
        },
    ))
}

fn finalize_markdown(markdown: String) -> Result<String, String> {
    // Text from the source spec is HTML-escaped before parsing, but the HTML tokenizer decodes
    // entities into text. Re-escape literal '<' after Markdown rendering so descriptions cannot
    // become raw HTML in downstream CommonMark renderers. Apply the byte cap after this expansion.
    let escaped_lt_bytes = markdown
        .matches('<')
        .count()
        .checked_mul(3)
        .ok_or_else(|| "Redoc rendered document size overflow".to_string())?;
    let final_bytes = markdown
        .len()
        .checked_add(escaped_lt_bytes)
        .ok_or_else(|| "Redoc rendered document size overflow".to_string())?;
    if final_bytes > MAX_OUTPUT_BYTES {
        return Err(format!(
            "Redoc rendered document exceeds {MAX_OUTPUT_BYTES} bytes"
        ));
    }
    Ok(markdown.replace('<', "&lt;"))
}

fn source_reference_url(page_url: &str) -> Result<String, String> {
    if page_url.len() > MAX_SPEC_URL_BYTES {
        return Err("Redoc page URL exceeds the URL size limit".to_string());
    }
    let (without_fragment, fragment) = page_url
        .split_once('#')
        .map_or((page_url, None), |(base, fragment)| (base, Some(fragment)));
    let base = without_fragment
        .split_once('?')
        .map_or(without_fragment, |(base, _)| base);
    Ok(match fragment {
        Some(fragment) => format!("{base}#{fragment}"),
        None => base.to_string(),
    })
}

fn render_parameters(operation: &Value, html: &mut String) -> Result<(), String> {
    let Some(parameters) = operation.get("parameters").and_then(Value::as_array) else {
        return Ok(());
    };
    push_element(html, "h3", "Parameters")?;
    push_html(html, "<ul>")?;
    for parameter in parameters.iter().take(MAX_PARAMETERS) {
        let Some(object) = parameter.as_object() else {
            continue;
        };
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("parameter");
        let location = object
            .get("in")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let required = object.get("required").and_then(Value::as_bool) == Some(true);
        push_html(html, "<li><code>")?;
        push_html_escaped(html, &bounded_text(name, MAX_FIELD_CHARS))?;
        push_html(html, "</code> (")?;
        push_html_escaped(html, location)?;
        if required {
            push_html(html, ", required")?;
        }
        push_html(html, ")")?;
        if let Some(schema) = object.get("schema") {
            push_html(html, ": ")?;
            let schema_type = schema
                .get("type")
                .and_then(Value::as_str)
                .or_else(|| schema.get("format").and_then(Value::as_str))
                .unwrap_or("value");
            push_html_escaped(html, schema_type)?;
        }
        if let Some(description) = object.get("description").and_then(Value::as_str) {
            push_html(html, " — ")?;
            push_html_escaped(html, &bounded_text(description, MAX_FIELD_CHARS))?;
        }
        push_html(html, "</li>")?;
    }
    if parameters.len() > MAX_PARAMETERS {
        push_html(
            html,
            "<li>Additional parameters omitted by the display bound.</li>",
        )?;
    }
    push_html(html, "</ul>")
}

fn render_responses(
    spec: &Value,
    operation: &Value,
    html: &mut String,
    reference_budget: &mut usize,
    visited: &mut HashSet<String>,
) -> Result<(), String> {
    let Some(responses) = operation.get("responses").and_then(Value::as_object) else {
        return Ok(());
    };
    push_element(html, "h3", "Responses")?;
    for (status, response) in responses.iter().take(MAX_RESPONSES) {
        push_element(html, "h4", &bounded_text(status, MAX_FIELD_CHARS))?;
        if let Some(description) = response.get("description").and_then(Value::as_str) {
            push_element(html, "p", &bounded_text(description, MAX_FIELD_CHARS))?;
        }
        let Some(content) = response.get("content").and_then(Value::as_object) else {
            continue;
        };
        for (media_type, media) in content.iter().take(MAX_MEDIA_TYPES) {
            push_html(html, "<p>Content type: <code>")?;
            push_html_escaped(html, &bounded_text(media_type, MAX_FIELD_CHARS))?;
            push_html(html, "</code></p>")?;
            if let Some(schema) = media.get("schema") {
                render_schema(
                    spec,
                    schema,
                    "Response schema",
                    0,
                    html,
                    reference_budget,
                    visited,
                )?;
            }
        }
        if content.len() > MAX_MEDIA_TYPES {
            push_element(
                html,
                "p",
                "Additional media types omitted by the display bound.",
            )?;
        }
    }
    if responses.len() > MAX_RESPONSES {
        push_element(
            html,
            "p",
            "Additional responses omitted by the display bound.",
        )?;
    }
    Ok(())
}

fn render_schema(
    spec: &Value,
    schema: &Value,
    label: &str,
    depth: usize,
    html: &mut String,
    reference_budget: &mut usize,
    visited: &mut HashSet<String>,
) -> Result<(), String> {
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        const PREFIX: &str = "#/components/schemas/";
        if !reference.starts_with(PREFIX) {
            push_element(html, "p", "External or non-schema reference omitted.")?;
            return Ok(());
        }
        if depth >= MAX_SCHEMA_DEPTH || *reference_budget == 0 {
            push_element(
                html,
                "p",
                "Further schema references omitted by the display bound.",
            )?;
            return Ok(());
        }
        if !visited.insert(reference.to_string()) {
            return Ok(());
        }
        *reference_budget -= 1;
        let name = reference[PREFIX.len()..]
            .replace("~1", "/")
            .replace("~0", "~");
        let local_pointer = reference
            .strip_prefix('#')
            .ok_or_else(|| format!("invalid local schema reference: {reference}"))?;
        let resolved = spec
            .pointer(local_pointer)
            .ok_or_else(|| format!("unresolved local schema reference: {reference}"))?;
        push_element(
            html,
            "h4",
            &format!(
                "{}: {}",
                bounded_text(label, MAX_FIELD_CHARS),
                bounded_text(&name, MAX_FIELD_CHARS)
            ),
        )?;
        return render_schema_body(spec, resolved, depth + 1, html, reference_budget, visited);
    }
    push_element(html, "h4", &bounded_text(label, MAX_FIELD_CHARS))?;
    render_schema_body(spec, schema, depth, html, reference_budget, visited)
}

fn render_schema_body(
    spec: &Value,
    schema: &Value,
    depth: usize,
    html: &mut String,
    reference_budget: &mut usize,
    visited: &mut HashSet<String>,
) -> Result<(), String> {
    if let Some(kind) = schema.get("type").and_then(Value::as_str) {
        push_html(html, "<p>Type: <code>")?;
        push_html_escaped(html, kind)?;
        if let Some(format) = schema.get("format").and_then(Value::as_str) {
            push_html(html, " / ")?;
            push_html_escaped(html, &bounded_text(format, MAX_FIELD_CHARS))?;
        }
        push_html(html, "</code></p>")?;
    }
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return render_all_of(spec, schema, depth, html, reference_budget, visited);
    };
    push_element(html, "p", "Properties")?;
    push_html(html, "<ul>")?;
    for (name, property) in properties.iter().take(MAX_PROPERTIES) {
        push_html(html, "<li><code>")?;
        push_html_escaped(html, &bounded_text(name, MAX_FIELD_CHARS))?;
        push_html(html, "</code>")?;
        if let Some(kind) = property.get("type").and_then(Value::as_str) {
            push_html(html, " — ")?;
            push_html_escaped(html, kind)?;
        } else if let Some(reference) = property.get("$ref").and_then(Value::as_str) {
            push_html(html, " — schema ")?;
            push_html_escaped(
                html,
                &bounded_text(
                    reference.rsplit('/').next().unwrap_or(reference),
                    MAX_FIELD_CHARS,
                ),
            )?;
        }
        if let Some(description) = property.get("description").and_then(Value::as_str) {
            push_html(html, ": ")?;
            push_html_escaped(html, &bounded_text(description, MAX_FIELD_CHARS))?;
        }
        push_html(html, "</li>")?;
    }
    if properties.len() > MAX_PROPERTIES {
        push_html(
            html,
            "<li>Additional schema properties omitted by the display bound.</li>",
        )?;
    }
    push_html(html, "</ul>")?;
    for property in properties.values().take(MAX_PROPERTIES) {
        if property.get("$ref").is_some() {
            render_schema(
                spec,
                property,
                "Property schema",
                depth,
                html,
                reference_budget,
                visited,
            )?;
        }
        if let Some(items) = property.get("items") {
            if items.get("$ref").is_some() {
                render_schema(
                    spec,
                    items,
                    "Array item schema",
                    depth,
                    html,
                    reference_budget,
                    visited,
                )?;
            }
        }
    }
    render_all_of(spec, schema, depth, html, reference_budget, visited)
}

fn render_all_of(
    spec: &Value,
    schema: &Value,
    depth: usize,
    html: &mut String,
    reference_budget: &mut usize,
    visited: &mut HashSet<String>,
) -> Result<(), String> {
    if let Some(parts) = schema.get("allOf").and_then(Value::as_array) {
        let mut unsupported_inline = 0;
        for part in parts.iter().take(8) {
            if part.get("$ref").is_some() {
                render_schema(
                    spec,
                    part,
                    "Composed schema",
                    depth,
                    html,
                    reference_budget,
                    visited,
                )?;
            } else {
                unsupported_inline += 1;
            }
        }
        if unsupported_inline > 0 {
            push_element(
                html,
                "p",
                "Inline composed schema branches omitted by the display policy.",
            )?;
        }
        if parts.len() > 8 {
            push_element(
                html,
                "p",
                "Additional composed schema branches omitted by the display bound.",
            )?;
        }
    }
    Ok(())
}

fn bounded_text(value: &str, max_chars: usize) -> String {
    let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut output: String = normalized.chars().take(max_chars).collect();
    if normalized.chars().count() > max_chars {
        output.push_str("…");
    }
    output
}

fn push_element(output: &mut String, tag: &str, text: &str) -> Result<(), String> {
    push_html(output, "<")?;
    push_html(output, tag)?;
    push_html(output, ">")?;
    push_html_escaped(output, text)?;
    push_html(output, "</")?;
    push_html(output, tag)?;
    push_html(output, ">")
}

fn push_html_escaped(output: &mut String, value: &str) -> Result<(), String> {
    for character in value.chars() {
        match character {
            '&' => push_html(output, "&amp;")?,
            '<' => push_html(output, "&lt;")?,
            '>' => push_html(output, "&gt;")?,
            '"' => push_html(output, "&quot;")?,
            '\'' => push_html(output, "&#39;")?,
            _ => push_html(output, &character.to_string())?,
        }
    }
    Ok(())
}

fn push_html_attribute(output: &mut String, value: &str) -> Result<(), String> {
    push_html_escaped(output, value)
}

fn push_html(output: &mut String, value: &str) -> Result<(), String> {
    if output.len().saturating_add(value.len()) > MAX_OUTPUT_BYTES {
        return Err(format!(
            "Redoc rendered document exceeds {MAX_OUTPUT_BYTES} bytes"
        ));
    }
    output.push_str(value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{checked_json_body, finalize_markdown, MAX_OUTPUT_BYTES};
    use crate::fetch::FetchResponse;

    fn response(status: u16, content_type: &str, body: &[u8]) -> FetchResponse {
        FetchResponse {
            status,
            headers: vec![("content-type".to_string(), content_type.to_string())],
            body: body.to_vec(),
        }
    }

    #[test]
    fn secondary_document_requires_success_status_json_utf8_and_openapi3() {
        let valid = br#"{"openapi":"3.0.0","paths":{}}"#;
        assert!(
            checked_json_body(&response(200, "application/json; charset=utf-8", valid)).is_ok()
        );
        assert!(checked_json_body(&response(302, "application/json", valid))
            .unwrap_err()
            .contains("HTTP 302"));
        assert!(checked_json_body(&response(200, "text/html", valid))
            .unwrap_err()
            .contains("application/json"));
        assert!(
            checked_json_body(&response(200, "application/json", &[0xff]))
                .unwrap_err()
                .contains("UTF-8")
        );
        assert!(
            checked_json_body(&response(200, "application/json", b"not JSON"))
                .unwrap_err()
                .contains("JSON")
        );
        assert!(checked_json_body(&response(
            200,
            "application/json",
            br#"{"openapi":"2.0","paths":{}}"#
        ))
        .unwrap_err()
        .contains("unsupported"));
    }

    #[test]
    fn secondary_document_size_limit_is_checked_before_json_parse() {
        let too_large = vec![b' '; 8 * 1024 * 1024 + 1];
        assert!(
            checked_json_body(&response(200, "application/json", &too_large))
                .unwrap_err()
                .contains("exceeds")
        );
    }

    #[test]
    fn final_markdown_size_limit_uses_final_utf8_byte_length() {
        let plain = "a".repeat(MAX_OUTPUT_BYTES);
        assert_eq!(finalize_markdown(plain.clone()).unwrap(), plain);
        assert!(finalize_markdown("a".repeat(MAX_OUTPUT_BYTES + 1))
            .unwrap_err()
            .contains("rendered document exceeds 65536 bytes"));

        let exact_escaped = "<".repeat(MAX_OUTPUT_BYTES / 4);
        assert_eq!(
            finalize_markdown(exact_escaped.clone()).unwrap().len(),
            MAX_OUTPUT_BYTES
        );
        assert!(finalize_markdown("<".repeat(MAX_OUTPUT_BYTES / 4 + 1))
            .unwrap_err()
            .contains("rendered document exceeds 65536 bytes"));

        let unicode = "é".repeat(MAX_OUTPUT_BYTES / "é".len());
        assert_eq!(finalize_markdown(unicode.clone()).unwrap(), unicode);
    }
}
