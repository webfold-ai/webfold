//! ARIA in HTML: the role an element has without a `role` attribute (HTML-AAM), and the roles an
//! element may take. Split from `roles.rs`, which holds the WAI-ARIA role and attribute tables.

use super::roles::known_role;
use crate::dom::Element;

/// The HTML-AAM implicit role of an element that has no usable `role` attribute, or `None` when
/// it has none (a `div`, a `span`, an `img` with a non-empty alt is `img`, ...).
pub(crate) fn native_role(el: &Element) -> Option<&'static str> {
    let tag = el.tag_name.to_ascii_lowercase();
    let role = match tag.as_str() {
        "a" | "area" => {
            if el.attr("href").is_some() {
                "link"
            } else {
                return None;
            }
        }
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
        "figcaption" => "group",
        "figure" => "figure",
        "footer" => "contentinfo",
        "form" => {
            if el.attr("aria-label").is_some()
                || el.attr("aria-labelledby").is_some()
                || el.attr("title").is_some()
            {
                "form"
            } else {
                return None;
            }
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
        "header" => "banner",
        "hr" => "separator",
        "img" => match el.attr("alt") {
            Some(a) if a.is_empty() => "presentation",
            _ => "img",
        },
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
        "section" => {
            if el.attr("aria-label").is_some()
                || el.attr("aria-labelledby").is_some()
                || el.attr("title").is_some()
            {
                "region"
            } else {
                return None;
            }
        }
        "select" => {
            let size = el
                .attr("size")
                .and_then(|s| s.trim().parse::<u32>().ok())
                .unwrap_or(1);
            if el.attr("multiple").is_some() || size > 1 {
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
        "td" => "cell",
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
        "textarea" => "textbox",
        "time" => "time",
        "tr" => "row",
        _ => return None,
    };
    known_role(role)
}

/// The document-structure roles an element may take as `section` (ARIA in HTML).
const SECTION_ROLES: &[&str] = &[
    "alert",
    "alertdialog",
    "application",
    "banner",
    "complementary",
    "contentinfo",
    "dialog",
    "document",
    "feed",
    "group",
    "log",
    "main",
    "marquee",
    "navigation",
    "note",
    "region",
    "search",
    "status",
    "tabpanel",
    "doc-abstract",
    "doc-acknowledgments",
    "doc-afterword",
    "doc-appendix",
    "doc-bibliography",
    "doc-chapter",
    "doc-colophon",
    "doc-conclusion",
    "doc-credit",
    "doc-credits",
    "doc-dedication",
    "doc-endnotes",
    "doc-epigraph",
    "doc-epilogue",
    "doc-errata",
    "doc-example",
    "doc-foreword",
    "doc-glossary",
    "doc-index",
    "doc-introduction",
    "doc-notice",
    "doc-pagelist",
    "doc-part",
    "doc-preface",
    "doc-prologue",
    "doc-pullquote",
    "doc-qna",
    "doc-toc",
];

/// What ARIA in HTML lets an element take as its `role`, for the elements it restricts (axe's
/// `standards/html-elms.js` `allowedRoles`, variant by variant). `None` means the element is not
/// restricted; `Some(&[])` means no role beyond its implicit one. `none` and `presentation` are
/// always allowed and are not listed here.
pub(crate) fn html_allowed_roles(el: &Element) -> Option<&'static [&'static str]> {
    let tag = el.tag_name.to_ascii_lowercase();
    let has_href = el.attr("href").is_some();
    let list: &'static [&'static str] = match tag.as_str() {
        "a" if has_href => &[
            "button",
            "checkbox",
            "menuitem",
            "menuitemcheckbox",
            "menuitemradio",
            "option",
            "radio",
            "switch",
            "tab",
            "treeitem",
            "doc-backlink",
            "doc-biblioref",
            "doc-glossref",
            "doc-noteref",
        ],
        "area" if has_href => &[],
        "area" => &["button", "link"],
        "article" => &["feed", "document", "application", "main", "region"],
        "aside" => &[
            "feed",
            "note",
            "region",
            "search",
            "doc-dedication",
            "doc-example",
            "doc-footnote",
            "doc-glossary",
            "doc-pullquote",
            "doc-tip",
        ],
        "audio" if el.attr("controls").is_some() => &["application"],
        "button" => &[
            "checkbox",
            "combobox",
            "gridcell",
            "link",
            "menuitem",
            "menuitemcheckbox",
            "menuitemradio",
            "option",
            "radio",
            "separator",
            "slider",
            "switch",
            "tab",
            "treeitem",
        ],
        "br" | "wbr" => &[],
        "dialog" => &["alertdialog"],
        "dl" => &["group", "list"],
        "dt" => &["listitem"],
        "embed" | "object" => &["application", "document", "img"],
        "fieldset" => &["radiogroup"],
        "figcaption" => &["group"],
        "footer" | "header" => &["group", "doc-footnote"],
        "form" => &["form", "search"],
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => &["tab", "doc-subtitle"],
        "hr" => &["doc-pagebreak"],
        "iframe" => &["application", "document", "img"],
        "img" if el.attr("alt").is_some_and(|a| !a.trim().is_empty()) => &[
            "button",
            "checkbox",
            "link",
            "math",
            "menuitem",
            "menuitemcheckbox",
            "menuitemradio",
            "meter",
            "option",
            "progressbar",
            "radio",
            "scrollbar",
            "separator",
            "slider",
            "switch",
            "tab",
            "treeitem",
            "doc-cover",
        ],
        "img" => &[],
        "input" => {
            let ty = el
                .attr("type")
                .unwrap_or("text")
                .trim()
                .to_ascii_lowercase();
            match ty.as_str() {
                "button" | "submit" | "reset" => &[
                    "checkbox",
                    "combobox",
                    "link",
                    "menuitem",
                    "menuitemcheckbox",
                    "menuitemradio",
                    "option",
                    "radio",
                    "switch",
                    "tab",
                ],
                "checkbox" if el.attr("aria-pressed").is_some() => {
                    &["button", "menuitemcheckbox", "option", "switch"]
                }
                "checkbox" => &["menuitemcheckbox", "option", "switch"],
                "image" => &[
                    "link",
                    "menuitem",
                    "menuitemcheckbox",
                    "menuitemradio",
                    "radio",
                    "switch",
                ],
                "radio" => &["menuitemradio"],
                "hidden" => &[],
                "color" | "date" | "datetime-local" | "file" | "month" | "number" | "password"
                | "range" | "time" | "week" => &[],
                _ => &["combobox", "searchbox", "spinbutton"],
            }
        }
        "li" => &[
            "menuitem",
            "menuitemcheckbox",
            "menuitemradio",
            "option",
            "radio",
            "separator",
            "tab",
            "treeitem",
            "doc-biblioentry",
            "doc-endnote",
        ],
        "menu" | "ol" | "ul" => &[
            "directory",
            "group",
            "listbox",
            "menu",
            "menubar",
            "radiogroup",
            "tablist",
            "toolbar",
            "tree",
        ],
        "nav" => &[
            "doc-index",
            "doc-pagelist",
            "doc-toc",
            "menu",
            "menubar",
            "tablist",
        ],
        "search" => &["form", "group", "region", "search"],
        "section" => SECTION_ROLES,
        "select"
            if el.attr("multiple").is_none()
                && el.attr("size").map_or(true, |s| s.trim() == "1") =>
        {
            &["menu"]
        }
        "address" | "abbr" | "b" | "bdi" | "bdo" | "blockquote" | "canvas" | "cite" | "code"
        | "data" | "del" | "dfn" | "div" | "em" | "figure" | "hgroup" | "i" | "ins" | "kbd"
        | "mark" | "output" | "p" | "pre" | "q" | "rp" | "rt" | "ruby" | "s" | "samp" | "small"
        | "span" | "strong" | "sub" | "sup" | "svg" | "table" | "tbody" | "td" | "tfoot" | "th"
        | "thead" | "time" | "tr" | "u" | "var" => return None,
        // Elements that take no role beyond their implicit one.
        "base" | "body" | "caption" | "col" | "colgroup" | "datalist" | "dd" | "details"
        | "head" | "html" | "label" | "legend" | "link" | "main" | "map" | "math" | "meta"
        | "meter" | "noscript" | "optgroup" | "option" | "param" | "picture" | "progress"
        | "script" | "select" | "slot" | "source" | "style" | "summary" | "template"
        | "textarea" | "title" | "track" => &[],
        _ => return None,
    };
    Some(list)
}
