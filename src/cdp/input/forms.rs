//! Default actions of a click: link navigation, checkbox/radio/option state, label activation,
//! `<details>` toggling, file choosers and form submission.

use super::*;
use crate::engine::DownloadAttr;

/// Resolve `href` against `base` the way a browser resolves a link: absolute URLs and
/// non-hierarchical schemes pass through; `//host`, `/path`, `?query`, `#fragment` and relative
/// paths (with `.` and `..` segments) are joined to the base.
pub(in crate::cdp) fn resolve_url(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty() {
        return base.to_string();
    }
    if let Some(colon) = href.find(':') {
        let scheme = &href[..colon];
        if !scheme.is_empty()
            && scheme
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            return href.to_string();
        }
    }
    let Some((scheme, rest)) = base.split_once("://") else {
        return href.to_string();
    };
    let (authority, path_q) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let origin = format!("{scheme}://{authority}");
    if let Some(r) = href.strip_prefix("//") {
        return format!("{scheme}://{r}");
    }
    let base_no_frag = path_q.split('#').next().unwrap_or("");
    let (base_path, base_query) = match base_no_frag.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (base_no_frag, None),
    };
    let base_path = if base_path.is_empty() { "/" } else { base_path };
    if href.starts_with('#') {
        let q = base_query.map(|q| format!("?{q}")).unwrap_or_default();
        return format!("{origin}{base_path}{q}{href}");
    }
    if href.starts_with('?') {
        return format!("{origin}{base_path}{href}");
    }
    let (rel_path, tail) = match href.find(['?', '#']) {
        Some(i) => (&href[..i], &href[i..]),
        None => (href, ""),
    };
    let mut segments: Vec<&str> = if rel_path.starts_with('/') {
        Vec::new()
    } else {
        let dir = base_path.rsplit_once('/').map_or("", |(d, _)| d);
        dir.split('/').filter(|s| !s.is_empty()).collect()
    };
    for seg in rel_path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
    }
    let mut path = format!("/{}", segments.join("/"));
    if rel_path.ends_with('/') && !path.ends_with('/') {
        path.push('/');
    }
    format!("{origin}{path}{tail}")
}

fn tag_of(doc: &Document, idx: usize) -> String {
    doc.elements
        .get(idx)
        .map(|e| e.tag_name.to_ascii_lowercase())
        .unwrap_or_default()
}

fn attr_of(doc: &Document, idx: usize, name: &str) -> Option<String> {
    doc.elements.get(idx)?.attr(name).map(str::to_string)
}

pub(in crate::cdp) fn ancestors_or_self(doc: &Document, idx: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut cur = Some(idx);
    while let Some(i) = cur {
        out.push(i);
        cur = doc.elements.get(i).and_then(|e| e.node.parent);
    }
    out
}

fn is_disabled(doc: &Document, idx: usize) -> bool {
    ancestors_or_self(doc, idx).into_iter().any(|i| {
        doc.elements.get(i).is_some_and(|e| {
            e.attr("disabled").is_some()
                && matches!(
                    e.tag_name.to_ascii_lowercase().as_str(),
                    "input" | "button" | "select" | "textarea" | "fieldset" | "option"
                )
        })
    })
}

fn input_type(doc: &Document, idx: usize) -> String {
    attr_of(doc, idx, "type")
        .unwrap_or_else(|| "text".to_string())
        .to_ascii_lowercase()
}

/// Descendants of `root` (document order) with a tag in `tags`.
fn descendants_with_tag(doc: &Document, root: usize, tags: &[&str]) -> Vec<usize> {
    let mut out = Vec::new();
    doc.walk_children(root, &mut |i, e| {
        if tags.contains(&e.tag_name.to_ascii_lowercase().as_str()) {
            out.push(i);
        }
    });
    out
}

/// The form owning control `idx`: the `form` attribute's id, else the nearest `<form>` ancestor.
pub(in crate::cdp) fn owner_form(doc: &Document, idx: usize) -> Option<usize> {
    if let Some(fid) = attr_of(doc, idx, "form") {
        return doc
            .get_element_by_id(&fid)
            .filter(|&f| tag_of(doc, f) == "form");
    }
    ancestors_or_self(doc, idx)
        .into_iter()
        .skip(1)
        .find(|&i| tag_of(doc, i) == "form")
}

