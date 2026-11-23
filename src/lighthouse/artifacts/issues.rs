//! What the page reported about itself: console messages, back/forward-cache blockers, the
//! inspector issues webfold can infer from its facts, and the WebMCP tools and forms.

use super::context::{gap, header_values, is_first_party, registrable_domain, url_key, Ctx};
use super::{
    BfCacheFailure, ConsoleMessage, InspectorIssues, IssueEntry, NetworkRequest, WebMcp,
    WebMcpForm, WebMcpTool,
};

/// Console calls and uncaught exceptions the engine recorded, then the failed script loads.
pub(super) fn console_messages(cx: &Ctx<'_>, gaps: &mut Vec<String>) -> Vec<ConsoleMessage> {
    let Some(render) = cx.render else {
        gap(
            gaps,
            "ConsoleMessages",
            "the page was not rendered, so no console call or script error was recorded",
        );
        return Vec::new();
    };
    gap(
        gaps,
        "ConsoleMessages",
        "the runtime reports no line numbers for console calls",
    );
    let mut out: Vec<ConsoleMessage> = render
        .console_entries
        .iter()
        .map(|e| ConsoleMessage {
            level: e.level.clone(),
            source: e.source.clone(),
            text: e.text.clone(),
            url: e.url.clone(),
            line: e.line,
        })
        .collect();
    for (url, status) in &render.failed_scripts {
        out.push(ConsoleMessage {
            level: "error".to_string(),
            source: "network".to_string(),
            text: format!("Failed to load script: status {status}"),
            url: Some(url.clone()),
            line: None,
        });
    }
    out
}

/// Back/forward-cache blockers the page's facts show: an unload handler on `body` or `html`, and a
/// document answered with `Cache-Control: no-store`.
pub(super) fn bf_cache_failures(cx: &Ctx<'_>, gaps: &mut Vec<String>) -> Vec<BfCacheFailure> {
    let mut out = Vec::new();
    match cx.render {
        Some(r) => {
            if r.unload_listener {
                out.push(BfCacheFailure {
                    reason: "UnloadHandlerExistsInMainFrame".to_string(),
                    kind: "PageSupportNeeded",
                    explanation: "The page declares an unload handler on body or html, which blocks the back/forward cache.".to_string(),
                });
            }
            gap(
                gaps,
                "BFCacheFailures",
                "unload handlers added with addEventListener are not visible to the engine",
            );
        }
        None => gap(
            gaps,
            "BFCacheFailures",
            "the page was not rendered, so unload handlers are not known",
        ),
    }
    let no_store = header_values(&cx.page.headers, "cache-control")
        .iter()
        .any(|v| v.to_ascii_lowercase().contains("no-store"));
    if no_store {
        out.push(BfCacheFailure {
            reason: "MainResourceHasCacheControlNoStore".to_string(),
            kind: "PageSupportNeeded",
            explanation: "The document is served with Cache-Control: no-store, so the browser may not keep it in the back/forward cache.".to_string(),
        });
    }
    gap(
        gaps,
        "BFCacheFailures",
        "open connections, in-flight requests and other blockers are not observed",
    );
    out
}

/// The inspector issues webfold infers from its facts. Each class names what it read; no cookie
/// value is ever copied into an entry.
pub(super) fn inspector_issues(
    cx: &Ctx<'_>,
    requests: &[NetworkRequest],
    gaps: &mut Vec<String>,
) -> InspectorIssues {
    let main = cx.main_url().to_string();
    let mut out = InspectorIssues::default();
    mixed_content(cx, requests, &mut out);
    cookies(cx, requests, &main, &mut out);
    csp(cx, &main, &mut out);
    if let Some(r) = cx.render {
        for api in &r.deprecated_apis {
            out.deprecation
                .push(entry("DeprecatedApi", None, api.clone()));
        }
    }
    let quirks = match cx.layout.and_then(|l| l.doctype.as_ref()) {
        Some(d) => d.quirks_mode,
        None => !cx
            .page
            .html
            .trim_start()
            .to_ascii_lowercase()
            .starts_with("<!doctype"),
    };
    if quirks {
        out.quirks_mode.push(entry(
            "QuirksMode",
            Some(cx.main_url()),
            "the document is rendered in quirks mode".to_string(),
        ));
    }
    blocked_and_cors(cx, requests, &main, &mut out);
    gap(
        gaps,
        "InspectorIssues",
        "heavy ad frames are not detected, so heavy_ad stays empty",
    );
    gap(
        gaps,
        "InspectorIssues",
        "CORS failures of script fetches need their response, which is not held",
    );
    out
}

fn entry(kind: &str, url: Option<&str>, detail: String) -> IssueEntry {
    IssueEntry {
        kind: kind.to_string(),
        url: url.map(str::to_string),
        detail,
        ..IssueEntry::default()
    }
}

