//! Content rules: 1.1.1, 1.3.1, 1.3.5, 2.4.2, 2.4.4, 2.4.6, 2.5.3, 3.1.1, 3.3.2, 4.1.1.
//!
//! Each rule is a pure function of the [`AuditCx`] (document + computed styles); nothing here
//! mutates or reads global state. The determinism of every finding is stated on the finding.

use super::accname::{is_labelable, NameSource};
use super::finding::{A11yFinding, AuditCx, Confidence, Level, Severity};
use crate::dom::ChildRef;
use std::collections::HashMap;

use Confidence::{Advisory, Deterministic};

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Lowercase, punctuation to spaces, whitespace collapsed (for label/name comparisons).
fn normalize_label(s: &str) -> String {
    let mapped: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_lowercase().next().unwrap_or(c)
            } else {
                ' '
            }
        })
        .collect();
    collapse(&mapped)
}

fn explicit_role(cx: &AuditCx<'_>, el: usize) -> Option<String> {
    cx.attr(el, "role")
        .and_then(|r| r.split_whitespace().next())
        .map(|r| r.to_ascii_lowercase())
}

fn is_presentational(cx: &AuditCx<'_>, el: usize) -> bool {
    matches!(
        explicit_role(cx, el).as_deref(),
        Some("presentation" | "none")
    )
}

/// Elements whose problems a user could actually meet: rendered and not aria-hidden.
fn in_scope(cx: &AuditCx<'_>, el: usize) -> bool {
    cx.is_rendered(el) && !cx.is_aria_hidden(el)
}

// ── 1.1.1 Non-text Content ──────────────────────────────────────────────────────────────

const NON_TEXT: (&str, &str, Level) = ("non-text-content", "1.1.1", Level::A);

fn looks_like_filename(alt: &str) -> bool {
    let a = alt.trim().to_ascii_lowercase();
    let has_ext = [".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".bmp"]
        .iter()
        .any(|e| a.ends_with(e));
    if has_ext && !a.contains(' ') {
        return true;
    }
    let stem = a.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-' || c == '_' || c == ' ');
    matches!(
        stem,
        "img" | "image" | "photo" | "picture" | "dsc" | "screenshot" | "untitled" | "graphic"
    ) && stem != a
        || matches!(
            a.as_str(),
            "image" | "photo" | "picture" | "graphic" | "icon" | "img"
        )
}

/// SC 1.1.1: text alternatives for images, image inputs, image-map areas, `role=img`, `object`
/// and `canvas`. Decorative images (`alt=""`, `role=presentation|none`, `aria-hidden`) are
/// exempt. Missing alternatives are deterministic; judging alt-text *quality* (file-name
/// alternatives, over-long text, decorative images carrying a name) is advisory.
pub fn non_text_content(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !in_scope(cx, el) {
            continue;
        }
        let tag = cx.tag(el);
        let name = cx.name(el);
        let role = explicit_role(cx, el);
        match tag.as_str() {
            "img" => {
                if is_presentational(cx, el) {
                    continue;
                }
                match cx.attr(el, "alt") {
                    None if name.is_empty() => out.push(cx.finding(
                        NON_TEXT,
                        Severity::Critical,
                        Deterministic,
                        Some(el),
                        "Image has no alt attribute and no other text alternative",
                        format!("src={}", cx.attr(el, "src").unwrap_or("")),
                    )),
                    None => {}
                    Some(alt) if alt.trim().is_empty() => {
                        if cx.has_attr(el, "aria-label")
                            || cx.has_attr(el, "aria-labelledby")
                            || cx.has_attr(el, "title")
                        {
                            out.push(cx.finding(
                                NON_TEXT,
                                Severity::Minor,
                                Advisory,
                                Some(el),
                                "Decorative image (alt=\"\") also carries a name attribute",
                                "alt=\"\" with aria-label/aria-labelledby/title",
                            ));
                        }
                    }
                    Some(alt) => {
                        if looks_like_filename(alt) {
                            out.push(cx.finding(
                                NON_TEXT,
                                Severity::Moderate,
                                Advisory,
                                Some(el),
                                "Image alt text looks like a file name or placeholder",
                                format!("alt={alt}"),
                            ));
                        } else if alt.chars().count() > 150 {
                            out.push(cx.finding(
                                NON_TEXT,
                                Severity::Minor,
                                Advisory,
                                Some(el),
                                "Image alt text is longer than 150 characters",
                                format!("alt_length={}", alt.chars().count()),
                            ));
                        }
                    }
                }
            }
            "input" if cx.attr_lower(el, "type").as_deref() == Some("image") => {
                if name.is_empty() {
                    out.push(cx.finding(
                        NON_TEXT,
                        Severity::Critical,
                        Deterministic,
                        Some(el),
                        "Image button has no alt text",
                        "input[type=image] without alt/aria-label/title",
                    ));
                }
            }
            "area" if cx.has_attr(el, "href") && name.is_empty() => out.push(cx.finding(
                NON_TEXT,
                Severity::Critical,
                Deterministic,
                Some(el),
                "Image map area has no alt text",
                format!("href={}", cx.attr(el, "href").unwrap_or("")),
            )),
            "object" | "canvas" if name.is_empty() && cx.own_text(el).is_empty() => {
                out.push(cx.finding(
                    NON_TEXT,
                    Severity::Serious,
                    Advisory,
                    Some(el),
                    format!("<{tag}> has no text alternative or fallback content"),
                    "no aria-label/title and no fallback text",
                ))
            }
            _ => {
                if role.as_deref() == Some("img") && name.is_empty() {
                    out.push(cx.finding(
                        NON_TEXT,
                        Severity::Serious,
                        Deterministic,
                        Some(el),
                        format!("<{tag}> with role=img has no accessible name"),
                        "role=img without aria-label/aria-labelledby/title",
                    ));
                }
            }
        }
    }
    out
}

