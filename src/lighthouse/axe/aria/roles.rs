//! WAI-ARIA 1.2 facts for the ARIA rules: roles with their superclasses, states and properties,
//! required and owned children, required context, name-from-content, prohibited attributes and
//! deprecation; the attribute value types; and the ARIA-in-HTML role restrictions (which roles an
//! element may take, and the role an element has without a `role` attribute).
//!
//! These are facts of the WAI-ARIA 1.2 and HTML-AAM specifications, written once here and read by
//! every ARIA rule and by the name rules.

use crate::dom::Element;

/// One role of the taxonomy. `supers` lists the superclass roles whose states and properties
/// the role inherits; `attrs` are the role's own supported states and properties.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RoleSpec {
    pub name: &'static str,
    /// `abstract`, `widget`, `composite`, `structure`, `landmark`, `window`, `input`, `range`,
    /// `select` or `command`.
    pub kind: &'static str,
    pub supers: &'static [&'static str],
    pub attrs: &'static [&'static str],
    pub required: &'static [&'static str],
    /// Roles that must own this role (any of them satisfies the requirement).
    pub owned: &'static [&'static str],
    /// Roles one of whose ancestors must be this role's context.
    pub context: &'static [&'static str],
    pub name_from_content: bool,
    pub name_required: bool,
    pub prohibited: &'static [&'static str],
    pub deprecated: bool,
    pub children_presentational: bool,
}

impl RoleSpec {
    const fn new(
        name: &'static str,
        kind: &'static str,
        supers: &'static [&'static str],
        attrs: &'static [&'static str],
    ) -> Self {
        RoleSpec {
            name,
            kind,
            supers,
            attrs,
            required: &[],
            owned: &[],
            context: &[],
            name_from_content: false,
            name_required: false,
            prohibited: &[],
            deprecated: false,
            children_presentational: false,
        }
    }
    const fn required(mut self, v: &'static [&'static str]) -> Self {
        self.required = v;
        self
    }
    const fn owned(mut self, v: &'static [&'static str]) -> Self {
        self.owned = v;
        self
    }
    const fn context(mut self, v: &'static [&'static str]) -> Self {
        self.context = v;
        self
    }
    const fn prohibited(mut self, v: &'static [&'static str]) -> Self {
        self.prohibited = v;
        self
    }
    const fn from_content(mut self) -> Self {
        self.name_from_content = true;
        self
    }
    const fn name_required(mut self) -> Self {
        self.name_required = true;
        self
    }
    const fn deprecated(mut self) -> Self {
        self.deprecated = true;
        self
    }
    const fn presentational_children(mut self) -> Self {
        self.children_presentational = true;
        self
    }
}

const NAMING_PROHIBITED: &[&str] = &["aria-label", "aria-labelledby"];