/// The listed controls of `form`, in document order (the `elements` of the form).
pub(in crate::cdp) fn form_controls(doc: &Document, form: usize) -> Vec<usize> {
    let all = descendants_with_tag(
        doc,
        doc.document_element.unwrap_or(form),
        &["input", "select", "textarea", "button"],
    );
    all.into_iter()
        .filter(|&c| owner_form(doc, c) == Some(form))
        .collect()
}

/// The encoding a form is submitted in: the document's own (`document.characterSet`), UTF-8 when that is unknown.
pub(in crate::cdp) fn form_encoding(doc: &Document) -> &'static encoding_rs::Encoding {
    encoding_rs::Encoding::for_label(doc.character_set.as_bytes()).unwrap_or(encoding_rs::UTF_8)
}

/// `application/x-www-form-urlencoded` of `s` in `enc`. A character the encoding cannot represent is sent as its
/// HTML numeric character reference, as the browser does (`Encoding::encode` replaces it that way).
fn urlencode(s: &str, enc: &'static encoding_rs::Encoding) -> String {
    let (bytes, _, _) = enc.encode(s);
    let mut out = String::new();
    for &b in bytes.iter() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The successful controls of `form` as `name=value` pairs, `submitter` included when it is a
/// named submit button.
fn form_pairs(doc: &Document, form: usize, submitter: Option<usize>) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for c in form_controls(doc, form) {
        if is_disabled(doc, c) {
            continue;
        }
        let Some(name) = attr_of(doc, c, "name").filter(|n| !n.is_empty()) else {
            continue;
        };
        let value = attr_of(doc, c, "value");
        match tag_of(doc, c).as_str() {
            "input" => match input_type(doc, c).as_str() {
                "checkbox" | "radio" => {
                    if attr_of(doc, c, "checked").is_some() {
                        pairs.push((name, value.unwrap_or_else(|| "on".to_string())));
                    }
                }
                "submit" | "image" | "button" | "reset" | "file" => {
                    if submitter == Some(c) && input_type(doc, c) != "file" {
                        pairs.push((name, value.unwrap_or_default()));
                    }
                }
                _ => pairs.push((name, value.unwrap_or_default())),
            },
            "textarea" => pairs.push((name, value.unwrap_or_else(|| doc.inner_text(c)))),
            "select" => {
                let opts = crate::engine::select_options(doc, c);
                let multiple = attr_of(doc, c, "multiple").is_some();
                let chosen: Vec<usize> = opts
                    .iter()
                    .copied()
                    .filter(|&o| attr_of(doc, o, "selected").is_some())
                    .collect();
                let chosen = if chosen.is_empty() && !multiple {
                    opts.iter().copied().take(1).collect()
                } else {
                    chosen
                };
                for o in chosen {
                    pairs.push((
                        name.clone(),
                        attr_of(doc, o, "value").unwrap_or_else(|| doc.inner_text(o)),
                    ));
                }
            }
            "button" => {
                if submitter == Some(c) {
                    pairs.push((name, value.unwrap_or_default()));
                }
            }
            _ => {}
        }
    }
    pairs
}

