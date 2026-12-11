//! Back-end exposure probes that read the crawled pages. Admin-looking paths named in the markup
//! and inline scripts are fetched with GET and no credentials. A Supabase project and anon key
//! found in a page are used for one read of up to five tables (`select=*&limit=1`). Nothing here
//! writes, and neither the anon key nor any row content is stored in a fact.

use super::probes::probe_get;
use super::request::{get, options, parse_json, Budget, TIMEOUT_MS};
use super::{ApiProbeFact, SupabaseFact};
use crate::fetch::hop_guard;
use crate::seo_audit::CrawledPage;
use crate::seo_probe::ProbeCx;
use std::collections::HashSet;

/// Admin-looking paths probed per collection.
const MAX_ADMIN_PATHS: usize = 10;
/// Body bytes kept as the prefix of an admin-path probe.
const ADMIN_PREFIX: usize = 200;
/// Path prefixes that look like admin or internal endpoints. A path matches when it equals one of
/// these or continues it at a `/`.
const ADMIN_PREFIXES: [&str; 9] = [
    "/admin",
    "/api/admin",
    "/internal",
    "/api/internal",
    "/api/users",
    "/dashboard/api",
    "/api/private",
    "/_admin",
    "/manage",
];
/// Table names read per Supabase project.
const MAX_TABLES: usize = 5;
/// Bytes of one page that are scanned.
const SCAN_CAP: usize = 2 * 1024 * 1024;

/// The admin-looking paths named by the crawled pages, probed with GET and no credentials. A path
/// already probed (`known`) is skipped. At most `MAX_ADMIN_PATHS` requests.
pub(super) fn admin_probes(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    pages: &[CrawledPage],
    known: &HashSet<String>,
) -> Vec<ApiProbeFact> {
    let origin = cx.origin.trim_end_matches('/');
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for page in pages {
        for path in quoted_paths(head_text(&page.html)) {
            if out.len() >= MAX_ADMIN_PATHS {
                return out;
            }
            if !is_admin_path(&path) {
                continue;
            }
            let url = format!("{origin}{path}");
            if known.contains(&url) || !seen.insert(url.clone()) {
                continue;
            }
            out.push(probe_get(cx, budget, "admin-path", url, ADMIN_PREFIX));
        }
    }
    out
}

/// The Supabase project and anon key found in the pages, probed with the production destination
/// guard. None when a project URL or an anon key is missing.
pub(super) fn supabase_probe(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    pages: &[CrawledPage],
) -> Option<SupabaseFact> {
    supabase_probe_with(cx, budget, pages, &|url| {
        hop_guard::check_url(url).map(|_| ())
    })
}

/// [`supabase_probe`] with the destination guard passed in. A URL the guard refuses is not
/// requested; its table is recorded with status 0.
pub(super) fn supabase_probe_with(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    pages: &[CrawledPage],
    guard: &dyn Fn(&str) -> Result<(), String>,
) -> Option<SupabaseFact> {
    let mut project: Option<String> = None;
    let mut key: Option<String> = None;
    let mut tables: Vec<String> = Vec::new();
    for page in pages {
        let text = head_text(&page.html);
        if project.is_none() {
            project = supabase_project(text);
        }
        if key.is_none() {
            key = anon_key(text);
        }
        for name in from_tables(text) {
            if tables.len() < MAX_TABLES && !tables.contains(&name) {
                tables.push(name);
            }
        }
    }
    let project = project?;
    let key = key?;
    let mut tables_probed = Vec::new();
    for table in tables {
        let url = format!("{project}/rest/v1/{table}?select=*&limit=1");
        let (status, has_row) = match guard(&url) {
            Err(_) => (0, false),
            Ok(()) => {
                let mut opts = options(false, TIMEOUT_MS);
                opts.extra_headers = Some(vec![
                    ("apikey".to_string(), key.clone()),
                    ("Authorization".to_string(), format!("Bearer {key}")),
                ]);
                match get(cx, budget, &url, &opts) {
                    Ok(resp) => (
                        resp.status,
                        matches!(parse_json(&resp.body), Some(serde_json::Value::Array(rows)) if !rows.is_empty()),
                    ),
                    Err(_) => (0, false),
                }
            }
        };
        tables_probed.push((table, status, has_row));
    }
    Some(SupabaseFact {
        project_url: project,
        anon_key_found: true,
        tables_probed,
    })
}