// ── 1.3.1 Info and Relationships ────────────────────────────────────────────────────────

const INFO_REL: (&str, &str, Level) = ("info-relationships", "1.3.1", Level::A);

fn heading_level(cx: &AuditCx<'_>, el: usize) -> Option<u32> {
    let tag = cx.tag(el);
    if let Some(n) = tag
        .strip_prefix('h')
        .and_then(|d| d.parse::<u32>().ok())
        .filter(|n| (1..=6).contains(n))
    {
        if explicit_role(cx, el).is_none() {
            return Some(n);
        }
    }
    if explicit_role(cx, el).as_deref() == Some("heading") {
        return cx
            .attr(el, "aria-level")
            .and_then(|v| v.trim().parse().ok())
            .or(Some(2));
    }
    None
}

/// SC 1.3.1: heading order (advisory), list and definition-list structure, table headers,
/// `label`/control association and radio groups. Structural violations of the HTML content
/// model (stray `li`, wrong `ul` children, dangling `headers`/`for`) are deterministic; whether a
/// table is a data table, whether a skipped heading level matters, and whether a radio group
/// needs a group label are judgement calls and therefore advisory.
pub fn info_relationships(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    let mut prev_level: Option<u32> = None;
    let doc = cx.doc;
    let mut radios: HashMap<String, Vec<usize>> = HashMap::new();
    for &el in cx.elements() {
        if !in_scope(cx, el) {
            continue;
        }
        let tag = cx.tag(el);
        if let Some(level) = heading_level(cx, el) {
            if let Some(prev) = prev_level {
                if level > prev + 1 {
                    out.push(cx.finding(
                        INFO_REL,
                        Severity::Moderate,
                        Advisory,
                        Some(el),
                        format!("Heading level skipped from h{prev} to h{level}"),
                        format!("previous_level={prev} level={level}"),
                    ));
                }
            }
            prev_level = Some(level);
        }
        match tag.as_str() {
            "li" => {
                let parent_ok = cx.parent(el).is_some_and(|p| {
                    matches!(cx.tag(p).as_str(), "ul" | "ol" | "menu")
                        || explicit_role(cx, p).as_deref() == Some("list")
                }) || explicit_role(cx, el).is_some();
                if !parent_ok {
                    out.push(cx.finding(
                        INFO_REL,
                        Severity::Serious,
                        Deterministic,
                        Some(el),
                        "<li> is not contained in <ul>, <ol> or <menu>",
                        format!(
                            "parent={}",
                            cx.parent(el).map(|p| cx.tag(p)).unwrap_or_default()
                        ),
                    ));
                }
            }
            "ul" | "ol" if explicit_role(cx, el).is_none() => {
                for c in &doc.elements[el].node.children {
                    if let ChildRef::Element(ci) = c {
                        let ct = cx.tag(*ci);
                        if !matches!(ct.as_str(), "li" | "script" | "template")
                            && explicit_role(cx, *ci).as_deref() != Some("listitem")
                        {
                            out.push(cx.finding(
                                INFO_REL,
                                Severity::Serious,
                                Deterministic,
                                Some(*ci),
                                format!("<{tag}> has a <{ct}> child that is not an <li>"),
                                format!("list={} child={ct}", cx.selector(el)),
                            ));
                        }
                    }
                }
            }
            "dt" | "dd" => {
                let parent_dl = cx.parent(el).is_some_and(|p| {
                    cx.tag(p) == "dl"
                        || (cx.tag(p) == "div" && cx.parent(p).is_some_and(|g| cx.tag(g) == "dl"))
                });
                if !parent_dl {
                    out.push(cx.finding(
                        INFO_REL,
                        Severity::Serious,
                        Deterministic,
                        Some(el),
                        format!("<{tag}> is not contained in a <dl>"),
                        "",
                    ));
                }
            }
            "table" if !is_presentational(cx, el) => {
                let mut th = 0usize;
                let mut rows = 0usize;
                let mut max_cols = 0usize;
                let mut header_ids_missing = Vec::new();
                let mut bad_scope = Vec::new();
                doc.walk_children(
                    el,
                    &mut |i, e| match e.tag_name.to_ascii_lowercase().as_str() {
                        "th" => {
                            th += 1;
                            if let Some(s) = e.attr("scope") {
                                if !matches!(
                                    s.trim().to_ascii_lowercase().as_str(),
                                    "row" | "col" | "rowgroup" | "colgroup" | "auto"
                                ) {
                                    bad_scope.push((i, s.to_string()));
                                }
                            }
                        }
                        "tr" => {
                            rows += 1;
                            let cols = e
                                .node
                                .children
                                .iter()
                                .filter(|c| matches!(c, ChildRef::Element(_)))
                                .count();
                            max_cols = max_cols.max(cols);
                        }
                        "td" => {
                            if let Some(h) = e.attr("headers") {
                                for id in h.split_whitespace() {
                                    if doc.get_element_by_id(id).is_none() {
                                        header_ids_missing.push((i, id.to_string()));
                                    }
                                }
                            }
                        }
                        _ => {}
                    },
                );
                if th == 0 && rows >= 2 && max_cols >= 2 {
                    out.push(cx.finding(
                        INFO_REL,
                        Severity::Moderate,
                        Advisory,
                        Some(el),
                        "Table looks like a data table but has no header cells (<th>)",
                        format!("rows={rows} columns={max_cols} th=0"),
                    ));
                }
                for (i, id) in header_ids_missing {
                    out.push(cx.finding(
                        INFO_REL,
                        Severity::Serious,
                        Deterministic,
                        Some(i),
                        "headers= references an id that does not exist",
                        format!("missing_id={id}"),
                    ));
                }
                for (i, s) in bad_scope {
                    out.push(cx.finding(
                        INFO_REL,
                        Severity::Moderate,
                        Deterministic,
                        Some(i),
                        "th scope= has an invalid value",
                        format!("scope={s}"),
                    ));
                }
            }
            "label" => {
                if let Some(f) = cx.attr(el, "for") {
                    match doc.get_element_by_id(f) {
                        None => out.push(cx.finding(
                            INFO_REL,
                            Severity::Serious,
                            Deterministic,
                            Some(el),
                            "<label for> references an id that does not exist",
                            format!("for={f}"),
                        )),
                        Some(t) if !is_labelable(doc, t) => out.push(cx.finding(
                            INFO_REL,
                            Severity::Moderate,
                            Deterministic,
                            Some(el),
                            "<label for> references an element that cannot be labelled",
                            format!("for={f} target=<{}>", cx.tag(t)),
                        )),
                        Some(_) => {}
                    }
                }
            }
            "fieldset" if cx.name(el).is_empty() => out.push(cx.finding(
                INFO_REL,
                Severity::Minor,
                Advisory,
                Some(el),
                "<fieldset> has no <legend> or other name",
                "",
            )),
            "input" if cx.attr_lower(el, "type").as_deref() == Some("radio") => {
                if let Some(n) = cx.attr(el, "name").filter(|n| !n.is_empty()) {
                    radios.entry(n.to_string()).or_default().push(el);
                }
            }
            _ => {}
        }
    }
    let mut groups: Vec<(String, Vec<usize>)> = radios.into_iter().collect();
    groups.sort_by_key(|(_, v)| v[0]);
    for (name, members) in groups {
        if members.len() < 2 {
            continue;
        }
        let grouped = |m: usize| {
            let mut cur = cx.parent(m);
            while let Some(p) = cur {
                if cx.tag(p) == "fieldset"
                    || matches!(
                        explicit_role(cx, p).as_deref(),
                        Some("group" | "radiogroup")
                    )
                {
                    return true;
                }
                cur = cx.parent(p);
            }
            false
        };
        if !members.iter().all(|&m| grouped(m)) {
            out.push(cx.finding(
                INFO_REL,
                Severity::Moderate,
                Advisory,
                Some(members[0]),
                "Radio buttons with the same name are not grouped with a fieldset or role=group",
                format!("name={name} members={}", members.len()),
            ));
        }
    }
    out
}