fn encode_pairs(pairs: &[(String, String)], enc: &'static encoding_rs::Encoding) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", urlencode(k, enc), urlencode(v, enc)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Fire `input` and `change` (both bubbling) on a control whose state just changed.
async fn announce_change(session: &Session, id: u64, idx: usize) -> Result<(), (i64, String)> {
    fire(session, id, idx, "input", true, Vec::new()).await?;
    fire(session, id, idx, "change", true, Vec::new()).await
}

/// Navigate (and keep the click in history even when the fetch fails, as a browser commits
/// the navigation before the response arrives).
async fn navigate_from_page(
    session: &mut Session,
    id: u64,
    url: &str,
    post: Option<&str>,
    download: Option<DownloadAttr>,
) -> Result<(), (i64, String)> {
    if url.starts_with("javascript:") {
        // a `javascript:` link runs its code in the page instead of navigating
        crate::cdp::pw::glue::run_javascript_url(session, id, url).await;
        return Ok(());
    }
    // An honoured `download` attribute downloads the link instead of navigating: the page keeps
    // its URL and history, so neither the fragment shortcut nor the history entry applies.
    let honoured = download.as_ref().is_some_and(|d| d.honoured);
    if post.is_none() && url.contains('#') && !honoured {
        let same = {
            let cur = session_url(session, id).await;
            cur.split('#').next() == url.split('#').next()
                && !cur.is_empty()
                && cur != "about:blank"
        };
        if same {
            page_navigate(session, json!({"url": url})).await?;
            return Ok(());
        }
    }
    let downloads = session.page_state(id).downloads;
    let r = run_navigation(session, url, post, download).await?;
    // A response that was a download (`net::ERR_ABORTED` too) committed nothing: the page keeps
    // its URL and history. Only a failed navigation keeps the click in history.
    let downloaded = session.page_state(id).downloads != downloads;
    if !r["errorText"].is_null() && !honoured && !downloaded {
        session.engine.lock().await.push_history_entry(id, url);
    }
    Ok(())
}

/// Whether the user agent honours a `download` attribute on a link to `url` from a page at
/// `page_url`: the URL is same origin with the page, or a `data:` URL (HTML, "allowed to
/// download"), whose bytes are in the URL itself (`run_navigation` decodes it). A `blob:` URL is
/// not honoured: webfold keeps no blob store to read its bytes from. A page with no origin of
/// its own (no URL, `about:blank`) honours none that is not `data:`.
pub(in crate::cdp) fn download_attr_honoured(page_url: &str, url: &str) -> bool {
    if url
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
    {
        return true;
    }
    if url.starts_with("blob:") {
        return false;
    }
    if page_url.is_empty() || page_url == "about:blank" {
        return false;
    }
    crate::syscall::url_to_origin(url) == crate::syscall::url_to_origin(page_url)
}

/// Submit `form`: fire `submit`, then navigate to its action (GET query or POST body).
pub(super) async fn submit_form(
    session: &mut Session,
    id: u64,
    form: usize,
    submitter: Option<usize>,
) -> Result<(), (i64, String)> {
    fire(session, id, form, "submit", true, Vec::new()).await?;
    // a listener called `preventDefault`: the form is not sent
    if !session.engine.lock().await.last_dispatch_allowed(id) {
        return Ok(());
    }
    send_form(session, id, form, submitter).await
}

/// Send `form` without firing `submit`: what `form.submit()`, and a `requestSubmit()` or submit button whose event was
/// not cancelled, ask for. The successful controls (with `submitter` when it is a named button) are encoded in the
/// document's encoding and sent to the action by GET or POST, with cookies, redirects and the page update of a
/// navigation.
pub(in crate::cdp) async fn send_form(
    session: &mut Session,
    id: u64,
    form: usize,
    submitter: Option<usize>,
) -> Result<(), (i64, String)> {
    let (action, method, pairs, base) = {
        let base = session_url(session, id).await;
        let (action, method, pairs) = read_doc(session, id, |doc| {
            let action = submitter
                .and_then(|s| attr_of(doc, s, "formaction"))
                .or_else(|| attr_of(doc, form, "action"))
                .unwrap_or_default();
            let method = submitter
                .and_then(|s| attr_of(doc, s, "formmethod"))
                .or_else(|| attr_of(doc, form, "method"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            (action, method, form_pairs(doc, form, submitter))
        })
        .await?;
        (action, method, pairs, base)
    };
    let target = resolve_url(&base, &action);
    let multipart = read_doc(session, id, |doc| {
        attr_of(doc, form, "enctype").is_some_and(|e| e.eq_ignore_ascii_case("multipart/form-data"))
    })
    .await?;
    let enc = read_doc(session, id, |doc| form_encoding(doc)).await?;
    let mut body = encode_pairs(&pairs, enc);
    if method == "post" && multipart {
        let file_inputs: Vec<(String, usize)> = read_doc(session, id, |doc| {
            form_controls(doc, form)
                .into_iter()
                .filter(|&c| tag_of(doc, c) == "input" && input_type(doc, c) == "file" && !is_disabled(doc, c))
                .filter_map(|c| attr_of(doc, c, "name").filter(|n| !n.is_empty()).map(|n| (n, c)))
                .collect()
        })
        .await?;
        let boundary = format!("----WebFoldFormBoundary{:016x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64));
        let mut out: Vec<u8> = Vec::new();
        for (k, v) in &pairs {
            out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
        }
        for (name, el) in file_inputs {
            let files = {
                let mut engine = session.engine.lock().await;
                crate::cdp::pw::input_file_payloads(&mut engine, id, el)
            };
            if files.is_empty() {
                out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"\"\r\nContent-Type: application/octet-stream\r\n\r\n\r\n").as_bytes());
            }
            for (fname, mime, bytes) in files {
                let mime = if mime.is_empty() { "application/octet-stream".to_string() } else { mime };
                out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{fname}\"\r\nContent-Type: {mime}\r\n\r\n").as_bytes());
                out.extend_from_slice(&bytes);
                out.extend_from_slice(b"\r\n");
            }
        }
        out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        body = String::from_utf8_lossy(&out).into_owned();
        session.page_state(id).net.next_post_type = Some(format!("multipart/form-data; boundary={boundary}"));
    }
    if method == "post" {
        navigate_from_page(session, id, &target, Some(&body), None).await
    } else {
        let no_frag = target.split('#').next().unwrap_or("");
        let no_query = no_frag.split('?').next().unwrap_or("");
        let url = if body.is_empty() {
            no_query.to_string()
        } else {
            format!("{no_query}?{body}")
        };
        navigate_from_page(session, id, &url, None, None).await
    }
}