fn mixed_content(cx: &Ctx<'_>, requests: &[NetworkRequest], out: &mut InspectorIssues) {
    if !cx.is_https() {
        return;
    }
    for r in requests
        .iter()
        .filter(|r| r.url.starts_with("http://") && r.initiator_type != "redirect")
    {
        let kind = match r.resource_type {
            super::ResourceType::Image | super::ResourceType::Media => "MixedContentPassive",
            _ => "MixedContentActive",
        };
        out.mixed_content.push(entry(
            kind,
            Some(&r.url),
            format!(
                "an insecure {} request on an https page",
                r.resource_type.as_str()
            ),
        ));
    }
}

/// A parsed `Set-Cookie`: its name, its domain and path, and the attributes that matter. Only
/// the name and attributes are read; the value is never stored.
struct CookieFacts {
    name: String,
    domain: Option<String>,
    path: Option<String>,
    samesite: Option<String>,
    secure: bool,
}

fn parse_cookie(set_cookie: &str) -> CookieFacts {
    let mut parts = set_cookie.split(';').map(str::trim);
    let name = parts
        .next()
        .and_then(|first| first.split_once('=').map(|(n, _)| n.trim().to_string()))
        .unwrap_or_default();
    let mut facts = CookieFacts {
        name,
        domain: None,
        path: None,
        samesite: None,
        secure: false,
    };
    for attr in parts {
        let (key, value) = attr.split_once('=').unwrap_or((attr, ""));
        match key.trim().to_ascii_lowercase().as_str() {
            "domain" => facts.domain = Some(value.trim().trim_start_matches('.').to_string()),
            "path" => facts.path = Some(value.trim().to_string()),
            "samesite" => facts.samesite = Some(value.trim().to_ascii_lowercase()),
            "secure" => facts.secure = true,
            _ => {}
        }
    }
    facts
}

fn cookies(cx: &Ctx<'_>, requests: &[NetworkRequest], main: &str, out: &mut InspectorIssues) {
    let main_host = super::context::host_of(main).unwrap_or_default();
    let main_site = registrable_domain(&main_host);
    // The document's own cookies come unredacted from the crawl; its name and attributes are read.
    let mut all: Vec<(String, String, bool)> = cx
        .page
        .headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
        .map(|(_, v)| (v.clone(), main.to_string(), true))
        .collect();
    // Subresource cookies come redacted from the asset probe; they belong to the asset's host.
    for r in requests.iter().filter(|r| !r.first_party) {
        if let Some(asset) = cx
            .linkscan
            .assets
            .iter()
            .find(|a| url_key(&a.url) == url_key(&r.url))
        {
            for c in &asset.set_cookie {
                all.push((c.clone(), r.url.clone(), false));
            }
        }
    }
    for (raw, source, first_party_doc) in all {
        let c = parse_cookie(&raw);
        let cookie_domain = c
            .domain
            .clone()
            .or_else(|| super::context::host_of(&source));
        let domain_is_third = cookie_domain
            .as_deref()
            .is_some_and(|d| registrable_domain(d) != main_site);
        let third_party = domain_is_third || (!first_party_doc && !is_first_party(&source, main));
        let mk = |kind: &str, detail: String| IssueEntry {
            kind: kind.to_string(),
            url: Some(source.clone()),
            detail,
            cookie_name: Some(c.name.clone()),
            cookie_domain: cookie_domain.clone(),
            cookie_path: c.path.clone(),
            ..IssueEntry::default()
        };
        match c.samesite.as_deref() {
            None => out.cookie.push(mk(
                "CookieWithoutSameSite",
                "the cookie has no SameSite attribute; browsers treat it as Lax".to_string(),
            )),
            Some("none") if !c.secure => out.cookie.push(mk(
                "SameSiteNoneWithoutSecure",
                "SameSite=None without Secure is rejected by browsers".to_string(),
            )),
            _ => {}
        }
        if third_party {
            out.third_party_cookies.push(mk(
                "ThirdPartyCookie",
                "the cookie is set for a domain other than the page's".to_string(),
            ));
        }
    }
}

/// Inline scripts the page's `script-src` (or `default-src`) would block: no `'unsafe-inline'`
/// and no nonce or hash in the directive. Inferred from the header and the markup.
fn csp(cx: &Ctx<'_>, main: &str, out: &mut InspectorIssues) {
    let Some(policy) = header_values(&cx.page.headers, "content-security-policy")
        .first()
        .map(|s| s.to_string())
    else {
        return;
    };
    let directive = policy
        .split(';')
        .map(str::trim)
        .find(|d| d.starts_with("script-src ") || d.starts_with("default-src "));
    let Some(directive) = directive else {
        return;
    };
    let tokens: Vec<&str> = directive.split_whitespace().skip(1).collect();
    let allows_inline = tokens.iter().any(|t| *t == "'unsafe-inline'")
        || tokens
            .iter()
            .any(|t| t.starts_with("'nonce-") || t.starts_with("'sha"));
    if allows_inline {
        return;
    }
    for _ in super::scripts::script_list(cx).iter().filter(|s| s.inline) {
        out.content_security_policy.push(entry(
            "InlineScriptBlocked",
            Some(main),
            "an inline script is blocked by the page's script-src policy (inferred from the header)".to_string(),
        ));
    }
}