// ── 1.3.5 Identify Input Purpose ────────────────────────────────────────────────────────

const INPUT_PURPOSE: (&str, &str, Level) = ("identify-input-purpose", "1.3.5", Level::AA);

const AUTOFILL_FIELDS: &[&str] = &[
    "name",
    "honorific-prefix",
    "given-name",
    "additional-name",
    "family-name",
    "honorific-suffix",
    "nickname",
    "username",
    "new-password",
    "current-password",
    "one-time-code",
    "organization-title",
    "organization",
    "street-address",
    "address-line1",
    "address-line2",
    "address-line3",
    "address-level4",
    "address-level3",
    "address-level2",
    "address-level1",
    "country",
    "country-name",
    "postal-code",
    "cc-name",
    "cc-given-name",
    "cc-additional-name",
    "cc-family-name",
    "cc-number",
    "cc-exp",
    "cc-exp-month",
    "cc-exp-year",
    "cc-csc",
    "cc-type",
    "transaction-currency",
    "transaction-amount",
    "language",
    "bday",
    "bday-day",
    "bday-month",
    "bday-year",
    "sex",
    "url",
    "photo",
    "tel",
    "tel-country-code",
    "tel-national",
    "tel-area-code",
    "tel-local",
    "tel-extension",
    "email",
    "impp",
];