/// A form submission as an HTTP request, planned from the document alone (no CDP session): what `webfold workflow` sends when a
/// click or a script submits a form (a submit button, `form.submit()`, ASP.NET's `__doPostBack`).
pub(crate) struct Submission {
    /// `get` or `post`.
    pub method: String,
    /// The absolute target; for GET the query string is already part of it.
    pub url: String,
    /// The `application/x-www-form-urlencoded` body of a POST (empty for GET).
    pub body: String,
}

/// Plan the submission of `form` (element index) with `submitter` (a named submit control, if any), resolved against `base`.
/// `multipart/form-data` is not supported here and is refused with a reason.
pub(crate) fn plan_submission(doc: &Document, form: usize, submitter: Option<usize>, base: &str) -> Result<Submission, String> {
    let action = submitter
        .and_then(|s| attr_of(doc, s, "formaction"))
        .or_else(|| attr_of(doc, form, "action"))
        .unwrap_or_default();
    let method = submitter
        .and_then(|s| attr_of(doc, s, "formmethod"))
        .or_else(|| attr_of(doc, form, "method"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    if attr_of(doc, form, "enctype").is_some_and(|e| e.eq_ignore_ascii_case("multipart/form-data")) && method == "post" {
        return Err("multipart/form-data form submission is not supported by workflow".to_string());
    }
    let target = resolve_url(base, &action);
    let body = encode_pairs(&form_pairs(doc, form, submitter), form_encoding(doc));
    if method == "post" {
        Ok(Submission { method: "post".into(), url: target.split('#').next().unwrap_or("").to_string(), body })
    } else {
        let no_frag = target.split('#').next().unwrap_or("");
        let no_query = no_frag.split('?').next().unwrap_or("");
        let url = if body.is_empty() { no_query.to_string() } else { format!("{no_query}?{body}") };
        Ok(Submission { method: "get".into(), url, body: String::new() })
    }
}

/// `code` when it is exactly one call of ASP.NET Web Forms' `__doPostBack('<target>', '<argument>')` (what a `javascript:` pager,
/// sort, row-command or link-button href contains): the two string arguments, unescaped.
pub(crate) fn parse_postback(code: &str) -> Option<(String, String)> {
    let c = code.trim().trim_start_matches("javascript:").trim().trim_end_matches(';').trim();
    let inner = c.strip_prefix("__doPostBack")?.trim_start().strip_prefix('(')?.strip_suffix(')')?;
    let mut args = Vec::new();
    let mut chars = inner.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let quote = chars.next().filter(|q| *q == '\'' || *q == '"')?;
        let mut s = String::new();
        loop {
            match chars.next()? {
                '\\' => match chars.next()? {
                    'n' => s.push('\n'),
                    't' => s.push('\t'),
                    other => s.push(other),
                },
                q if q == quote => break,
                other => s.push(other),
            }
        }
        args.push(s);
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        match chars.next() {
            Some(',') => continue,
            None => break,
            _ => return None,
        }
    }
    (args.len() == 2).then(|| (args.remove(0), args.remove(0)))
}

/// The `__doPostBack('<target>', '<argument>')` call inside `code`, if there is one: an `onchange` such as
/// `javascript:setTimeout('__doPostBack(\\'ctl00$ddl\\',\\'\\')', 0)` carries it with escaped quotes, which are undone first.
pub(crate) fn find_postback(code: &str) -> Option<(String, String)> {
    let plain = code.replace("\\'", "'").replace("\\\"", "\"");
    let start = plain.find("__doPostBack")?;
    let rest = &plain[start..];
    let open = rest.find('(')?;
    let mut quote = None;
    let mut end = None;
    for (i, c) in rest.char_indices().skip(open + 1) {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, ')') => {
                end = Some(i);
                break;
            }
            _ => {}
        }
    }
    parse_postback(&rest[..=end?])
}