/// Every role. Document-structure (`doc-*`) and graphics roles are listed too.
pub(crate) static ROLES: &[RoleSpec] = &[
    // Abstract roles: never used directly in a `role` attribute.
    RoleSpec::new("command", "abstract", &["widget"], &[]),
    RoleSpec::new("composite", "abstract", &["widget"], &[]),
    RoleSpec::new("input", "abstract", &["widget"], &[]),
    RoleSpec::new("landmark", "abstract", &["section"], &[]),
    RoleSpec::new("range", "abstract", &["widget"], &[]),
    RoleSpec::new("roletype", "abstract", &[], &[]),
    RoleSpec::new("section", "abstract", &["structure"], &[]).from_content(),
    RoleSpec::new("sectionhead", "abstract", &["structure"], &[]).from_content(),
    RoleSpec::new("select", "abstract", &["composite", "group"], &[]),
    RoleSpec::new("structure", "abstract", &["roletype"], &[]),
    RoleSpec::new("widget", "abstract", &["roletype"], &[]),
    RoleSpec::new("window", "abstract", &["roletype"], &[]),
    // Concrete roles.
    RoleSpec::new("alert", "structure", &["section"], &["aria-expanded"]),
    RoleSpec::new(
        "alertdialog",
        "window",
        &["alert", "dialog"],
        &["aria-expanded", "aria-modal"],
    )
    .name_required(),
    RoleSpec::new(
        "application",
        "landmark",
        &["structure"],
        &["aria-activedescendant", "aria-expanded"],
    )
    .name_required(),
    RoleSpec::new(
        "article",
        "structure",
        &["document"],
        &["aria-posinset", "aria-setsize", "aria-expanded"],
    ),
    RoleSpec::new("banner", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new("blockquote", "structure", &["section"], &[]),
    RoleSpec::new(
        "button",
        "widget",
        &["command"],
        &["aria-expanded", "aria-pressed"],
    )
    .name_required()
    .from_content()
    .presentational_children(),
    RoleSpec::new("caption", "structure", &["section"], &[])
        .context(&["figure", "table", "grid", "treegrid"])
        .prohibited(NAMING_PROHIBITED),
    RoleSpec::new(
        "cell",
        "structure",
        &["section"],
        &[
            "aria-colindex",
            "aria-colspan",
            "aria-rowindex",
            "aria-rowspan",
            "aria-expanded",
        ],
    )
    .context(&["row"])
    .from_content(),
    RoleSpec::new(
        "checkbox",
        "widget",
        &["input"],
        &["aria-readonly", "aria-expanded", "aria-required"],
    )
    .required(&["aria-checked"])
    .name_required()
    .from_content()
    .presentational_children(),
    RoleSpec::new("code", "structure", &["section"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new(
        "columnheader",
        "structure",
        &["cell", "gridcell", "sectionhead"],
        &[
            "aria-sort",
            "aria-colindex",
            "aria-colspan",
            "aria-expanded",
            "aria-readonly",
            "aria-required",
            "aria-rowindex",
            "aria-rowspan",
            "aria-selected",
        ],
    )
    .context(&["row"])
    .from_content(),
    RoleSpec::new(
        "combobox",
        "widget",
        &["select"],
        &[
            "aria-owns",
            "aria-autocomplete",
            "aria-readonly",
            "aria-required",
            "aria-activedescendant",
            "aria-orientation",
        ],
    )
    .required(&["aria-expanded", "aria-controls"])
    .name_required(),
    RoleSpec::new(
        "comment",
        "structure",
        &["article"],
        &["aria-level", "aria-posinset", "aria-setsize"],
    ),
    RoleSpec::new(
        "complementary",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new("contentinfo", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new("definition", "structure", &["section"], &["aria-expanded"]),
    RoleSpec::new("deletion", "structure", &["section"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new(
        "dialog",
        "window",
        &["window"],
        &["aria-expanded", "aria-modal"],
    )
    .name_required(),
    RoleSpec::new("directory", "structure", &["list"], &["aria-expanded"])
        .from_content()
        .deprecated(),
    RoleSpec::new("document", "structure", &["structure"], &["aria-expanded"]),
    RoleSpec::new("emphasis", "structure", &["section"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new("feed", "structure", &["list"], &["aria-expanded"]).owned(&["article"]),
    RoleSpec::new("figure", "structure", &["section"], &["aria-expanded"]).from_content(),
    RoleSpec::new("form", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new("generic", "structure", &["structure"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new(
        "grid",
        "composite",
        &["composite", "table"],
        &[
            "aria-level",
            "aria-multiselectable",
            "aria-readonly",
            "aria-activedescendant",
            "aria-colcount",
            "aria-expanded",
            "aria-rowcount",
        ],
    )
    .owned(&["rowgroup", "row"]),
    RoleSpec::new(
        "gridcell",
        "widget",
        &["cell", "widget"],
        &[
            "aria-readonly",
            "aria-required",
            "aria-selected",
            "aria-colindex",
            "aria-colspan",
            "aria-expanded",
            "aria-rowindex",
            "aria-rowspan",
        ],
    )
    .context(&["row"])
    .from_content(),
    RoleSpec::new(
        "group",
        "structure",
        &["section"],
        &["aria-activedescendant", "aria-expanded"],
    ),
    RoleSpec::new("heading", "structure", &["sectionhead"], &["aria-expanded"])
        .required(&["aria-level"])
        .from_content(),
    RoleSpec::new("img", "structure", &["section"], &["aria-expanded"])
        .name_required()
        .presentational_children(),
    RoleSpec::new("insertion", "structure", &["section"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new("link", "widget", &["command"], &["aria-expanded"])
        .name_required()
        .from_content(),
    RoleSpec::new("list", "structure", &["section"], &["aria-expanded"]).owned(&["listitem"]),
    RoleSpec::new(
        "listbox",
        "widget",
        &["select"],
        &[
            "aria-multiselectable",
            "aria-readonly",
            "aria-required",
            "aria-activedescendant",
            "aria-expanded",
            "aria-orientation",
        ],
    )
    .owned(&["group", "option"])
    .name_required(),
    RoleSpec::new(
        "listitem",
        "structure",
        &["section"],
        &[
            "aria-level",
            "aria-posinset",
            "aria-setsize",
            "aria-expanded",
        ],
    )
    .context(&["list"])
    .from_content(),
    RoleSpec::new("log", "structure", &["section"], &["aria-expanded"]),
    RoleSpec::new("main", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new("marquee", "structure", &["section"], &["aria-expanded"]),
    RoleSpec::new("math", "structure", &["section"], &["aria-expanded"]).presentational_children(),
    RoleSpec::new("mark", "structure", &["section"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new(
        "menu",
        "composite",
        &["select"],
        &["aria-activedescendant", "aria-expanded", "aria-orientation"],
    )
    .owned(&[
        "group",
        "menuitemradio",
        "menuitem",
        "menuitemcheckbox",
        "menu",
        "separator",
    ]),
    RoleSpec::new(
        "menubar",
        "composite",
        &["menu"],
        &["aria-activedescendant", "aria-expanded", "aria-orientation"],
    )
    .owned(&[
        "group",
        "menuitemradio",
        "menuitem",
        "menuitemcheckbox",
        "menu",
        "separator",
    ]),
    RoleSpec::new(
        "menuitem",
        "widget",
        &["command"],
        &["aria-posinset", "aria-setsize", "aria-expanded"],
    )
    .context(&["menu", "menubar", "group"])
    .name_required()
    .from_content(),
    RoleSpec::new(
        "menuitemcheckbox",
        "widget",
        &["checkbox", "menuitem"],
        &[
            "aria-expanded",
            "aria-posinset",
            "aria-readonly",
            "aria-setsize",
        ],
    )
    .required(&["aria-checked"])
    .context(&["menu", "menubar", "group"])
    .name_required()
    .from_content()
    .presentational_children(),
    RoleSpec::new(
        "menuitemradio",
        "widget",
        &["menuitemcheckbox", "radio"],
        &[
            "aria-expanded",
            "aria-posinset",
            "aria-readonly",
            "aria-setsize",
        ],
    )
    .required(&["aria-checked"])
    .context(&["menu", "menubar", "group"])
    .name_required()
    .from_content()
    .presentational_children(),
    RoleSpec::new(
        "meter",
        "structure",
        &["range"],
        &["aria-valuemax", "aria-valuemin", "aria-valuetext"],
    )
    .required(&["aria-valuenow"])
    .name_required()
    .presentational_children(),
    RoleSpec::new("navigation", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new("none", "structure", &["structure"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new("note", "structure", &["section"], &["aria-expanded"]),
    RoleSpec::new(
        "option",
        "widget",
        &["input"],
        &[
            "aria-selected",
            "aria-checked",
            "aria-posinset",
            "aria-setsize",
        ],
    )
    .context(&["group", "listbox"])
    .name_required()
    .from_content()
    .presentational_children(),
    RoleSpec::new("paragraph", "structure", &["section"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new("presentation", "structure", &["structure"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new(
        "progressbar",
        "widget",
        &["range"],
        &[
            "aria-expanded",
            "aria-valuemax",
            "aria-valuemin",
            "aria-valuenow",
            "aria-valuetext",
        ],
    )
    .name_required()
    .presentational_children(),
    RoleSpec::new(
        "radio",
        "widget",
        &["input"],
        &["aria-posinset", "aria-setsize", "aria-required"],
    )
    .required(&["aria-checked"])
    .name_required()
    .from_content()
    .presentational_children(),
    RoleSpec::new(
        "radiogroup",
        "composite",
        &["select"],
        &[
            "aria-readonly",
            "aria-required",
            "aria-activedescendant",
            "aria-expanded",
            "aria-orientation",
        ],
    ),
    RoleSpec::new("region", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new(
        "row",
        "structure",
        &["group", "widget"],
        &[
            "aria-colindex",
            "aria-level",
            "aria-rowindex",
            "aria-selected",
            "aria-activedescendant",
            "aria-expanded",
            "aria-posinset",
            "aria-setsize",
        ],
    )
    .context(&["grid", "rowgroup", "table", "treegrid"])
    .owned(&["cell", "columnheader", "gridcell", "rowheader"])
    .from_content(),
    RoleSpec::new("rowgroup", "structure", &["structure"], &[])
        .context(&["grid", "table", "treegrid"])
        .owned(&["row"])
        .from_content(),
    RoleSpec::new(
        "rowheader",
        "structure",
        &["cell", "gridcell", "sectionhead"],
        &[
            "aria-sort",
            "aria-colindex",
            "aria-colspan",
            "aria-expanded",
            "aria-readonly",
            "aria-required",
            "aria-rowindex",
            "aria-rowspan",
            "aria-selected",
        ],
    )
    .context(&["row"])
    .from_content(),
    RoleSpec::new(
        "scrollbar",
        "widget",
        &["range"],
        &[
            "aria-controls",
            "aria-orientation",
            "aria-valuemax",
            "aria-valuemin",
            "aria-valuetext",
        ],
    )
    .required(&["aria-valuenow"])
    .presentational_children(),
    RoleSpec::new("search", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new(
        "searchbox",
        "widget",
        &["textbox"],
        &[
            "aria-activedescendant",
            "aria-autocomplete",
            "aria-multiline",
            "aria-placeholder",
            "aria-readonly",
            "aria-required",
        ],
    )
    .name_required(),
    RoleSpec::new(
        "separator",
        "structure",
        &["structure", "widget"],
        &[
            "aria-valuemax",
            "aria-valuemin",
            "aria-orientation",
            "aria-valuetext",
        ],
    )
    .required(&["aria-valuenow"])
    .presentational_children(),
    RoleSpec::new(
        "slider",
        "widget",
        &["input", "range"],
        &[
            "aria-valuemax",
            "aria-valuemin",
            "aria-orientation",
            "aria-readonly",
            "aria-required",
            "aria-valuetext",
        ],
    )
    .required(&["aria-valuenow"])
    .name_required()
    .presentational_children(),
    RoleSpec::new(
        "spinbutton",
        "widget",
        &["composite", "input", "range"],
        &[
            "aria-valuemax",
            "aria-valuemin",
            "aria-readonly",
            "aria-required",
            "aria-activedescendant",
            "aria-valuetext",
            "aria-valuenow",
        ],
    )
    .name_required(),
    RoleSpec::new("status", "structure", &["section"], &["aria-expanded"]),
    RoleSpec::new("strong", "structure", &["section"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new("subscript", "structure", &["section"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new("superscript", "structure", &["section"], &[]).prohibited(NAMING_PROHIBITED),
    RoleSpec::new("suggestion", "structure", &["section"], &[])
        .owned(&["insertion", "deletion"])
        .prohibited(NAMING_PROHIBITED),
    RoleSpec::new(
        "switch",
        "widget",
        &["checkbox"],
        &["aria-expanded", "aria-readonly", "aria-required"],
    )
    .required(&["aria-checked"])
    .name_required()
    .from_content()
    .presentational_children(),
    RoleSpec::new(
        "tab",
        "widget",
        &["sectionhead", "widget"],
        &[
            "aria-posinset",
            "aria-selected",
            "aria-setsize",
            "aria-expanded",
        ],
    )
    .context(&["tablist"])
    .from_content()
    .presentational_children(),
    RoleSpec::new(
        "table",
        "structure",
        &["section"],
        &["aria-colcount", "aria-rowcount", "aria-expanded"],
    )
    .owned(&["rowgroup", "row"])
    .from_content(),
    RoleSpec::new(
        "tablist",
        "composite",
        &["composite"],
        &[
            "aria-level",
            "aria-multiselectable",
            "aria-orientation",
            "aria-activedescendant",
            "aria-expanded",
        ],
    )
    .owned(&["tab"]),
    RoleSpec::new("tabpanel", "structure", &["section"], &["aria-expanded"]),
    RoleSpec::new("term", "structure", &["section"], &["aria-expanded"]).from_content(),
    RoleSpec::new("text", "structure", &["section"], &[]).from_content(),
    RoleSpec::new(
        "textbox",
        "widget",
        &["input"],
        &[
            "aria-activedescendant",
            "aria-autocomplete",
            "aria-multiline",
            "aria-placeholder",
            "aria-readonly",
            "aria-required",
        ],
    )
    .name_required(),
    RoleSpec::new("time", "structure", &["section"], &[]),
    RoleSpec::new("timer", "structure", &["status"], &["aria-expanded"]),
    RoleSpec::new(
        "toolbar",
        "structure",
        &["group"],
        &["aria-orientation", "aria-activedescendant", "aria-expanded"],
    )
    .name_required(),
    RoleSpec::new("tooltip", "structure", &["section"], &["aria-expanded"]).from_content(),
    RoleSpec::new(
        "tree",
        "composite",
        &["select"],
        &[
            "aria-multiselectable",
            "aria-required",
            "aria-activedescendant",
            "aria-expanded",
            "aria-orientation",
        ],
    )
    .owned(&["group", "treeitem"]),
    RoleSpec::new(
        "treegrid",
        "composite",
        &["grid", "tree"],
        &[
            "aria-activedescendant",
            "aria-colcount",
            "aria-expanded",
            "aria-level",
            "aria-multiselectable",
            "aria-orientation",
            "aria-readonly",
            "aria-required",
            "aria-rowcount",
        ],
    )
    .owned(&["rowgroup", "row"]),
    RoleSpec::new(
        "treeitem",
        "widget",
        &["listitem", "option"],
        &[
            "aria-checked",
            "aria-expanded",
            "aria-level",
            "aria-posinset",
            "aria-selected",
            "aria-setsize",
        ],
    )
    .context(&["group", "tree"])
    .name_required()
    .from_content(),
    // Graphics roles (Graphics ARIA module).
    RoleSpec::new("graphics-document", "structure", &["document"], &[]).name_required(),
    RoleSpec::new("graphics-object", "structure", &["group"], &[]).from_content(),
    RoleSpec::new("graphics-symbol", "structure", &["img"], &[])
        .name_required()
        .presentational_children(),
    // Document-structure roles (Digital Publishing ARIA module).
    RoleSpec::new("doc-abstract", "section", &["section"], &["aria-expanded"]),
    RoleSpec::new(
        "doc-acknowledgments",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new(
        "doc-afterword",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new(
        "doc-appendix",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new("doc-backlink", "link", &["link"], &["aria-expanded"]).from_content(),
    RoleSpec::new(
        "doc-biblioentry",
        "listitem",
        &["listitem"],
        &[
            "aria-expanded",
            "aria-level",
            "aria-posinset",
            "aria-setsize",
        ],
    )
    .deprecated(),
    RoleSpec::new(
        "doc-bibliography",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new("doc-biblioref", "link", &["link"], &["aria-expanded"]).from_content(),
    RoleSpec::new("doc-chapter", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new("doc-colophon", "section", &["section"], &["aria-expanded"]),
    RoleSpec::new(
        "doc-conclusion",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new("doc-cover", "img", &["img"], &["aria-expanded"]),
    RoleSpec::new("doc-credit", "section", &["section"], &["aria-expanded"]),
    RoleSpec::new("doc-credits", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new(
        "doc-dedication",
        "section",
        &["section"],
        &["aria-expanded"],
    ),
    RoleSpec::new(
        "doc-endnote",
        "listitem",
        &["listitem"],
        &[
            "aria-expanded",
            "aria-level",
            "aria-posinset",
            "aria-setsize",
        ],
    )
    .deprecated(),
    RoleSpec::new(
        "doc-endnotes",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new("doc-epigraph", "section", &["section"], &["aria-expanded"]),
    RoleSpec::new(
        "doc-epilogue",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new("doc-errata", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new("doc-example", "section", &["section"], &["aria-expanded"]),
    RoleSpec::new("doc-footnote", "section", &["section"], &["aria-expanded"]),
    RoleSpec::new(
        "doc-foreword",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new(
        "doc-glossary",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new("doc-glossref", "link", &["link"], &["aria-expanded"]).from_content(),
    RoleSpec::new("doc-index", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new(
        "doc-introduction",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new("doc-noteref", "link", &["link"], &["aria-expanded"]).from_content(),
    RoleSpec::new("doc-notice", "note", &["note"], &["aria-expanded"]),
    RoleSpec::new(
        "doc-pagebreak",
        "separator",
        &["separator"],
        &["aria-expanded"],
    ),
    RoleSpec::new(
        "doc-pagelist",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new("doc-part", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new("doc-preface", "landmark", &["landmark"], &["aria-expanded"]),
    RoleSpec::new(
        "doc-prologue",
        "landmark",
        &["landmark"],
        &["aria-expanded"],
    ),
    RoleSpec::new("doc-pullquote", "section", &["section"], &["aria-expanded"]),
    RoleSpec::new("doc-qna", "section", &["section"], &["aria-expanded"]),
    RoleSpec::new(
        "doc-subtitle",
        "sectionhead",
        &["sectionhead"],
        &["aria-expanded"],
    )
    .from_content(),
    RoleSpec::new("doc-tip", "section", &["section"], &["aria-expanded"]),
    RoleSpec::new("doc-toc", "landmark", &["landmark"], &["aria-expanded"]),
];

/// Looks a role up by its exact (case-sensitive) token.
pub(crate) fn role_spec(name: &str) -> Option<&'static RoleSpec> {
    ROLES.iter().find(|r| r.name == name)
}

/// The role token as a static string, when it is a known role (abstract ones included).
pub(crate) fn known_role(token: &str) -> Option<&'static str> {
    role_spec(token).map(|r| r.name)
}

/// Every state and property the role supports, own and inherited from its superclasses. The
/// walk is bounded so a malformed table cannot loop.
pub(crate) fn supported_attrs(role: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    let mut stack: Vec<(&str, u8)> = vec![(role, 0)];
    while let Some((name, depth)) = stack.pop() {
        let Some(spec) = role_spec(name) else {
            continue;
        };
        for a in spec.attrs {
            if !out.contains(a) {
                out.push(a);
            }
        }
        if depth < 8 {
            for s in spec.supers {
                stack.push((s, depth + 1));
            }
        }
    }
    out
}

/// Value types of the states and properties (WAI-ARIA 1.2, section 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ValueKind {
    Boolean,
    /// One of the listed tokens.
    Token(&'static [&'static str]),
    /// A space-separated list of the listed tokens.
    Tokens(&'static [&'static str]),
    /// The id of an element in the document.
    IdRef,
    /// A space-separated list of ids, at least one of which must exist.
    IdRefs,
    /// An integer at least this large.
    Int(i64),
    Decimal,
    Text,
}

/// One state or property.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AttrSpec {
    pub name: &'static str,
    pub kind: ValueKind,
    /// An empty value is accepted.
    pub empty_ok: bool,
    /// Global: allowed on every role.
    pub global: bool,
}

const TRI_UNDEF: &[&str] = &["true", "false", "undefined"];

/// Every `aria-*` state and property of ARIA 1.2 that the rules know.
pub(crate) static ATTRS: &[AttrSpec] = &[
    AttrSpec {
        name: "aria-activedescendant",
        kind: ValueKind::IdRef,
        empty_ok: true,
        global: false,
    },
    AttrSpec {
        name: "aria-atomic",
        kind: ValueKind::Boolean,
        empty_ok: false,
        global: true,
    },
    AttrSpec {
        name: "aria-autocomplete",
        kind: ValueKind::Token(&["inline", "list", "both", "none"]),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-braillelabel",
        kind: ValueKind::Text,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-brailleroledescription",
        kind: ValueKind::Text,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-busy",
        kind: ValueKind::Boolean,
        empty_ok: false,
        global: true,
    },
    AttrSpec {
        name: "aria-checked",
        kind: ValueKind::Token(&["false", "mixed", "true", "undefined"]),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-colcount",
        kind: ValueKind::Int(-1),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-colindex",
        kind: ValueKind::Int(1),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-colspan",
        kind: ValueKind::Int(1),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-controls",
        kind: ValueKind::IdRefs,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-current",
        kind: ValueKind::Token(&["page", "step", "location", "date", "time", "true", "false"]),
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-describedby",
        kind: ValueKind::IdRefs,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-description",
        kind: ValueKind::Text,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-details",
        kind: ValueKind::IdRef,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-disabled",
        kind: ValueKind::Boolean,
        empty_ok: false,
        global: true,
    },
    AttrSpec {
        name: "aria-dropeffect",
        kind: ValueKind::Tokens(&["copy", "execute", "link", "move", "none", "popup"]),
        empty_ok: false,
        global: true,
    },
    AttrSpec {
        name: "aria-errormessage",
        kind: ValueKind::IdRef,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-expanded",
        kind: ValueKind::Token(TRI_UNDEF),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-flowto",
        kind: ValueKind::IdRefs,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-grabbed",
        kind: ValueKind::Token(TRI_UNDEF),
        empty_ok: false,
        global: true,
    },
    AttrSpec {
        name: "aria-haspopup",
        kind: ValueKind::Token(&["true", "false", "menu", "listbox", "tree", "grid", "dialog"]),
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-hidden",
        kind: ValueKind::Token(TRI_UNDEF),
        empty_ok: false,
        global: true,
    },
    AttrSpec {
        name: "aria-invalid",
        kind: ValueKind::Token(&["grammar", "false", "spelling", "true"]),
        empty_ok: false,
        global: true,
    },
    AttrSpec {
        name: "aria-keyshortcuts",
        kind: ValueKind::Text,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-label",
        kind: ValueKind::Text,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-labelledby",
        kind: ValueKind::IdRefs,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-level",
        kind: ValueKind::Int(1),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-live",
        kind: ValueKind::Token(&["assertive", "off", "polite"]),
        empty_ok: false,
        global: true,
    },
    AttrSpec {
        name: "aria-modal",
        kind: ValueKind::Boolean,
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-multiline",
        kind: ValueKind::Boolean,
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-multiselectable",
        kind: ValueKind::Boolean,
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-orientation",
        kind: ValueKind::Token(&["horizontal", "undefined", "vertical"]),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-owns",
        kind: ValueKind::IdRefs,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-placeholder",
        kind: ValueKind::Text,
        empty_ok: true,
        global: false,
    },
    AttrSpec {
        name: "aria-posinset",
        kind: ValueKind::Int(1),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-pressed",
        kind: ValueKind::Token(&["false", "mixed", "true", "undefined"]),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-readonly",
        kind: ValueKind::Boolean,
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-relevant",
        kind: ValueKind::Tokens(&["additions", "all", "removals", "text"]),
        empty_ok: false,
        global: true,
    },
    AttrSpec {
        name: "aria-required",
        kind: ValueKind::Boolean,
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-roledescription",
        kind: ValueKind::Text,
        empty_ok: true,
        global: true,
    },
    AttrSpec {
        name: "aria-rowcount",
        kind: ValueKind::Int(-1),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-rowindex",
        kind: ValueKind::Int(1),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-rowspan",
        kind: ValueKind::Int(0),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-selected",
        kind: ValueKind::Token(&["false", "true", "undefined"]),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-setsize",
        kind: ValueKind::Int(-1),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-sort",
        kind: ValueKind::Token(&["ascending", "descending", "none", "other"]),
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-valuemax",
        kind: ValueKind::Decimal,
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-valuemin",
        kind: ValueKind::Decimal,
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-valuenow",
        kind: ValueKind::Decimal,
        empty_ok: false,
        global: false,
    },
    AttrSpec {
        name: "aria-valuetext",
        kind: ValueKind::Text,
        empty_ok: true,
        global: false,
    },
];

/// The state or property named `name`, when it is a known ARIA attribute.
pub(crate) fn attr_spec(name: &str) -> Option<&'static AttrSpec> {
    ATTRS.iter().find(|a| a.name == name)
}

/// Every attribute of the role: the global states and properties plus those the role supports
/// (inherited ones included) and its required ones.
pub(crate) fn allowed_attrs(role: Option<&str>) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = ATTRS.iter().filter(|a| a.global).map(|a| a.name).collect();
    if let Some(role) = role {
        for a in supported_attrs(role) {
            if !out.contains(&a) {
                out.push(a);
            }
        }
        if let Some(spec) = role_spec(role) {
            for a in spec.required {
                if !out.contains(a) {
                    out.push(a);
                }
            }
        }
    }
    out
}

/// The explicit role of a `role` attribute: the first token that is a usable (non-abstract)
/// role, the way ARIA's fallback list works. `None` when no token is usable.
pub(crate) fn resolve_role_attr(raw: &str) -> Option<&'static str> {
    raw.split_whitespace().find_map(|t| {
        let spec = role_spec(t)?;
        (spec.kind != "abstract").then_some(spec.name)
    })
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_table_has_no_duplicates() {
        for (i, a) in ROLES.iter().enumerate() {
            assert!(
                !ROLES[i + 1..].iter().any(|b| b.name == a.name),
                "duplicate role {}",
                a.name
            );
        }
    }

    #[test]
    fn inherited_attrs_are_collected() {
        let attrs = supported_attrs("checkbox");
        assert!(attrs.contains(&"aria-required"));
        assert!(attrs.contains(&"aria-readonly"));
        assert!(!attrs.contains(&"aria-valuenow"));
    }

    #[test]
    fn abstract_roles_are_not_usable() {
        assert_eq!(resolve_role_attr("widget button"), Some("button"));
        assert_eq!(resolve_role_attr("widget"), None);
    }
}