/// Is `value` a syntactically valid `autocomplete` attribute value (HTML autofill detail
/// tokens)?
pub fn is_valid_autocomplete(value: &str) -> bool {
    let toks: Vec<String> = value
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    if toks.is_empty() {
        return false;
    }
    if toks.len() == 1 && matches!(toks[0].as_str(), "on" | "off") {
        return true;
    }
    let mut rest: &[String] = &toks;
    if let Some(last) = rest.last() {
        if last == "webauthn" {
            rest = &rest[..rest.len() - 1];
        }
    }
    let mut i = 0;
    if rest.get(i).is_some_and(|t| t.starts_with("section-")) {
        i += 1;
    }
    if rest
        .get(i)
        .is_some_and(|t| matches!(t.as_str(), "shipping" | "billing"))
    {
        i += 1;
    }
    let mut contact = false;
    if rest
        .get(i)
        .is_some_and(|t| matches!(t.as_str(), "home" | "work" | "mobile" | "fax" | "pager"))
    {
        contact = true;
        i += 1;
    }
    let Some(field) = rest.get(i) else {
        return false;
    };
    if i + 1 != rest.len() {
        return false;
    }
    if contact && !field.starts_with("tel") && field != "email" && field != "impp" {
        return false;
    }
    AUTOFILL_FIELDS.contains(&field.as_str())
}