/// `idx` when it is a `<form>`, else the form that owns it.
pub(crate) fn form_of(doc: &Document, idx: usize) -> Option<usize> {
    if tag_of(doc, idx) == "form" {
        Some(idx)
    } else {
        owner_form(doc, idx)
    }
}

/// The form a `__doPostBack` submits: the one that carries the `__EVENTTARGET` hidden field (Web Forms renders exactly one, the page's
/// server form), else the form around `from`.
pub(crate) fn postback_form(doc: &Document, from: Option<usize>) -> Option<usize> {
    let by_field = descendants_with_tag(doc, doc.document_element?, &["input"])
        .into_iter()
        .find(|&i| attr_of(doc, i, "name").is_some_and(|n| n == "__EVENTTARGET"))
        .and_then(|i| owner_form(doc, i));
    by_field.or_else(|| from.and_then(|f| owner_form(doc, f)))
}

/// `plan_submission` of `form` after WebForms.js's `__doPostBack(target, argument)` has set the two hidden fields: the form's own
/// controls (viewstate, event validation, the user's values) plus `__EVENTTARGET` and `__EVENTARGUMENT`.
pub(crate) fn plan_postback(doc: &Document, form: usize, base: &str, target: &str, argument: &str) -> Result<Submission, String> {
    let mut pairs = form_pairs(doc, form, None);
    for (name, value) in [("__EVENTTARGET", target), ("__EVENTARGUMENT", argument)] {
        match pairs.iter_mut().find(|(k, _)| k == name) {
            Some(p) => p.1 = value.to_string(),
            None => pairs.push((name.to_string(), value.to_string())),
        }
    }
    let action = attr_of(doc, form, "action").unwrap_or_default();
    let method = attr_of(doc, form, "method").unwrap_or_default().to_ascii_lowercase();
    let url = resolve_url(base, &action);
    let body = encode_pairs(&pairs, form_encoding(doc));
    let url = url.split('#').next().unwrap_or("").to_string();
    if method == "post" {
        Ok(Submission { method: "post".into(), url, body })
    } else {
        let no_query = url.split('?').next().unwrap_or("").to_string();
        Ok(Submission { method: "get".into(), url: format!("{no_query}?{body}"), body: String::new() })
    }
}

/// What activating (clicking) element `idx` does when no script has already asked for a navigation: follow a link, run a
/// `javascript:` link's code, or submit the form of a submit control.
pub(crate) enum ClickDefault {
    Navigate(String),
    RunScript(String),
    Submit(usize, usize),
    Nothing,
}