/// The page's text, cut to `SCAN_CAP` bytes at a character boundary.
fn head_text(html: &str) -> &str {
    let cut = html.len().min(SCAN_CAP);
    let end = (0..=cut)
        .rev()
        .find(|&i| html.is_char_boundary(i))
        .unwrap_or(0);
    &html[..end]
}

/// Quoted values that start with one `/` and hold no whitespace: attribute values such as
/// `href="/x"` and inline script strings such as `fetch('/x')`. Fragments are dropped.
fn quoted_paths(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' && quote != b'`' {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while end < bytes.len() && end - start <= 300 && bytes[end] != quote && bytes[end] != b'\n'
        {
            end += 1;
        }
        if end < bytes.len() && bytes[end] == quote {
            let literal = &text[start..end];
            if literal.starts_with('/')
                && !literal.starts_with("//")
                && !literal.chars().any(char::is_whitespace)
            {
                let path = literal.split('#').next().unwrap_or("");
                if path.len() > 1 {
                    out.push(path.to_string());
                }
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Whether the path (query dropped, case ignored) is one of `ADMIN_PREFIXES` or below one.
fn is_admin_path(path: &str) -> bool {
    let lower = path.split('?').next().unwrap_or("").to_ascii_lowercase();
    ADMIN_PREFIXES.iter().any(|kw| {
        lower
            .strip_prefix(kw)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// The first `https://<ref>.supabase.co` in the text, with `<ref>` made of letters, digits and
/// hyphens. The `.co` must end the host.
fn supabase_project(text: &str) -> Option<String> {
    const SUFFIX: &str = ".supabase.co";
    let bytes = text.as_bytes();
    let mut from = 0usize;
    while let Some(found) = text[from..].find(SUFFIX) {
        let dot = from + found;
        let after = dot + SUFFIX.len();
        from = after;
        if bytes
            .get(after)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'.')
        {
            continue;
        }
        let mut start = dot;
        while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'-') {
            start -= 1;
        }
        let reference = &text[start..dot];
        if reference.is_empty() || reference.len() > 63 {
            continue;
        }
        if text[..start].ends_with("https://") {
            return Some(format!("https://{reference}{SUFFIX}"));
        }
    }
    None
}

/// The first JWT in the text whose payload has `"role":"anon"`. The token is returned for use in
/// the request headers only; it is never stored in a fact.
fn anon_key(text: &str) -> Option<String> {
    let mut from = 0usize;
    while let Some(found) = text[from..].find("eyJ") {
        let start = from + found;
        from = start + 3;
        let len = text[start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .unwrap_or(text.len() - start);
        if len > 4096 {
            continue;
        }
        let token = &text[start..start + len];
        if is_anon_jwt(token) {
            return Some(token.to_string());
        }
    }
    None
}

/// Whether a token has three segments and its payload decodes to a JSON object with `role` `anon`.
fn is_anon_jwt(token: &str) -> bool {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return false;
    }
    let Some(payload) = base64url_decode(parts[1]) else {
        return false;
    };
    serde_json::from_slice::<serde_json::Value>(&payload)
        .ok()
        .and_then(|v| v.get("role").and_then(|r| r.as_str()).map(|r| r == "anon"))
        .unwrap_or(false)
}

/// Unpadded or padded base64url. None on a character outside the alphabet.
fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for c in input.bytes() {
        if c == b'=' {
            break;
        }
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1u32 << bits) - 1;
        }
    }
    Some(out)
}

/// Table names read from `.from('name')` or `.from("name")` calls, in order. Names are letters,
/// digits and underscores, at most 64.
fn from_tables(text: &str) -> Vec<String> {
    const CALL: &str = ".from(";
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(found) = text[from..].find(CALL) {
        let at = from + found + CALL.len();
        from = at;
        let bytes = text.as_bytes();
        let Some(&quote) = bytes.get(at) else {
            break;
        };
        if quote != b'\'' && quote != b'"' {
            continue;
        }
        let name_start = at + 1;
        let name_len = bytes[name_start..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
            .count();
        if name_len == 0 || name_len > 64 || bytes.get(name_start + name_len) != Some(&quote) {
            continue;
        }
        out.push(text[name_start..name_start + name_len].to_string());
    }
    out
}