fn guess_purpose(cx: &AuditCx<'_>, el: usize) -> Option<&'static str> {
    let ty = cx.attr_lower(el, "type").unwrap_or_else(|| "text".into());
    match ty.as_str() {
        "email" => return Some("email"),
        "tel" => return Some("tel"),
        "password" => return Some("current-password"),
        _ => {}
    }
    let hay = format!(
        "{} {} {}",
        cx.attr_lower(el, "name").unwrap_or_default(),
        cx.attr_lower(el, "id").unwrap_or_default(),
        cx.attr_lower(el, "aria-label").unwrap_or_default()
    );
    let has = |ks: &[&str]| ks.iter().any(|k| hay.contains(k));
    Some(if has(&["e-mail", "email"]) {
        "email"
    } else if has(&["phone", "mobile", "tel"]) {
        "tel"
    } else if has(&[
        "first-name",
        "first_name",
        "firstname",
        "fname",
        "given-name",
        "givenname",
    ]) {
        "given-name"
    } else if has(&[
        "last-name",
        "last_name",
        "lastname",
        "lname",
        "family-name",
        "surname",
    ]) {
        "family-name"
    } else if has(&["postal", "zipcode", "zip-code", "zip_code", "postcode"]) {
        "postal-code"
    } else if has(&["street", "address"]) {
        "street-address"
    } else if has(&["username", "user-name", "user_name", "userid"]) {
        "username"
    } else if has(&["birthday", "birthdate", "dob", "bday"]) {
        "bday"
    } else if has(&["card-number", "cardnumber", "cc-number", "ccnumber"]) {
        "cc-number"
    } else {
        return None;
    })
}

/// SC 1.3.5: invalid `autocomplete` values are deterministic failures. A field that looks like
/// it collects information about the user (by `type`, `name`, `id`, `aria-label`) without an
/// `autocomplete` attribute is advisory: the page may legitimately collect someone else's data.
pub fn identify_input_purpose(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !in_scope(cx, el) {
            continue;
        }
        let tag = cx.tag(el);
        if !matches!(tag.as_str(), "input" | "select" | "textarea") {
            continue;
        }
        let ty = cx.attr_lower(el, "type").unwrap_or_else(|| "text".into());
        if tag == "input"
            && matches!(
                ty.as_str(),
                "hidden"
                    | "submit"
                    | "button"
                    | "reset"
                    | "image"
                    | "checkbox"
                    | "radio"
                    | "file"
                    | "range"
                    | "color"
                    | "search"
            )
        {
            continue;
        }
        match cx.attr(el, "autocomplete") {
            Some(v) => {
                if !is_valid_autocomplete(v) {
                    out.push(cx.finding(
                        INPUT_PURPOSE,
                        Severity::Serious,
                        Deterministic,
                        Some(el),
                        "autocomplete has an invalid value",
                        format!("autocomplete={v}"),
                    ));
                }
            }
            None => {
                if cx.is_disabled(el) || cx.has_attr(el, "readonly") {
                    continue;
                }
                if let Some(p) = guess_purpose(cx, el) {
                    out.push(cx.finding(
                        INPUT_PURPOSE,
                        Severity::Moderate,
                        Advisory,
                        Some(el),
                        format!(
                            "Field appears to collect \"{p}\" but has no autocomplete attribute"
                        ),
                        format!("inferred={p}"),
                    ));
                }
            }
        }
    }
    out
}