pub(crate) fn click_default(doc: &Document, idx: usize, base: &str) -> ClickDefault {
    let mut node = Some(idx);
    // a click lands on the control or on something inside a link/button: look at the element and its ancestors
    while let Some(i) = node {
        match tag_of(doc, i).as_str() {
            "a" => {
                let href = attr_of(doc, i, "href").unwrap_or_default();
                let t = href.trim();
                if let Some(code) = t.strip_prefix("javascript:") {
                    return ClickDefault::RunScript(code.to_string());
                }
                if t.is_empty() || t.starts_with('#') {
                    return ClickDefault::Nothing;
                }
                return ClickDefault::Navigate(resolve_url(base, t));
            }
            _ if is_submit_control(doc, i) => {
                return match owner_form(doc, i) {
                    Some(f) => ClickDefault::Submit(f, i),
                    None => ClickDefault::Nothing,
                };
            }
            _ => {}
        }
        node = doc.elements.get(i).and_then(|e| e.node.parent);
    }
    ClickDefault::Nothing
}

/// Is `idx` a submit control (button default type is submit)?
pub(in crate::cdp) fn is_submit_control(doc: &Document, idx: usize) -> bool {
    match tag_of(doc, idx).as_str() {
        "button" => attr_of(doc, idx, "type").map_or(true, |t| t.eq_ignore_ascii_case("submit")),
        "input" => matches!(input_type(doc, idx).as_str(), "submit" | "image"),
        _ => false,
    }
}

/// Implicit submission (Enter in a text field): click the form's first submit button, or
/// submit the form directly when it has only one text field.
pub(in crate::cdp) async fn implicit_submit(
    session: &mut Session,
    id: u64,
    field: usize,
) -> Result<(), (i64, String)> {
    let plan = read_doc(session, id, |doc| {
        let form = owner_form(doc, field)?;
        let controls = form_controls(doc, form);
        let submit = controls
            .iter()
            .copied()
            .find(|&c| is_submit_control(doc, c));
        let text_fields = controls
            .iter()
            .filter(|&&c| {
                tag_of(doc, c) == "input"
                    && matches!(
                        input_type(doc, c).as_str(),
                        "text" | "search" | "email" | "url" | "tel" | "password" | "number"
                    )
            })
            .count();
        Some((form, submit, text_fields))
    })
    .await?;
    let Some((form, submit, text_fields)) = plan else {
        return Ok(());
    };
    match submit {
        Some(s) => {
            let disabled = read_doc(session, id, |d| is_disabled(d, s)).await?;
            if !disabled {
                fire(session, id, s, "click", true, Vec::new()).await?;
                submit_form(session, id, form, Some(s)).await?;
            }
        }
        None if text_fields <= 1 => submit_form(session, id, form, None).await?,
        None => {}
    }
    Ok(())
}

