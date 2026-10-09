//! ARIA role validity (SC 4.1.2) and the implicit-role table (HTML-AAM subset).

use crate::dom::Document;

/// landmark, live region, and window roles. This is the set a `role="..."` attribute should
/// actually use; not the full taxonomy (see [`ABSTRACT_ROLES`] for the rest).
pub const NON_ABSTRACT_ROLES: &[&str] = &[
    // Widget roles
    "button",
    "checkbox",
    "gridcell",
    "link",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "progressbar",
    "radio",
    "scrollbar",
    "searchbox",
    "separator",
    "slider",
    "spinbutton",
    "switch",
    "tab",
    "tabpanel",
    "textbox",
    "treeitem",
    // Composite widget roles
    "combobox",
    "grid",
    "listbox",
    "menu",
    "menubar",
    "radiogroup",
    "tablist",
    "tree",
    "treegrid",
    // Document structure roles
    "application",
    "article",
    "blockquote",
    "caption",
    "cell",
    "columnheader",
    "definition",
    "deletion",
    "directory",
    "document",
    "emphasis",
    "feed",
    "figure",
    "generic",
    "group",
    "heading",
    "img",
    "insertion",
    "list",
    "listitem",
    "math",
    "meter",
    "none",
    "note",
    "paragraph",
    "presentation",
    "row",
    "rowgroup",
    "rowheader",
    "strong",
    "subscript",
    "superscript",
    "table",
    "term",
    "time",
    "toolbar",
    "tooltip",
    // Landmark roles
    "banner",
    "complementary",
    "contentinfo",
    "form",
    "main",
    "navigation",
    "region",
    "search",
    // Live region roles
    "alert",
    "log",
    "marquee",
    "status",
    "timer",
    // Window roles
    "alertdialog",
    "dialog",
];