// ── 2.4.2 Page Titled ───────────────────────────────────────────────────────────────────

const PAGE_TITLED: (&str, &str, Level) = ("page-titled", "2.4.2", Level::A);

/// SC 2.4.2: a non-empty `<title>`. Missing or empty is deterministic; a generic title
/// ("Untitled", "Home", ...) is advisory.
pub fn page_titled(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let titles = cx.doc.get_elements_by_tag_name("title");
    let text = titles
        .first()
        .map(|&t| collapse(&cx.doc.inner_text(t)))
        .unwrap_or_default();
    let root = cx.doc.document_element;
    if text.is_empty() {
        return vec![cx.finding(
            PAGE_TITLED,
            Severity::Serious,
            Deterministic,
            root,
            if titles.is_empty() {
                "Document has no <title>"
            } else {
                "Document <title> is empty"
            },
            format!("title_elements={}", titles.len()),
        )];
    }
    let lower = text.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "untitled"
            | "untitled document"
            | "document"
            | "home"
            | "page"
            | "index"
            | "new tab"
            | "title"
    ) {
        return vec![cx.finding(
            PAGE_TITLED,
            Severity::Moderate,
            Advisory,
            root,
            "Document title is generic",
            format!("title={text}"),
        )];
    }
    Vec::new()
}

// ── 2.4.4 Link Purpose (In Context) ─────────────────────────────────────────────────────

const LINK_PURPOSE: (&str, &str, Level) = ("link-purpose", "2.4.4", Level::A);

const GENERIC_LINK_TEXT: &[&str] = &[
    "click here",
    "here",
    "read more",
    "more",
    "learn more",
    "link",
    "this",
    "details",
    "continue",
    "click",
    "go",
    "more info",
    "more information",
    "this link",
    "read on",
];

fn is_link(cx: &AuditCx<'_>, el: usize) -> bool {
    (matches!(cx.tag(el).as_str(), "a" | "area") && cx.has_attr(el, "href"))
        || explicit_role(cx, el).as_deref() == Some("link")
}

/// SC 2.4.4: links need an accessible name (deterministic); generic names ("click here") and
/// identical names pointing to different destinations are advisory because purpose can be
/// carried by surrounding context.
pub fn link_purpose(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    let mut seen: HashMap<String, (usize, String)> = HashMap::new();
    for &el in cx.elements() {
        if !in_scope(cx, el) || !is_link(cx, el) {
            continue;
        }
        let name = cx.name(el);
        if name.is_empty() {
            out.push(cx.finding(
                LINK_PURPOSE,
                Severity::Critical,
                Deterministic,
                Some(el),
                "Link has no accessible name",
                format!("href={}", cx.attr(el, "href").unwrap_or("")),
            ));
            continue;
        }
        let norm = normalize_label(&name);
        if GENERIC_LINK_TEXT.contains(&norm.as_str()) {
            out.push(cx.finding(
                LINK_PURPOSE,
                Severity::Moderate,
                Advisory,
                Some(el),
                "Link text does not describe its purpose",
                format!("name={name}"),
            ));
        }
        let href = cx.attr(el, "href").unwrap_or("").trim().to_string();
        match seen.get(&norm) {
            Some((_, first_href)) if *first_href != href && !href.is_empty() => {
                out.push(cx.finding(
                    LINK_PURPOSE,
                    Severity::Minor,
                    Advisory,
                    Some(el),
                    "Same link text leads to a different destination",
                    format!("name={name} href={href} first_href={first_href}"),
                ));
            }
            Some(_) => {}
            None => {
                seen.insert(norm, (el, href));
            }
        }
    }
    out
}

// ── 2.4.6 Headings and Labels ───────────────────────────────────────────────────────────

const HEADINGS_LABELS: (&str, &str, Level) = ("headings-labels", "2.4.6", Level::AA);