/// Activate `target` as a click would (without dispatching the click event itself).
pub(in crate::cdp) async fn click_default_action(
    session: &mut Session,
    id: u64,
    target: usize,
) -> Result<(), (i64, String)> {
    #[derive(Debug)]
    enum Plan {
        Navigate(String, Option<String>),
        Checkbox(usize),
        Radio(usize),
        Option(usize, usize),
        Details(usize),
        File(usize),
        Submit(usize, usize),
        LabelFor(usize),
        Nothing,
    }
    let plan = read_doc(session, id, |doc| {
        for i in ancestors_or_self(doc, target) {
            let tag = tag_of(doc, i);
            match tag.as_str() {
                "a" | "area" => {
                    if let Some(h) = attr_of(doc, i, "href") {
                        return Plan::Navigate(h, attr_of(doc, i, "download"));
                    }
                }
                "input" => {
                    if is_disabled(doc, i) {
                        return Plan::Nothing;
                    }
                    return match input_type(doc, i).as_str() {
                        "checkbox" => Plan::Checkbox(i),
                        "radio" => Plan::Radio(i),
                        "file" => Plan::File(i),
                        "submit" | "image" => {
                            owner_form(doc, i).map_or(Plan::Nothing, |f| Plan::Submit(f, i))
                        }
                        _ => Plan::Nothing,
                    };
                }
                "button" => {
                    if is_disabled(doc, i) {
                        return Plan::Nothing;
                    }
                    return if is_submit_control(doc, i) {
                        owner_form(doc, i).map_or(Plan::Nothing, |f| Plan::Submit(f, i))
                    } else {
                        Plan::Nothing
                    };
                }
                "option" => {
                    let select = ancestors_or_self(doc, i)
                        .into_iter()
                        .find(|&s| tag_of(doc, s) == "select");
                    if let Some(s) = select {
                        if !is_disabled(doc, s) && !is_disabled(doc, i) {
                            return Plan::Option(s, i);
                        }
                    }
                    return Plan::Nothing;
                }
                "summary" => {
                    if let Some(d) = doc
                        .elements
                        .get(i)
                        .and_then(|e| e.node.parent)
                        .filter(|&p| tag_of(doc, p) == "details")
                    {
                        return Plan::Details(d);
                    }
                }
                "label" => {
                    // the control a label activates, unless the click already landed on one
                    let control = attr_of(doc, i, "for")
                        .and_then(|f| doc.get_element_by_id(&f))
                        .or_else(|| {
                            descendants_with_tag(doc, i, &["input", "select", "textarea", "button"])
                                .into_iter()
                                .next()
                        });
                    if let Some(c) = control {
                        if c != target {
                            return Plan::LabelFor(c);
                        }
                    }
                    return Plan::Nothing;
                }
                _ => {}
            }
        }
        Plan::Nothing
    })
    .await?;
    match plan {
        Plan::Navigate(href, download) => {
            let base = session_url(session, id).await;
            let url = resolve_url(&base, &href);
            let strip = |u: &str| u.split('#').next().unwrap_or("").to_string();
            if download.is_none() && url.contains('#') && strip(&url) == strip(&base) && url != base {
                let mut engine = session.engine.lock().await;
                crate::cdp::pw::fragment_navigation(&mut engine, id, &base, &url);
                return Ok(());
            }
            let download = download.map(|name| DownloadAttr {
                honoured: download_attr_honoured(&base, &url),
                name,
            });
            navigate_from_page(session, id, &url, None, download).await?;
        }
        Plan::Checkbox(i) => {
            write_doc(session, id, |doc| {
                if let Some(e) = doc.elements.get_mut(i) {
                    if e.attr("checked").is_some() {
                        e.remove_attr("checked");
                    } else {
                        e.set_attr("checked", "");
                    }
                }
            })
            .await?;
            announce_change(session, id, i).await?;
        }
        Plan::Radio(i) => {
            let was = read_doc(session, id, |d| attr_of(d, i, "checked").is_some()).await?;
            if !was {
                write_doc(session, id, |doc| {
                    let name = attr_of(doc, i, "name").filter(|n| !n.is_empty());
                    let form = owner_form(doc, i);
                    if let Some(name) = name {
                        let root = doc.document_element.unwrap_or(0);
                        for r in descendants_with_tag(doc, root, &["input"]) {
                            if r != i
                                && input_type(doc, r) == "radio"
                                && attr_of(doc, r, "name").as_deref() == Some(name.as_str())
                                && owner_form(doc, r) == form
                            {
                                if let Some(e) = doc.elements.get_mut(r) {
                                    e.remove_attr("checked");
                                }
                            }
                        }
                    }
                    if let Some(e) = doc.elements.get_mut(i) {
                        e.set_attr("checked", "");
                    }
                })
                .await?;
                announce_change(session, id, i).await?;
            }
        }
        Plan::Option(select, option) => {
            if select_option(session, id, select, option).await? {
                announce_change(session, id, select).await?;
            }
        }
        Plan::Details(d) => {
            write_doc(session, id, |doc| {
                if let Some(e) = doc.elements.get_mut(d) {
                    if e.attr("open").is_some() {
                        e.remove_attr("open");
                    } else {
                        e.set_attr("open", "");
                    }
                }
            })
            .await?;
        }
        Plan::File(i) => {
            if session.page_state(id).intercept_file_chooser {
                let multiple =
                    read_doc(session, id, |d| attr_of(d, i, "multiple").is_some()).await?;
                let node = session.nodes.id_for(id, NodeRef::Element(i));
                session.emit_event(
                    "Page.fileChooserOpened",
                    json!({"frameId": id.to_string(), "mode": if multiple { "selectMultiple" } else { "selectSingle" }, "backendNodeId": node}),
                );
            }
        }
        Plan::Submit(form, submitter) => submit_form(session, id, form, Some(submitter)).await?,
        Plan::LabelFor(c) => {
            fire(session, id, c, "click", true, Vec::new()).await?;
            Box::pin(click_default_action(session, id, c)).await?;
        }
        Plan::Nothing => {}
    }
    Ok(())
}

