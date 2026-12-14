//! ARIA vocabulary and the ARIA hit functions. Each function returns one string per problem
//! found; `rules.rs` turns those into findings.
//!
//! Vocabulary: attribute names follow ARIA 1.2 with the braille attributes from ARIA 1.3. Role
//! names follow ARIA 1.2, plus any `doc-*` (DPUB-ARIA) and `graphics-*` role. Abstract roles are
//! accepted by the role-name check and reported by the deprecated/abstract check instead.

use super::html::Doc;

pub const VALID_ATTRS: &[&str] = &[
    "aria-activedescendant",
    "aria-atomic",
    "aria-autocomplete",
    "aria-braillelabel",
    "aria-brailleroledescription",
    "aria-busy",
    "aria-checked",
    "aria-colcount",
    "aria-colindex",
    "aria-colindextext",
    "aria-colspan",
    "aria-controls",
    "aria-current",
    "aria-describedby",
    "aria-description",
    "aria-details",
    "aria-disabled",
    "aria-dropeffect",
    "aria-errormessage",
    "aria-expanded",
    "aria-flowto",
    "aria-grabbed",
    "aria-haspopup",
    "aria-hidden",
    "aria-invalid",
    "aria-keyshortcuts",
    "aria-label",
    "aria-labelledby",
    "aria-level",
    "aria-live",
    "aria-modal",
    "aria-multiline",
    "aria-multiselectable",
    "aria-orientation",
    "aria-owns",
    "aria-placeholder",
    "aria-posinset",
    "aria-pressed",
    "aria-readonly",
    "aria-relevant",
    "aria-required",
    "aria-roledescription",
    "aria-rowcount",
    "aria-rowindex",
    "aria-rowindextext",
    "aria-rowspan",
    "aria-selected",
    "aria-setsize",
    "aria-sort",
    "aria-valuemax",
    "aria-valuemin",
    "aria-valuenow",
    "aria-valuetext",
];

const ROLES: &[&str] = &[
    "alert",
    "alertdialog",
    "application",
    "article",
    "banner",
    "blockquote",
    "button",
    "caption",
    "cell",
    "checkbox",
    "code",
    "columnheader",
    "combobox",
    "complementary",
    "contentinfo",
    "definition",
    "deletion",
    "dialog",
    "document",
    "emphasis",
    "feed",
    "figure",
    "form",
    "generic",
    "grid",
    "gridcell",
    "group",
    "heading",
    "img",
    "insertion",
    "link",
    "list",
    "listbox",
    "listitem",
    "log",
    "main",
    "marquee",
    "math",
    "meter",
    "menu",
    "menubar",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "navigation",
    "none",
    "note",
    "option",
    "paragraph",
    "presentation",
    "progressbar",
    "radio",
    "radiogroup",
    "region",
    "row",
    "rowgroup",
    "rowheader",
    "scrollbar",
    "search",
    "searchbox",
    "separator",
    "slider",
    "spinbutton",
    "status",
    "strong",
    "subscript",
    "superscript",
    "switch",
    "tab",
    "table",
    "tablist",
    "tabpanel",
    "term",
    "textbox",
    "time",
    "timer",
    "toolbar",
    "tooltip",
    "tree",
    "treegrid",
    "treeitem",
];

/// Abstract roles (authors must not use them) and the deprecated `directory` role.
const ABSTRACT_OR_DEPRECATED: &[&str] = &[
    "directory",
    "command",
    "composite",
    "input",
    "landmark",
    "range",
    "roletype",
    "section",
    "sectionhead",
    "select",
    "structure",
    "widget",
    "window",
];

const ABSTRACT: &[&str] = &[
    "command",
    "composite",
    "input",
    "landmark",
    "range",
    "roletype",
    "section",
    "sectionhead",
    "select",
    "structure",
    "widget",
    "window",
];

/// Value kinds for the attributes whose values are checked.
#[derive(Clone, Copy)]
enum Kind {
    Bool,
    BoolOrUndefined,
    Tristate,
    Token(&'static [&'static str]),
    TokenList(&'static [&'static str]),
    Int,
    Num,
}

const AUTOCOMPLETE: &[&str] = &["none", "inline", "list", "both"];
const CURRENT: &[&str] = &["page", "step", "location", "date", "time", "true", "false"];
const HASPOPUP: &[&str] = &["false", "true", "menu", "listbox", "tree", "grid", "dialog"];
const INVALID: &[&str] = &["grammar", "false", "spelling", "true"];
const LIVE: &[&str] = &["assertive", "off", "polite"];
const ORIENTATION: &[&str] = &["horizontal", "vertical", "undefined"];
const SORT: &[&str] = &["ascending", "descending", "none", "other"];
const DROPEFFECT: &[&str] = &["copy", "execute", "link", "move", "none", "popup"];
const RELEVANT: &[&str] = &["additions", "all", "removals", "text"];