/// Abstract WAI-ARIA roles — real entries in the taxonomy, but the spec says they exist purely to
/// organize the role hierarchy and "MUST NOT be used by authors" directly in a `role="..."`
/// attribute. [`check_role`] surfaces these as a distinct `used_abstract` flag rather than lumping
/// them in with a genuinely unrecognized token, since "you used a real-but-forbidden role" and
/// "you used a role that doesn't exist" are different bugs with different fixes.
pub const ABSTRACT_ROLES: &[&str] = &[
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

/// Is `token` a real, directly-usable (non-abstract) ARIA role? Case-sensitive — per spec, role
/// tokens are compared case-sensitively and are conventionally all-lowercase; a `role="Button"`
/// is technically invalid, matching real browsers' accessibility-tree behavior.
pub fn is_valid_aria_role(token: &str) -> bool {
    NON_ABSTRACT_ROLES.contains(&token)
}

/// The result of validating one element's `role="..."` attribute against the WAI-ARIA taxonomy.
#[derive(Debug, Clone)]
pub struct RoleCheck {
    pub el_idx: usize,
    /// The raw, unparsed `role` attribute value.
    pub raw: String,
    /// The first space-separated token that's a real, non-abstract role — per spec, a `role`
    /// attribute may list fallback roles space-separated, and the first recognized one wins.
    /// `None` if no token in `raw` is a recognized non-abstract role.
    pub resolved: Option<String>,
    /// `true` iff `resolved.is_some()` — convenience so a caller doesn't need to match on the
    /// `Option` just to ask "is this role attribute valid at all."
    pub valid: bool,
    /// `true` iff every token in `raw` was a recognized role but ALL of them were abstract (so
    /// `valid` is `false`, but this isn't "unrecognized garbage" either — it's a real role used
    /// somewhere the spec forbids it).
    pub used_abstract: bool,
}

/// Validate `el_idx`'s `role` attribute, if it has one. Returns `None` when there's no `role`
/// attribute at all (nothing to check, not a violation — an element with no `role` just gets its
/// implicit role, which this function doesn't second-guess).
pub fn check_role(doc: &Document, el_idx: usize) -> Option<RoleCheck> {
    let el = doc.elements.get(el_idx)?;
    let raw = el.attr("role")?.to_string();
    let mut resolved = None;
    let mut saw_abstract = false;
    for tok in raw.split_whitespace() {
        if is_valid_aria_role(tok) {
            resolved = Some(tok.to_string());
            break;
        }
        if ABSTRACT_ROLES.contains(&tok) {
            saw_abstract = true;
        }
    }
    let valid = resolved.is_some();
    Some(RoleCheck {
        el_idx,
        raw,
        resolved,
        valid,
        used_abstract: saw_abstract && !valid,
    })
}

/// [`check_role`] applied to every element in `doc` that has a `role` attribute at all — the
/// bulk-scan entry point for an audit pass (mirrors the shape of `ptyktos-qa`'s existing
/// `audit_html` invariant checks: one call, every violation back).
pub fn validate_all_roles(doc: &Document) -> Vec<RoleCheck> {
    let mut out = Vec::new();
    if let Some(root) = doc.document_element {
        doc.walk_children(root, &mut |idx, _el| {
            if let Some(rc) = check_role(doc, idx) {
                out.push(rc);
            }
        });
    }
    out
}

/// `el_idx`'s effective ARIA role for display/trace purposes: its own valid explicit `role` if it
/// has one (via [`check_role`]), else a small built-in implicit-role table keyed on tag name
/// (`a[href]`→`link`, `button`→`button`, `nav`→`navigation`, heading tags→`heading`, ...), else
/// the ARIA default `"generic"`. **Not a complete implicit-role mapping** — HTML has dozens of
/// tag/attribute-dependent implicit roles (e.g. `<input type="checkbox">` vs `type="text"`,
/// `<a>` without `href`, table row/cell context); this covers the common interactive/landmark/
/// heading cases relevant to a keyboard/name-role-value audit, not the full HTML-AAM spec.
pub fn effective_role(doc: &Document, el_idx: usize) -> String {
    if let Some(rc) = check_role(doc, el_idx) {
        if let Some(r) = rc.resolved {
            return r;
        }
    }
    implicit_role(doc, el_idx).unwrap_or_else(|| "generic".to_string())
}

fn has_naming_attr(doc: &Document, el_idx: usize) -> bool {
    doc.elements.get(el_idx).is_some_and(|e| {
        ["aria-label", "aria-labelledby", "title"]
            .iter()
            .any(|a| e.attr(a).is_some_and(|v| !v.trim().is_empty()))
    })
}

fn has_ancestor_tag(doc: &Document, el_idx: usize, tags: &[&str]) -> bool {
    let mut cur = doc.elements.get(el_idx).and_then(|e| e.node.parent);
    while let Some(i) = cur {
        let Some(e) = doc.elements.get(i) else {
            break;
        };
        if tags.iter().any(|t| e.tag_name.eq_ignore_ascii_case(t)) {
            return true;
        }
        cur = e.node.parent;
    }
    false
}

/// Implicit ARIA role per HTML-AAM (the common subset; `None` means "generic").
pub(crate) fn implicit_role(doc: &Document, el_idx: usize) -> Option<String> {
    let el = doc.elements.get(el_idx)?;
    let tag = el.tag_name.to_ascii_lowercase();
    let role = match tag.as_str() {
        "a" | "area" if el.attr("href").is_some() => "link",
        "article" => "article",
        "aside" => "complementary",
        "blockquote" => "blockquote",
        "button" => "button",
        "caption" => "caption",
        "code" => "code",
        "dd" => "definition",
        "del" => "deletion",
        "details" | "fieldset" | "optgroup" => "group",
        "dfn" | "dt" => "term",
        "dialog" => "dialog",
        "em" => "emphasis",
        "figure" => "figure",
        "footer"
            if !has_ancestor_tag(doc, el_idx, &["article", "aside", "main", "nav", "section"]) =>
        {
            "contentinfo"
        }
        "header"
            if !has_ancestor_tag(doc, el_idx, &["article", "aside", "main", "nav", "section"]) =>
        {
            "banner"
        }
        "form" if has_naming_attr(doc, el_idx) => "form",
        "section" if has_naming_attr(doc, el_idx) => "region",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
        "hr" => "separator",
        "img" => {
            if el.attr("alt").is_some_and(|a| a.is_empty()) && !has_naming_attr(doc, el_idx) {
                "presentation"
            } else {
                "img"
            }
        }
        "input" => {
            let ty = el.attr("type").unwrap_or("text").to_ascii_lowercase();
            match ty.as_str() {
                "hidden" => return None,
                "checkbox" => "checkbox",
                "radio" => "radio",
                "range" => "slider",
                "number" => "spinbutton",
                "button" | "submit" | "reset" | "image" | "file" | "color" => "button",
                "search" if el.attr("list").is_none() => "searchbox",
                _ if el.attr("list").is_some() => "combobox",
                _ => "textbox",
            }
        }
        "ins" => "insertion",
        "li" => "listitem",
        "main" => "main",
        "math" => "math",
        "menu" | "ol" | "ul" => "list",
        "meter" => "meter",
        "nav" => "navigation",
        "option" => "option",
        "output" => "status",
        "p" => "paragraph",
        "progress" => "progressbar",
        "select" => {
            let multiple = el.attr("multiple").is_some();
            let size = el
                .attr("size")
                .and_then(|s| s.trim().parse::<u32>().ok())
                .unwrap_or(1);
            if multiple || size > 1 {
                "listbox"
            } else {
                "combobox"
            }
        }
        "strong" => "strong",
        "sub" => "subscript",
        "sup" => "superscript",
        "table" => "table",
        "tbody" | "thead" | "tfoot" => "rowgroup",
        "td" => {
            if has_ancestor_tag(doc, el_idx, &["table"]) {
                "cell"
            } else {
                return None;
            }
        }
        "textarea" => "textbox",
        "th" => {
            if el
                .attr("scope")
                .is_some_and(|s| s.eq_ignore_ascii_case("row"))
            {
                "rowheader"
            } else {
                "columnheader"
            }
        }
        "time" => "time",
        "tr" => "row",
        _ => return None,
    };
    Some(role.to_string())
}