/// Select `option` in `select` (deselecting others unless `multiple`). Returns whether the
/// selection changed.
pub(in crate::cdp) async fn select_option(
    session: &Session,
    id: u64,
    select: usize,
    option: usize,
) -> Result<bool, (i64, String)> {
    write_doc(session, id, |doc| {
        let multiple = attr_of(doc, select, "multiple").is_some();
        let opts = crate::engine::select_options(doc, select);
        let before: Vec<bool> = opts
            .iter()
            .map(|&o| attr_of(doc, o, "selected").is_some())
            .collect();
        let first_default = before.iter().all(|b| !b);
        for &o in &opts {
            if let Some(e) = doc.elements.get_mut(o) {
                if o == option {
                    if multiple && e.attr("selected").is_some() {
                        e.remove_attr("selected");
                    } else {
                        e.set_attr("selected", "");
                    }
                } else if !multiple {
                    e.remove_attr("selected");
                }
            }
        }
        let after: Vec<bool> = opts
            .iter()
            .map(|&o| attr_of(doc, o, "selected").is_some())
            .collect();
        // choosing the option that was already the implicit default is not a change
        !(after == before || (first_default && opts.first() == Some(&option) && !multiple))
    })
    .await
}


#[cfg(test)]
mod tests {
    use super::{download_attr_honoured, resolve_url};

    #[test]
    fn resolves_links_like_a_browser() {
        let base = "https://a.test/dir/page.html?x=1#top";
        for (href, want) in [
            ("https://b.test/z", "https://b.test/z"),
            ("//c.test/q", "https://c.test/q"),
            ("/root", "https://a.test/root"),
            ("other.html", "https://a.test/dir/other.html"),
            ("../up.html", "https://a.test/up.html"),
            ("./same.html?y=2#f", "https://a.test/dir/same.html?y=2#f"),
            ("?q=1", "https://a.test/dir/page.html?q=1"),
            ("#frag", "https://a.test/dir/page.html?x=1#frag"),
            ("", base),
            ("mailto:me@x.test", "mailto:me@x.test"),
            ("about:blank", "about:blank"),
            ("sub/", "https://a.test/dir/sub/"),
        ] {
            assert_eq!(resolve_url(base, href), want, "href {href:?}");
        }
        assert_eq!(resolve_url("https://a.test", "x"), "https://a.test/x");
    }

    #[test]
    fn download_attribute_is_honoured_for_same_origin_and_data_not_blob() {
        let page = "https://a.test/dir/index.html";
        assert!(download_attr_honoured(page, "https://a.test/report.txt"));
        assert!(download_attr_honoured(page, "https://a.test:443/x?y#z"));
        assert!(!download_attr_honoured(page, "https://b.test/report.txt"));
        assert!(!download_attr_honoured(page, "http://a.test/report.txt"));
        assert!(!download_attr_honoured(
            page,
            "https://a.test:8443/report.txt"
        ));
        assert!(download_attr_honoured(page, "data:text/plain,hi"));
        // No blob store backs a `blob:` URL, so its attribute is not claimed as honoured.
        assert!(!download_attr_honoured(page, "blob:https://a.test/uuid"));
        assert!(!download_attr_honoured("about:blank", "https://a.test/x"));
        assert!(!download_attr_honoured("", "https://a.test/x"));
    }
}