fn value_kind(attr: &str) -> Option<Kind> {
    Some(match attr {
        "aria-busy"
        | "aria-disabled"
        | "aria-modal"
        | "aria-multiline"
        | "aria-multiselectable"
        | "aria-readonly"
        | "aria-required" => Kind::Bool,
        "aria-expanded" | "aria-grabbed" | "aria-hidden" | "aria-selected" => Kind::BoolOrUndefined,
        "aria-checked" | "aria-pressed" => Kind::Tristate,
        "aria-autocomplete" => Kind::Token(AUTOCOMPLETE),
        "aria-current" => Kind::Token(CURRENT),
        "aria-haspopup" => Kind::Token(HASPOPUP),
        "aria-invalid" => Kind::Token(INVALID),
        "aria-live" => Kind::Token(LIVE),
        "aria-orientation" => Kind::Token(ORIENTATION),
        "aria-sort" => Kind::Token(SORT),
        "aria-dropeffect" => Kind::TokenList(DROPEFFECT),
        "aria-relevant" => Kind::TokenList(RELEVANT),
        "aria-level" => Kind::Int,
        "aria-valuemax" | "aria-valuemin" | "aria-valuenow" => Kind::Num,
        _ => return None,
    })
}

/// Attributes a role must carry.
fn required_attrs(role: &str) -> &'static [&'static str] {
    match role {
        "checkbox" | "radio" | "switch" => &["aria-checked"],
        "combobox" => &["aria-expanded"],
        "heading" => &["aria-level"],
        "meter" | "slider" => &["aria-valuenow"],
        "option" => &["aria-selected"],
        "scrollbar" => &["aria-controls", "aria-valuenow"],
        _ => &[],
    }
}

/// Roles a child role may sit under.
fn required_parents(role: &str) -> Option<&'static [&'static str]> {
    Some(match role {
        "cell" | "columnheader" | "gridcell" | "rowheader" => &["row"],
        "listitem" => &["list", "group"],
        "menuitem" | "menuitemcheckbox" | "menuitemradio" => &["menu", "menubar", "group"],
        "option" => &["listbox", "group"],
        "row" => &["grid", "rowgroup", "table", "treegrid"],
        "rowgroup" => &["grid", "table", "treegrid"],
        "tab" => &["tablist"],
        "treeitem" => &["tree", "group"],
        _ => return None,
    })
}

/// Roles a container role must own at least one of.
fn required_children(role: &str) -> Option<&'static [&'static str]> {
    Some(match role {
        "feed" => &["article"],
        "grid" | "table" | "treegrid" => &["row", "rowgroup"],
        "list" => &["listitem"],
        "listbox" => &["option", "group"],
        "menu" | "menubar" => &["menuitem", "menuitemcheckbox", "menuitemradio", "group"],
        "radiogroup" => &["radio"],
        "row" => &["cell", "columnheader", "gridcell", "rowheader"],
        "rowgroup" => &["row"],
        "tablist" => &["tab"],
        "tree" => &["treeitem", "group"],
        _ => return None,
    })
}

/// Roles the child-role checks treat as containers.
pub const CONTAINER_ROLES: &[&str] = &[
    "feed",
    "grid",
    "list",
    "listbox",
    "menu",
    "menubar",
    "radiogroup",
    "row",
    "rowgroup",
    "tablist",
    "table",
    "tree",
    "treegrid",
];

fn is_known_role(role: &str) -> bool {
    ROLES.contains(&role)
        || ABSTRACT_OR_DEPRECATED.contains(&role)
        || role.starts_with("doc-")
        || role.starts_with("graphics-")
}

/// The role a native element carries under HTML-AAM, when it has one.
pub fn implicit_role(doc: &Doc, i: usize) -> Option<&'static str> {
    Some(match doc.tag(i) {
        "ul" | "ol" | "dl" | "menu" => "list",
        "li" => "listitem",
        "table" => "table",
        "tr" => "row",
        "td" => "cell",
        "th" => {
            if doc
                .attr(i, "scope")
                .is_some_and(|s| s.eq_ignore_ascii_case("row"))
            {
                "rowheader"
            } else {
                "columnheader"
            }
        }
        "thead" | "tbody" | "tfoot" => "rowgroup",
        "select" | "datalist" => "listbox",
        "option" => "option",
        "nav" => "navigation",
        "main" => "main",
        "article" => "article",
        "aside" => "complementary",
        "dialog" => "dialog",
        "fieldset" | "details" => "group",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
        "meter" => "meter",
        "progress" => "progressbar",
        "hr" => "separator",
        "button" => "button",
        "textarea" => "textbox",
        "img" => {
            if doc.attr(i, "alt") == Some("") {
                "presentation"
            } else {
                "img"
            }
        }
        "a" => {
            if doc.has(i, "href") {
                "link"
            } else {
                return None;
            }
        }
        "input" => match doc.attr(i, "type").map(str::to_ascii_lowercase).as_deref() {
            Some("checkbox") => "checkbox",
            Some("radio") => "radio",
            Some("range") => "slider",
            Some("search") => "searchbox",
            Some("number") => "spinbutton",
            Some("button" | "submit" | "reset" | "image") => "button",
            Some("hidden") => return None,
            _ => "textbox",
        },
        _ => return None,
    })
}