/// SC 2.4.6: headings and `<label>`s must not be empty. Deterministic.
pub fn headings_labels(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !in_scope(cx, el) {
            continue;
        }
        if heading_level(cx, el).is_some() && cx.name(el).is_empty() {
            out.push(cx.finding(
                HEADINGS_LABELS,
                Severity::Serious,
                Deterministic,
                Some(el),
                "Heading is empty",
                format!("tag={}", cx.tag(el)),
            ));
        }
        if cx.tag(el) == "label" && cx.names.label_text(el).is_none() {
            out.push(cx.finding(
                HEADINGS_LABELS,
                Severity::Moderate,
                Deterministic,
                Some(el),
                "Label has no text",
                format!("for={}", cx.attr(el, "for").unwrap_or("")),
            ));
        }
    }
    out
}

// ── 2.5.3 Label in Name ─────────────────────────────────────────────────────────────────

const LABEL_IN_NAME: (&str, &str, Level) = ("label-in-name", "2.5.3", Level::A);

fn visible_text(cx: &AuditCx<'_>, el: usize) -> String {
    let mut parts = Vec::new();
    if let Some(e) = cx.doc.elements.get(el) {
        for c in &e.node.children {
            match c {
                ChildRef::Text(i) => {
                    if let Some(n) = cx.doc.nodes.get(*i) {
                        parts.push(n.node_value.clone());
                    }
                }
                ChildRef::Element(ci) => {
                    if cx.is_visible(*ci) && !cx.has_attr(*ci, "hidden") {
                        parts.push(visible_text(cx, *ci));
                    }
                }
            }
        }
    }
    collapse(&parts.join(" "))
}

/// SC 2.5.3: when a control's name comes from `aria-label`/`aria-labelledby`, the visible label
/// text must be contained in it. Deterministic once both texts exist and contain letters or
/// digits (symbol-only labels are exempt, as the Understanding document notes).
pub fn label_in_name(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    const ROLES: &[&str] = &[
        "button",
        "link",
        "checkbox",
        "radio",
        "switch",
        "menuitem",
        "menuitemcheckbox",
        "menuitemradio",
        "tab",
        "textbox",
        "combobox",
        "searchbox",
        "option",
        "slider",
        "spinbutton",
    ];
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !in_scope(cx, el) {
            continue;
        }
        let role = cx.role(el);
        if !ROLES.contains(&role.as_str()) {
            continue;
        }
        let src = cx.names.name_source(el);
        if !matches!(src.source, NameSource::AriaLabel | NameSource::LabelledBy) {
            continue;
        }
        let tag = cx.tag(el);
        let visible = match tag.as_str() {
            "input" => {
                let ty = cx.attr_lower(el, "type").unwrap_or_default();
                if matches!(ty.as_str(), "submit" | "button" | "reset") {
                    cx.attr(el, "value").unwrap_or("").to_string()
                } else {
                    cx.names
                        .labels_text(el)
                        .or_else(|| {
                            cx.parent(el)
                                .filter(|p| cx.tag(*p) == "label")
                                .map(|p| visible_text(cx, p))
                        })
                        .unwrap_or_default()
                }
            }
            "select" | "textarea" => cx.names.labels_text(el).unwrap_or_default(),
            _ => visible_text(cx, el),
        };
        let v = normalize_label(&visible);
        let n = normalize_label(&src.text);
        if v.is_empty() || n.is_empty() {
            continue;
        }
        let contained = format!(" {n} ").contains(&format!(" {v} "));
        if !contained {
            out.push(cx.finding(
                LABEL_IN_NAME,
                Severity::Serious,
                Deterministic,
                Some(el),
                "Accessible name does not contain the visible label text",
                format!("visible={visible} name={}", src.text),
            ));
        }
    }
    out
}

// ── 3.1.1 Language of Page ──────────────────────────────────────────────────────────────

const LANGUAGE: (&str, &str, Level) = ("language-of-page", "3.1.1", Level::A);