/// Blocked-by-response (a cross-origin resource policy that refuses the request) and CORS (a
/// cross-origin subresource requested with `crossorigin` and answered without an allow-origin).
fn blocked_and_cors(
    cx: &Ctx<'_>,
    requests: &[NetworkRequest],
    main: &str,
    out: &mut InspectorIssues,
) {
    for r in requests.iter().filter(|r| !r.first_party && !r.failed) {
        let corp = header_values(&r.response_headers, "cross-origin-resource-policy")
            .first()
            .map(|v| v.trim().to_ascii_lowercase());
        if matches!(corp.as_deref(), Some("same-origin") | Some("same-site")) {
            out.blocked_by_response.push(entry(
                "CorpBlocked",
                Some(&r.url),
                format!(
                    "cross-origin-resource-policy {} refuses this cross-origin request from {main}",
                    corp.unwrap_or_default()
                ),
            ));
        }
        let asset = cx
            .linkscan
            .assets
            .iter()
            .find(|a| url_key(&a.url) == url_key(&r.url));
        if let Some(a) = asset {
            let anonymous = a.crossorigin.is_some();
            let allowed = header_values(&a.headers, "access-control-allow-origin");
            if anonymous && (200..300).contains(&a.status) && allowed.is_empty() {
                out.cors.push(entry(
                    "CorsMissingAllowOrigin",
                    Some(&r.url),
                    "a cross-origin request with crossorigin and no access-control-allow-origin header".to_string(),
                ));
            }
        }
    }
}

/// The WebMCP tools registered by script, the tools declared on forms, and the schema problems
/// of the registered input schemas.
pub(super) fn web_mcp(cx: &Ctx<'_>, gaps: &mut Vec<String>) -> WebMcp {
    let mut tools: Vec<WebMcpTool> = Vec::new();
    let mut schema_issues: Vec<IssueEntry> = Vec::new();
    let is_supported = cx.render.is_some();
    match cx.render {
        Some(r) => {
            for t in &r.webmcp_tools {
                let schema = t
                    .input_schema_json
                    .as_deref()
                    .map(|j| serde_json::from_str::<serde_json::Value>(j));
                let input_schema = match &schema {
                    Some(Ok(v)) => Some(v.clone()),
                    _ => None,
                };
                match &schema {
                    Some(Err(e)) => schema_issues.push(IssueEntry {
                        kind: "InvalidInputSchema".to_string(),
                        url: Some(cx.main_url().to_string()),
                        detail: format!(
                            "tool {} has an input schema that is not valid JSON: {e}",
                            t.name
                        ),
                        ..IssueEntry::default()
                    }),
                    Some(Ok(v)) if !v.is_object() => schema_issues.push(IssueEntry {
                        kind: "InputSchemaNotObject".to_string(),
                        url: Some(cx.main_url().to_string()),
                        detail: format!(
                            "tool {} has an input schema that is not a JSON object",
                            t.name
                        ),
                        ..IssueEntry::default()
                    }),
                    _ => {}
                }
                tools.push(WebMcpTool {
                    name: t.name.clone(),
                    description: t.description.clone(),
                    input_schema,
                    source: "script",
                    selector: None,
                });
            }
        }
        None => gap(
            gaps,
            "WebMcpSchemaIssues",
            "the page was not rendered, so script-registered tools and their schemas are not known",
        ),
    }
    let mut forms = Vec::new();
    match cx.layout {
        Some(layout) => {
            for f in &layout.forms {
                if let Some(name) = &f.tool_name {
                    tools.push(WebMcpTool {
                        name: name.clone(),
                        description: f.tool_description.clone(),
                        input_schema: None,
                        source: "form",
                        selector: Some(f.selector.clone()),
                    });
                }
                forms.push(WebMcpForm {
                    selector: f.selector.clone(),
                    snippet: f.snippet.clone(),
                    tool_name: f.tool_name.clone(),
                    tool_description: f.tool_description.clone(),
                    field_count: f.field_count,
                });
            }
        }
        None => gap(
            gaps,
            "WebMCP",
            "the layout collector did not run, so forms and their declared tools are not known",
        ),
    }
    WebMcp {
        tools,
        is_supported,
        schema_issues,
        forms,
    }
}