/// The explicit role's first token when present, else the implicit role.
pub fn effective_role(doc: &Doc, i: usize) -> Option<&str> {
    match doc
        .attr(i, "role")
        .and_then(|v| v.split_whitespace().next())
    {
        Some(tok) => Some(tok),
        None => implicit_role(doc, i),
    }
}

fn is_presentational(role: Option<&str>) -> bool {
    matches!(role, Some("none" | "presentation"))
}

/// Attributes named `aria-*` that are not in the ARIA vocabulary.
pub fn invalid_attrs(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in doc.all() {
        for (name, _) in &doc.elems[i].attrs {
            if name.starts_with("aria-") && !VALID_ATTRS.contains(&name.as_str()) {
                out.push(format!("{}: {name}", doc.describe(i)));
            }
        }
    }
    out
}

/// Attribute values outside the allowed set for their kind.
pub fn invalid_values(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in doc.all() {
        for (name, raw) in &doc.elems[i].attrs {
            let Some(kind) = value_kind(name) else {
                continue;
            };
            let v = raw.trim().to_ascii_lowercase();
            let ok = match kind {
                Kind::Bool => matches!(v.as_str(), "true" | "false"),
                Kind::BoolOrUndefined => matches!(v.as_str(), "true" | "false" | "undefined" | ""),
                Kind::Tristate => matches!(v.as_str(), "true" | "false" | "mixed"),
                Kind::Token(list) => list.contains(&v.as_str()),
                Kind::TokenList(list) => {
                    let toks: Vec<&str> = v.split_whitespace().collect();
                    !toks.is_empty() && toks.iter().all(|t| list.contains(t))
                }
                Kind::Int => v.parse::<i64>().is_ok(),
                Kind::Num => v.is_empty() || v.parse::<f64>().is_ok_and(f64::is_finite),
            };
            if !ok {
                out.push(format!(
                    "{}[{name}]: invalid value '{}'",
                    doc.describe(i),
                    raw.trim()
                ));
            }
        }
    }
    out
}

/// Role tokens (fallback chains are checked token by token) that are not known roles.
pub fn invalid_roles(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in doc.all() {
        let Some(raw) = doc.attr(i, "role") else {
            continue;
        };
        for tok in raw.split_whitespace() {
            let t = tok.to_ascii_lowercase();
            if !is_known_role(&t) {
                out.push(format!("{}[role=\"{tok}\"]", doc.describe(i)));
            }
        }
    }
    out
}

/// Abstract and deprecated roles, which authors must not use.
pub fn deprecated_roles(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in doc.all() {
        let Some(raw) = doc.attr(i, "role") else {
            continue;
        };
        for tok in raw.split_whitespace() {
            let t = tok.to_ascii_lowercase();
            if ABSTRACT_OR_DEPRECATED.contains(&t.as_str()) {
                let why = if ABSTRACT.contains(&t.as_str()) {
                    "abstract role"
                } else {
                    "deprecated role"
                };
                out.push(format!("{}[role=\"{t}\"] ({why})", doc.describe(i)));
            }
        }
    }
    out
}

/// Explicit roles missing an attribute they require.
pub fn required_attr_missing(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in doc.all() {
        let Some(role) = doc.role(i) else {
            continue;
        };
        for need in required_attrs(&role) {
            if !doc.has(i, need) {
                out.push(format!(
                    "{}[role=\"{role}\"]: missing {need}",
                    doc.describe(i)
                ));
            }
        }
    }
    out
}

/// Child roles whose nearest role-bearing ancestor is not one of the permitted parents.
pub fn required_parent_missing(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in doc.all() {
        if doc.tag(i) == "noscript" || in_noscript(doc, i) {
            continue;
        }
        let Some(role) = effective_role(doc, i).map(str::to_string) else {
            continue;
        };
        let Some(allowed) = required_parents(&role) else {
            continue;
        };
        let parent = doc.ancestors(i).into_iter().find_map(|a| {
            effective_role(doc, a)
                .filter(|r| !is_presentational(Some(r)))
                .map(|r| (a, r.to_string()))
        });
        let ok = parent
            .as_ref()
            .is_some_and(|(_, pr)| allowed.contains(&pr.as_str()));
        if !ok {
            out.push(format!(
                "{}[role=\"{role}\"]: needs parent with role {}",
                doc.describe(i),
                allowed.join("|")
            ));
        }
    }
    out
}