/// Syntactic BCP 47 check: 2-3 letter (or 5-8 letter) primary subtag, then 1-8 character
/// alphanumeric subtags. Does not consult the IANA registry.
pub fn is_valid_lang_tag(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let Some(primary) = parts.next() else {
        return false;
    };
    let plen = primary.len();
    if !(matches!(plen, 2 | 3 | 5..=8) && primary.chars().all(|c| c.is_ascii_alphabetic())) {
        return primary.eq_ignore_ascii_case("x") && parts.next().is_some();
    }
    parts.all(|p| (1..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// SC 3.1.1: `<html lang>` present, non-empty and syntactically valid. Deterministic.
pub fn language_of_page(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let Some(root) = cx.doc.document_element else {
        return Vec::new();
    };
    let lang = cx
        .attr(root, "lang")
        .or_else(|| cx.attr(root, "xml:lang"))
        .map(str::trim);
    match lang {
        None | Some("") => vec![cx.finding(
            LANGUAGE,
            Severity::Serious,
            Deterministic,
            Some(root),
            "<html> has no lang attribute",
            format!("lang={}", lang.unwrap_or("<absent>")),
        )],
        Some(l) if !is_valid_lang_tag(l) => vec![cx.finding(
            LANGUAGE,
            Severity::Moderate,
            Deterministic,
            Some(root),
            "<html lang> is not a valid language tag",
            format!("lang={l}"),
        )],
        _ => Vec::new(),
    }
}

// ── 3.3.2 Labels or Instructions ────────────────────────────────────────────────────────

const LABELS: (&str, &str, Level) = ("labels-instructions", "3.3.2", Level::A);

/// SC 3.3.2: a control whose only name is `aria-label`, `title` or `placeholder` has no
/// persistent visible label. Advisory (a visible label may exist as unassociated text). Controls
/// with *no* name at all are reported by `name-role-value` (4.1.2).
pub fn labels_instructions(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !in_scope(cx, el) {
            continue;
        }
        let tag = cx.tag(el);
        let is_control = match tag.as_str() {
            "select" | "textarea" => true,
            "input" => !matches!(
                cx.attr_lower(el, "type").as_deref().unwrap_or("text"),
                "hidden" | "submit" | "button" | "reset" | "image"
            ),
            _ => false,
        };
        if !is_control || cx.is_disabled(el) {
            continue;
        }
        let src = cx.names.name_source(el);
        if src.text.is_empty() {
            continue;
        }
        if matches!(
            src.source,
            NameSource::AriaLabel | NameSource::Title | NameSource::Placeholder
        ) {
            out.push(cx.finding(
                LABELS,
                Severity::Moderate,
                Advisory,
                Some(el),
                "Form control has no visible label; its name comes from an attribute only",
                format!("name_source={:?} name={}", src.source, src.text),
            ));
        }
    }
    out
}

// ── 4.1.1 Parsing ───────────────────────────────────────────────────────────────────────

const PARSING: (&str, &str, Level) = ("duplicate-id", "4.1.1", Level::A);

/// SC 4.1.1 (obsolete in WCAG 2.2, retained for 2.0/2.1 audits): `id` values must be unique.
/// Deterministic; one finding per extra occurrence.
pub fn duplicate_id(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut first: HashMap<&str, usize> = HashMap::new();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for &el in cx.elements() {
        if let Some(id) = cx.attr(el, "id").filter(|i| !i.is_empty()) {
            *counts.entry(id).or_insert(0) += 1;
        }
    }
    let mut out = Vec::new();
    for &el in cx.elements() {
        let Some(id) = cx.attr(el, "id").filter(|i| !i.is_empty()) else {
            continue;
        };
        if first.insert(id, el).is_some() {
            out.push(cx.finding(
                PARSING,
                Severity::Moderate,
                Deterministic,
                Some(el),
                "Duplicate id attribute",
                format!("id={id} occurrences={}", counts[id]),
            ));
        }
    }
    out
}