/// Container roles with children but none of the roles they must own.
pub fn required_child_missing(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in doc.all() {
        if in_noscript(doc, i) {
            continue;
        }
        let Some(role) = doc.role(i) else {
            continue;
        };
        if !CONTAINER_ROLES.contains(&role.as_str()) || !doc.has_content(i) {
            continue;
        }
        let Some(required) = required_children(&role) else {
            continue;
        };
        let satisfied = doc.descendants(i).into_iter().any(|d| {
            effective_role(doc, d)
                .is_some_and(|r| required.contains(&r) && !is_presentational(Some(r)))
        });
        if !satisfied {
            out.push(format!(
                "{}[role=\"{role}\"]: needs child with role {}",
                doc.describe(i),
                required.join("|")
            ));
        }
    }
    out
}

fn in_noscript(doc: &Doc, i: usize) -> bool {
    doc.ancestors(i)
        .into_iter()
        .any(|a| doc.tag(a) == "noscript")
}

/// `html` or `body` marked aria-hidden.
pub fn hidden_body(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in doc.all() {
        let tag = doc.tag(i);
        if (tag == "html" || tag == "body")
            && doc
                .attr(i, "aria-hidden")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
        {
            out.push(format!("<{tag}> is aria-hidden"));
        }
    }
    out
}

/// Focus targets inside `aria-hidden="true"`. A focusable hidden container is reported and its
/// descendants are not. Anti-spam honeypot inputs inside forms are skipped.
pub fn focusable_in_hidden(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in doc.all() {
        let hidden = doc
            .attr(i, "aria-hidden")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
        if !hidden {
            continue;
        }
        if doc.focusable(i) && !is_honeypot(doc, i) {
            out.push(format!(
                "{} (self is focusable) inside aria-hidden",
                doc.describe(i)
            ));
            continue;
        }
        for d in doc.descendants(i) {
            if doc.focusable(d) && !doc.is_display_hidden(d) && !is_honeypot(doc, d) {
                out.push(format!("{} inside aria-hidden", doc.describe(d)));
            }
        }
    }
    out
}

fn is_honeypot(doc: &Doc, i: usize) -> bool {
    if doc.tag(i) != "input" {
        return false;
    }
    let token_hit = |s: &str| {
        s.split(['-', '_'])
            .any(|t| matches!(t.to_ascii_lowercase().as_str(), "hp" | "honeypot" | "trap"))
    };
    let named =
        doc.attr(i, "id").is_some_and(token_hit) || doc.attr(i, "name").is_some_and(token_hit);
    named && doc.ancestors(i).into_iter().any(|a| doc.tag(a) == "form")
}

/// ARIA ID references that point at no element, or at an id used more than once.
pub fn dangling_or_duplicate_refs(doc: &Doc) -> Vec<String> {
    const REF_ATTRS: &[&str] = &[
        "aria-activedescendant",
        "aria-controls",
        "aria-describedby",
        "aria-details",
        "aria-errormessage",
        "aria-flowto",
        "aria-labelledby",
        "aria-owns",
    ];
    let mut out = Vec::new();
    for i in doc.all() {
        for attr in REF_ATTRS {
            let Some(v) = doc.attr(i, attr) else {
                continue;
            };
            for id in v.split_whitespace() {
                match doc.ids.get(id).map_or(0, Vec::len) {
                    0 => out.push(format!("\"{id}\" (not found, in {attr})")),
                    1 => {}
                    n => out.push(format!("\"{id}\" ({n} occurrences, in {attr})")),
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// `role="presentation"` or `"none"` on an element that carries a naming attribute.
pub fn presentation_conflict(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in doc.all() {
        let role = doc.role(i);
        if !is_presentational(role.as_deref()) {
            continue;
        }
        if ["aria-label", "aria-labelledby", "aria-describedby"]
            .iter()
            .any(|a| doc.attr_text(i, a).is_some())
        {
            out.push(format!(
                "{}[role=\"{}\"] carries a naming attribute",
                doc.describe(i),
                role.unwrap_or_default()
            ));
        }
    }
    out
}

/// `<img alt="">` (decorative) that also names itself.
pub fn decorative_img_named(doc: &Doc) -> Vec<String> {
    doc.all()
        .filter(|&i| doc.tag(i) == "img" && doc.attr(i, "alt") == Some(""))
        .filter(|&i| {
            doc.attr_text(i, "aria-label").is_some()
                || doc.attr_text(i, "aria-labelledby").is_some()
        })
        .map(|i| {
            format!(
                "{}[alt=\"\"] has aria-label or aria-labelledby",
                doc.describe(i)
            )
        })
        .collect()
}
