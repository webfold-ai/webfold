//! Rule concepts for the a11y family. A concept judges one page and returns one string per
//! problem. The table in `a11y.rs` maps incumbent rules onto concepts, and each row emits at
//! most one finding per page.
//!
//! Limits, by design: nothing here reads computed style, layout, focus state or external
//! stylesheets. Hidden elements (`hidden`, `aria-hidden="true"`, inline `display:none`) are
//! skipped where the incumbent skips them.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::aria;
use super::html::Doc;
use super::names::*;

/// One judged behaviour. Each variant has a summary and a `hits` function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Concept {
    ButtonName,
    IconControlName,
    LinkEmpty,
    LinkGeneric,
    FormLabel,
    FormMultipleLabels,
    LabelNameMismatch,
    HeadingOrder,
    EmptyHeading,
    MainLandmark,
    LandmarkUnique,
    SkipLink,
    TableHeaders,
    TableCaption,
    TableDuplicateName,
    TdHeaders,
    ThDataCells,
    VideoCaptions,
    AutoplayMedia,
    ZoomDisabled,
    PasteBlocked,
    AriaValidAttr,
    AriaValidValue,
    AriaRole,
    AriaDeprecatedRole,
    AriaRequiredAttr,
    AriaRequiredParent,
    AriaRequiredChildren,
    PresentationConflict,
    ImgDecorativeConflict,
    AriaHiddenBody,
    AriaHiddenFocus,
    CommandName,
    DialogName,
    InputFieldName,
    MeterName,
    ProgressName,
    ToggleName,
    TooltipName,
    AriaTextFocusable,
    TreeitemName,
    InputImageAlt,
    SelectName,
    SvgImgAlt,
    FrameTitle,
    ObjectAlt,
    AxeImageAlt,
    RedundantAlt,
    DefinitionList,
    Dlitem,
    ListStructure,
    ListitemParent,
    TabindexPositive,
    AccesskeyDup,
    DuplicateIdAll,
    DuplicateIdFocusable,
    AriaIdRef,
    HtmlLang,
    ValidLang,
    XmlLang,
    MetaRefresh,
    AutocompleteToken,
    InputType,
    IdenticalLinks,
}

impl Concept {
    /// Every concept, for the tests that check each one has a trigger and a clean case.
    #[cfg(test)]
    pub const ALL: &'static [Concept] = &[
        Concept::ButtonName,
        Concept::IconControlName,
        Concept::LinkEmpty,
        Concept::LinkGeneric,
        Concept::FormLabel,
        Concept::FormMultipleLabels,
        Concept::LabelNameMismatch,
        Concept::HeadingOrder,
        Concept::EmptyHeading,
        Concept::MainLandmark,
        Concept::LandmarkUnique,
        Concept::SkipLink,
        Concept::TableHeaders,
        Concept::TableCaption,
        Concept::TableDuplicateName,
        Concept::TdHeaders,
        Concept::ThDataCells,
        Concept::VideoCaptions,
        Concept::AutoplayMedia,
        Concept::ZoomDisabled,
        Concept::PasteBlocked,
        Concept::AriaValidAttr,
        Concept::AriaValidValue,
        Concept::AriaRole,
        Concept::AriaDeprecatedRole,
        Concept::AriaRequiredAttr,
        Concept::AriaRequiredParent,
        Concept::AriaRequiredChildren,
        Concept::PresentationConflict,
        Concept::ImgDecorativeConflict,
        Concept::AriaHiddenBody,
        Concept::AriaHiddenFocus,
        Concept::CommandName,
        Concept::DialogName,
        Concept::InputFieldName,
        Concept::MeterName,
        Concept::ProgressName,
        Concept::ToggleName,
        Concept::TooltipName,
        Concept::AriaTextFocusable,
        Concept::TreeitemName,
        Concept::InputImageAlt,
        Concept::SelectName,
        Concept::SvgImgAlt,
        Concept::FrameTitle,
        Concept::ObjectAlt,
        Concept::AxeImageAlt,
        Concept::RedundantAlt,
        Concept::DefinitionList,
        Concept::Dlitem,
        Concept::ListStructure,
        Concept::ListitemParent,
        Concept::TabindexPositive,
        Concept::AccesskeyDup,
        Concept::DuplicateIdAll,
        Concept::DuplicateIdFocusable,
        Concept::AriaIdRef,
        Concept::HtmlLang,
        Concept::ValidLang,
        Concept::XmlLang,
        Concept::MetaRefresh,
        Concept::AutocompleteToken,
        Concept::InputType,
        Concept::IdenticalLinks,
    ];

    /// The lead-in of the finding message.
    pub fn summary(self) -> &'static str {
        match self {
            Concept::ButtonName => "Buttons without an accessible name",
            Concept::IconControlName => "Interactive SVG without an accessible name",
            Concept::LinkEmpty => "Links without accessible text",
            Concept::LinkGeneric => "Links with generic text",
            Concept::FormLabel => "Form controls without a label",
            Concept::FormMultipleLabels => "Form controls with more than one label",
            Concept::LabelNameMismatch => "aria-label does not contain the visible text",
            Concept::HeadingOrder => "Heading levels skip",
            Concept::EmptyHeading => "Empty headings",
            Concept::MainLandmark => "Main landmark count is not one",
            Concept::LandmarkUnique => "Landmarks of one role without unique names",
            Concept::SkipLink => "No way to bypass repeated navigation",
            Concept::TableHeaders => "Data tables without th headers",
            Concept::TableCaption => "Data tables without a caption",
            Concept::TableDuplicateName => "Tables without unique accessible names",
            Concept::TdHeaders => "td headers attribute names no th in its table",
            Concept::ThDataCells => "th headers without data cells",
            Concept::VideoCaptions => "Videos without caption tracks",
            Concept::AutoplayMedia => "Autoplaying media with sound",
            Concept::ZoomDisabled => "Viewport restricts user zoom",
            Concept::PasteBlocked => "Authentication fields block paste",
            Concept::AriaValidAttr => "Unknown aria-* attributes",
            Concept::AriaValidValue => "Invalid ARIA attribute values",
            Concept::AriaRole => "Unknown ARIA roles",
            Concept::AriaDeprecatedRole => "Abstract or deprecated ARIA roles",
            Concept::AriaRequiredAttr => "Roles missing required ARIA attributes",
            Concept::AriaRequiredParent => "Roles under a parent role they do not allow",
            Concept::AriaRequiredChildren => "Container roles without required child roles",
            Concept::PresentationConflict => "role none or presentation on a named element",
            Concept::ImgDecorativeConflict => "Decorative image with an accessible name",
            Concept::AriaHiddenBody => "html or body is aria-hidden",
            Concept::AriaHiddenFocus => "Focusable content inside aria-hidden",
            Concept::CommandName => "Menu items without an accessible name",
            Concept::DialogName => "Dialogs without an accessible name",
            Concept::InputFieldName => "Text fields without an accessible name",
            Concept::MeterName => "Meters without an accessible name",
            Concept::ProgressName => "Progress bars without an accessible name",
            Concept::ToggleName => "Checkboxes, radios or switches without an accessible name",
            Concept::TooltipName => "Tooltips without accessible content",
            Concept::AriaTextFocusable => "role=text with focusable descendants",
            Concept::TreeitemName => "Tree items without an accessible name",
            Concept::InputImageAlt => "Image inputs without alt text",
            Concept::SelectName => "Select elements without an accessible name",
            Concept::SvgImgAlt => "SVG images without an accessible name",
            Concept::FrameTitle => "Frames without a title",
            Concept::ObjectAlt => "Object elements without alternative text",
            Concept::AxeImageAlt => "Images without an alt attribute",
            Concept::RedundantAlt => "Alt text repeats the file name or nearby text",
            Concept::DefinitionList => "Definition lists with invalid children",
            Concept::Dlitem => "dt or dd outside a definition list",
            Concept::ListStructure => "Lists with invalid children",
            Concept::ListitemParent => "li outside a list",
            Concept::TabindexPositive => "Positive tabindex values",
            Concept::AccesskeyDup => "Duplicate accesskey values",
            Concept::DuplicateIdAll => "Duplicate element ids",
            Concept::DuplicateIdFocusable => "Duplicate ids on focusable elements",
            Concept::AriaIdRef => "ARIA id references that are missing or duplicated",
            Concept::HtmlLang => "Missing or invalid lang on html",
            Concept::ValidLang => "Invalid lang attribute",
            Concept::XmlLang => "html lang and xml:lang disagree",
            Concept::MetaRefresh => "Meta refresh redirects",
            Concept::AutocompleteToken => "Email or tel field without its autocomplete token",
            Concept::InputType => "Field uses the wrong input type",
            Concept::IdenticalLinks => "Same link text leads to different destinations",
        }
    }

    /// One string per problem found on the page. Empty when the page passes.
    pub fn hits(self, doc: &Doc) -> Vec<String> {
        match self {
            Concept::ButtonName => button_name(doc),
            Concept::IconControlName => icon_control_name(doc),
            Concept::LinkEmpty => link_empty(doc),
            Concept::LinkGeneric => link_generic(doc),
            Concept::FormLabel => form_label(doc),
            Concept::FormMultipleLabels => form_multiple_labels(doc),
            Concept::LabelNameMismatch => label_name_mismatch(doc),
            Concept::HeadingOrder => heading_order(doc),
            Concept::EmptyHeading => empty_heading(doc),
            Concept::MainLandmark => main_landmark(doc),
            Concept::LandmarkUnique => landmark_unique(doc),
            Concept::SkipLink => skip_link(doc),
            Concept::TableHeaders => table_headers(doc),
            Concept::TableCaption => table_caption(doc),
            Concept::TableDuplicateName => table_duplicate_name(doc),
            Concept::TdHeaders => td_headers(doc),
            Concept::ThDataCells => th_data_cells(doc),
            Concept::VideoCaptions => video_captions(doc),
            Concept::AutoplayMedia => autoplay_media(doc),
            Concept::ZoomDisabled => zoom_disabled(doc),
            Concept::PasteBlocked => paste_blocked(doc),
            Concept::AriaValidAttr => aria::invalid_attrs(doc),
            Concept::AriaValidValue => aria::invalid_values(doc),
            Concept::AriaRole => aria::invalid_roles(doc),
            Concept::AriaDeprecatedRole => aria::deprecated_roles(doc),
            Concept::AriaRequiredAttr => aria::required_attr_missing(doc),
            Concept::AriaRequiredParent => aria::required_parent_missing(doc),
            Concept::AriaRequiredChildren => aria::required_child_missing(doc),
            Concept::PresentationConflict => aria::presentation_conflict(doc),
            Concept::ImgDecorativeConflict => aria::decorative_img_named(doc),
            Concept::AriaHiddenBody => aria::hidden_body(doc),
            Concept::AriaHiddenFocus => aria::focusable_in_hidden(doc),
            Concept::CommandName => command_name(doc),
            Concept::DialogName => dialog_name(doc),
            Concept::InputFieldName => input_field_name(doc),
            Concept::MeterName => meter_name(doc),
            Concept::ProgressName => progress_name(doc),
            Concept::ToggleName => toggle_name(doc),
            Concept::TooltipName => tooltip_name(doc),
            Concept::AriaTextFocusable => aria_text_focusable(doc),
            Concept::TreeitemName => treeitem_name(doc),
            Concept::InputImageAlt => input_image_alt(doc),
            Concept::SelectName => select_name(doc),
            Concept::SvgImgAlt => svg_img_alt(doc),
            Concept::FrameTitle => frame_title(doc),
            Concept::ObjectAlt => object_alt(doc),
            Concept::AxeImageAlt => axe_image_alt(doc),
            Concept::RedundantAlt => redundant_alt(doc),
            Concept::DefinitionList => definition_list(doc),
            Concept::Dlitem => dlitem(doc),
            Concept::ListStructure => list_structure(doc),
            Concept::ListitemParent => listitem_parent(doc),
            Concept::TabindexPositive => tabindex_positive(doc),
            Concept::AccesskeyDup => accesskey_dup(doc),
            Concept::DuplicateIdAll => duplicate_ids(doc, false),
            Concept::DuplicateIdFocusable => duplicate_ids(doc, true),
            Concept::AriaIdRef => aria::dangling_or_duplicate_refs(doc),
            Concept::HtmlLang => html_lang(doc),
            Concept::ValidLang => valid_lang(doc),
            Concept::XmlLang => xml_lang(doc),
            Concept::MetaRefresh => meta_refresh(doc),
            Concept::AutocompleteToken => autocomplete_token(doc),
            Concept::InputType => input_type(doc),
            Concept::IdenticalLinks => identical_links(doc),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Shared helpers
// ─────────────────────────────────────────────────────────────────────────────

/// Elements that are in the accessibility tree.
pub(super) fn visible(doc: &Doc) -> impl Iterator<Item = usize> + '_ {
    doc.all().filter(move |&i| !doc.is_hidden(i))
}

/// Lowercase, punctuation removed at every position, whitespace collapsed.
pub(super) fn norm_words(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() || c.is_whitespace() {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lowercase and collapsed, punctuation kept.
pub(super) fn norm_plain(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(super) fn is_presentational(doc: &Doc, i: usize) -> bool {
    matches!(doc.role(i).as_deref(), Some("none" | "presentation"))
}

pub(super) fn has_name_attr(doc: &Doc, i: usize) -> bool {
    doc.attr_text(i, "aria-label").is_some() || !doc.labelledby_text(i).is_empty()
}

/// Whether a `href` is a real destination: not a fragment and not `javascript:`.
pub(super) fn has_destination(doc: &Doc, i: usize) -> bool {
    doc.attr(i, "href").is_some_and(|h| {
        let h = h.trim();
        !h.is_empty() && !h.starts_with('#') && !h.to_ascii_lowercase().starts_with("javascript:")
    })
}

pub(super) fn sample(doc: &Doc, i: usize) -> String {
    doc.describe(i)
}

// ─────────────────────────────────────────────────────────────────────────────
// Headings, landmarks, skip links
// ─────────────────────────────────────────────────────────────────────────────

fn heading_level(tag: &str) -> Option<u8> {
    match tag {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

fn heading_order(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    let mut prev: Option<u8> = None;
    for i in visible(doc) {
        let Some(level) = heading_level(doc.tag(i)) else {
            continue;
        };
        if let Some(p) = prev {
            if level > p + 1 {
                out.push(format!("H{p} followed by H{level}"));
            }
        }
        prev = Some(level);
    }
    out
}

fn empty_heading(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| heading_level(doc.tag(i)).is_some() && doc.name_of(i, false).is_empty())
        .map(|i| sample(doc, i))
        .collect()
}

fn is_main(doc: &Doc, i: usize) -> bool {
    doc.tag(i) == "main" || doc.role(i).as_deref() == Some("main")
}

fn main_landmark(doc: &Doc) -> Vec<String> {
    let n = doc.all().filter(|&i| is_main(doc, i)).count();
    match n {
        0 => vec!["no <main> landmark".to_string()],
        1 => Vec::new(),
        n => vec![format!("{n} main landmarks")],
    }
}

fn landmark_role(doc: &Doc, i: usize) -> Option<&'static str> {
    match aria::effective_role(doc, i)? {
        "navigation" => Some("navigation"),
        "complementary" => Some("complementary"),
        "region" => Some("region"),
        "search" => Some("search"),
        _ => None,
    }
}

/// A landmark's name: `aria-label`, else `aria-labelledby` text. Content does not name a landmark.
fn landmark_name(doc: &Doc, i: usize) -> String {
    doc.attr_text(i, "aria-label")
        .unwrap_or_else(|| doc.labelledby_text(i))
}

fn landmark_unique(doc: &Doc) -> Vec<String> {
    let mut groups: HashMap<&'static str, Vec<String>> = HashMap::new();
    for i in visible(doc) {
        if let Some(role) = landmark_role(doc, i) {
            groups.entry(role).or_default().push(landmark_name(doc, i));
        }
    }
    let mut out = Vec::new();
    let mut roles: Vec<&&str> = groups.keys().collect();
    roles.sort();
    for role in roles {
        let names = &groups[*role];
        if names.len() < 2 {
            continue;
        }
        let mut seen: HashSet<&str> = HashSet::new();
        let dup = names.iter().any(|n| !seen.insert(n.as_str()));
        if dup {
            out.push(format!("{} {role} landmarks share a name", names.len()));
        }
    }
    out
}

fn skip_link(doc: &Doc) -> Vec<String> {
    let mut has_skip = false;
    for i in doc.all() {
        if doc.tag(i) != "a" || !doc.has(i, "href") {
            continue;
        }
        let href = doc
            .attr(i, "href")
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let class = doc.attr(i, "class").unwrap_or("").to_ascii_lowercase();
        let by_href = ["#main", "#content", "#skip"]
            .iter()
            .any(|p| href.starts_with(p));
        let by_class = ["skip-link", "skip-to-content", "skip-nav"]
            .iter()
            .any(|c| class.contains(c));
        let text = norm_words(&doc.text(i));
        let by_text = href.starts_with('#')
            && ["skip", "jump to content", "go to main"]
                .iter()
                .any(|p| text.contains(p));
        if by_href || by_class || by_text {
            has_skip = true;
            break;
        }
    }
    if has_skip {
        return Vec::new();
    }
    let main = doc.all().any(|i| is_main(doc, i));
    let nav = doc
        .all()
        .any(|i| doc.tag(i) == "nav" || doc.role(i).as_deref() == Some("navigation"));
    let body = doc
        .all()
        .find(|&i| doc.tag(i) == "body")
        .and_then(|i| doc.elems.get(i))
        .map_or(0, |e| e.offset);
    let early_heading = doc.all().any(|i| {
        matches!(doc.tag(i), "h1" | "h2")
            && doc.elems.get(i).is_some_and(|e| e.offset < body + 2000)
    });
    if main && (nav || early_heading) {
        Vec::new()
    } else {
        vec![
            "no skip link, and no main landmark with a navigation landmark or early heading"
                .to_string(),
        ]
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Tables
// ─────────────────────────────────────────────────────────────────────────────

fn data_tables(doc: &Doc) -> Vec<usize> {
    visible(doc)
        .filter(|&i| {
            doc.tag(i) == "table"
                && !matches!(doc.role(i).as_deref(), Some("presentation" | "none"))
        })
        .collect()
}

fn table_headers(doc: &Doc) -> Vec<String> {
    data_tables(doc)
        .into_iter()
        .filter(|&t| !doc.descendants(t).into_iter().any(|d| doc.tag(d) == "th"))
        .map(|t| format!("table without <th> headers ({})", sample(doc, t)))
        .collect()
}

fn table_caption(doc: &Doc) -> Vec<String> {
    data_tables(doc)
        .into_iter()
        .filter(|&t| doc.descendants(t).into_iter().any(|d| doc.tag(d) == "th"))
        .filter(|&t| {
            !doc.child_elems(t)
                .into_iter()
                .any(|c| doc.tag(c) == "caption")
        })
        .map(|t| format!("data table without <caption> ({})", sample(doc, t)))
        .collect()
}

fn table_duplicate_name(doc: &Doc) -> Vec<String> {
    let tables = data_tables(doc);
    if tables.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    let mut unnamed = 0usize;
    for &t in &tables {
        let name = doc
            .attr_text(t, "aria-label")
            .or_else(|| Some(doc.labelledby_text(t)).filter(|s| !s.is_empty()))
            .or_else(|| {
                let c = doc.child_text(t, "caption");
                (!c.is_empty()).then_some(c)
            });
        match name {
            Some(n) => *names.entry(norm_plain(&n)).or_insert(0) += 1,
            None => unnamed += 1,
        }
    }
    for (name, n) in names {
        if n > 1 {
            out.push(format!("\"{name}\" names {n} tables"));
        }
    }
    if unnamed > 0 {
        out.push(format!("{unnamed} table(s) without accessible names"));
    }
    out
}

fn td_headers(doc: &Doc) -> Vec<String> {
    let mut ids_by_table: HashMap<usize, HashSet<String>> = HashMap::new();
    let mut out = Vec::new();
    for i in visible(doc) {
        if !matches!(doc.tag(i), "td" | "th") {
            continue;
        }
        let Some(refs) = doc.attr(i, "headers") else {
            continue;
        };
        let Some(table) = doc
            .ancestors(i)
            .into_iter()
            .find(|&a| doc.tag(a) == "table")
        else {
            continue;
        };
        let ids = ids_by_table.entry(table).or_insert_with(|| {
            doc.descendants(table)
                .into_iter()
                .filter(|&d| doc.tag(d) == "th")
                .filter_map(|d| doc.attr(d, "id").map(str::to_string))
                .collect()
        });
        for id in refs.split_whitespace() {
            if !ids.contains(id) {
                out.push(format!(
                    "{} references no th with id \"{id}\"",
                    sample(doc, i)
                ));
            }
        }
    }
    out
}

fn span(doc: &Doc, cell: usize, attr: &str, max: usize) -> usize {
    doc.attr(cell, attr)
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, max)
}

/// Builds each table's grid with spans and reports `th` cells with no `td` in their row or
/// column. Nested tables keep their own grids.
fn th_data_cells(doc: &Doc) -> Vec<String> {
    const MAX_SLOTS: usize = 1_000_000;
    let mut out = Vec::new();
    for table in data_tables(doc) {
        let rows: Vec<usize> = doc
            .descendants(table)
            .into_iter()
            .filter(|&d| doc.tag(d) == "tr" && nearest_table(doc, d) == Some(table))
            .collect();
        let mut slots: HashMap<(usize, usize), bool> = HashMap::new(); // (row, col) -> is td
        let mut origins: Vec<(usize, usize, usize)> = Vec::new(); // (row, col, cell) of th
        let mut placed = 0usize;
        'rows: for (r, &tr) in rows.iter().enumerate() {
            let mut c = 0usize;
            for cell in doc.child_elems(tr) {
                if !matches!(doc.tag(cell), "td" | "th") {
                    continue;
                }
                while slots.contains_key(&(r, c)) {
                    c += 1;
                }
                let cols = span(doc, cell, "colspan", 1000);
                let rows_span = span(doc, cell, "rowspan", 65534)
                    .min(rows.len().saturating_sub(r))
                    .max(1);
                let is_td = doc.tag(cell) == "td";
                for dr in 0..rows_span {
                    for dc in 0..cols {
                        placed += 1;
                        if placed > MAX_SLOTS {
                            break 'rows;
                        }
                        slots.insert((r + dr, c + dc), is_td);
                    }
                }
                if !is_td {
                    origins.push((r, c, cell));
                }
                c += cols;
            }
        }
        let mut row_has_td: HashSet<usize> = HashSet::new();
        let mut col_has_td: HashSet<usize> = HashSet::new();
        for (&(r, c), &is_td) in &slots {
            if is_td {
                row_has_td.insert(r);
                col_has_td.insert(c);
            }
        }
        for (r, c, cell) in origins {
            if !row_has_td.contains(&r) && !col_has_td.contains(&c) {
                let text = truncate(&doc.text(cell), 30);
                let label = if text.is_empty() {
                    format!("row {}, col {}", r + 1, c + 1)
                } else {
                    format!("\"{text}\"")
                };
                out.push(format!("th {label} has no data cells"));
            }
        }
    }
    out
}

fn nearest_table(doc: &Doc, i: usize) -> Option<usize> {
    doc.ancestors(i)
        .into_iter()
        .find(|&a| doc.tag(a) == "table")
}

// ─────────────────────────────────────────────────────────────────────────────
// Media, viewport, paste, refresh
// ─────────────────────────────────────────────────────────────────────────────

fn has_caption_track(doc: &Doc, video: usize) -> bool {
    doc.child_elems(video).into_iter().any(|c| {
        doc.tag(c) == "track"
            && doc.attr(c, "kind").is_some_and(|k| {
                matches!(
                    k.trim().to_ascii_lowercase().as_str(),
                    "captions" | "subtitles"
                )
            })
    })
}

fn video_captions(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.tag(i) == "video")
        .filter(|&i| {
            let decorative = doc
                .attr(i, "aria-hidden")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
                || (doc.has(i, "muted")
                    && !doc.has(i, "controls")
                    && (doc.has(i, "autoplay") || doc.has(i, "loop")));
            !decorative && !has_caption_track(doc, i)
        })
        .map(|i| {
            let src = doc
                .attr(i, "src")
                .or_else(|| {
                    doc.child_elems(i)
                        .into_iter()
                        .find(|&c| doc.tag(c) == "source")
                        .and_then(|c| doc.attr(c, "src"))
                })
                .map(|s| truncate(s, 50));
            match src {
                Some(s) => format!("video ({s})"),
                None => "inline video".to_string(),
            }
        })
        .collect()
}

fn autoplay_media(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| matches!(doc.tag(i), "audio" | "video"))
        .filter(|&i| doc.has(i, "autoplay") && !doc.has(i, "muted"))
        .map(|i| format!("{} autoplays with sound", sample(doc, i)))
        .collect()
}

fn zoom_disabled(doc: &Doc) -> Vec<String> {
    let Some(meta) = doc.all().find(|&i| {
        doc.tag(i) == "meta"
            && doc
                .attr(i, "name")
                .is_some_and(|n| n.trim().eq_ignore_ascii_case("viewport"))
    }) else {
        return Vec::new();
    };
    let content = doc.attr(meta, "content").unwrap_or("");
    let mut out = Vec::new();
    for pair in content.split([',', ';']) {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase());
        match k.as_str() {
            "user-scalable" if matches!(v.as_str(), "no" | "0" | "false") => {
                out.push(format!("user-scalable={v}"));
            }
            "maximum-scale" if v.parse::<f64>().is_ok_and(|n| n < 5.0) => {
                out.push(format!("maximum-scale={v} (should be at least 5)"));
            }
            "minimum-scale" if v.parse::<f64>().is_ok_and(|n| n > 1.0) => {
                out.push(format!("minimum-scale={v}"));
            }
            _ => {}
        }
    }
    out
}

fn paste_blocked(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in visible(doc) {
        let auth_type = doc.tag(i) == "input"
            && doc
                .attr(i, "type")
                .is_some_and(|t| t.eq_ignore_ascii_case("password"));
        let auth_token = doc.attr(i, "autocomplete").is_some_and(|a| {
            let a = a.to_ascii_lowercase();
            ["current-password", "new-password", "one-time-code"]
                .iter()
                .any(|t| a.contains(t))
        });
        if !(auth_type || auth_token) || !matches!(doc.tag(i), "input" | "textarea") {
            continue;
        }
        let Some(onpaste) = doc.attr(i, "onpaste") else {
            continue;
        };
        let squashed: String = onpaste
            .to_ascii_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let blocks = [
            "returnfalse",
            "return!1",
            "preventdefault",
            "event.returnvalue=false",
            "event.returnvalue=!1",
        ]
        .iter()
        .any(|p| squashed.contains(p));
        if blocks {
            out.push(format!("{} blocks paste", sample(doc, i)));
        }
    }
    out
}

fn meta_refresh(doc: &Doc) -> Vec<String> {
    let Some(meta) = doc.all().find(|&i| {
        doc.tag(i) == "meta"
            && doc
                .attr(i, "http-equiv")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("refresh"))
    }) else {
        return Vec::new();
    };
    let content = doc.attr(meta, "content").unwrap_or("");
    let lower = content.to_ascii_lowercase();
    let Some(url_at) = lower.find("url=") else {
        return Vec::new();
    };
    let delay = content[..url_at].trim().trim_end_matches(';').trim();
    if delay == "0" || delay.parse::<f64>().is_ok_and(|d| d == 0.0) {
        vec!["immediate redirect by meta refresh".to_string()]
    } else {
        vec![format!("meta refresh redirects after {delay} s")]
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Lists, ids, keyboard
// ─────────────────────────────────────────────────────────────────────────────

fn definition_list(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for dl in visible(doc).filter(|&i| doc.tag(i) == "dl") {
        'dl: for c in doc.child_elems(dl) {
            match doc.tag(c) {
                "dt" | "dd" | "script" | "template" => {}
                "div" => {
                    for g in doc.child_elems(c) {
                        if !matches!(doc.tag(g), "dt" | "dd" | "script" | "template") {
                            out.push(format!("{}: div child <{}>", sample(doc, dl), doc.tag(g)));
                            break 'dl;
                        }
                    }
                }
                other => {
                    out.push(format!("{}: child <{other}>", sample(doc, dl)));
                    break;
                }
            }
        }
    }
    out
}

fn dlitem(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| matches!(doc.tag(i), "dt" | "dd"))
        .filter(|&i| {
            let Some(p) = doc.parent(i) else {
                return true;
            };
            match doc.tag(p) {
                "dl" => false,
                "div" => !doc.parent(p).is_some_and(|g| doc.tag(g) == "dl"),
                _ => true,
            }
        })
        .map(|i| format!("<{}> outside a dl", doc.tag(i)))
        .collect()
}

fn list_structure(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for list in visible(doc).filter(|&i| matches!(doc.tag(i), "ul" | "ol")) {
        if let Some(bad) = doc.child_elems(list).into_iter().find(|&c| {
            !matches!(doc.tag(c), "li" | "script" | "template")
                && doc.role(c).as_deref() != Some("listitem")
        }) {
            out.push(format!("{}: child <{}>", sample(doc, list), doc.tag(bad)));
        }
    }
    out
}

fn listitem_parent(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.tag(i) == "li")
        .filter(|&i| {
            let Some(p) = doc.parent(i) else {
                return true;
            };
            !matches!(doc.tag(p), "ul" | "ol" | "menu") && doc.role(p).as_deref() != Some("list")
        })
        .map(|_| "li outside a list".to_string())
        .collect()
}

fn tabindex_positive(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in visible(doc) {
        let Some(n) = doc
            .attr(i, "tabindex")
            .and_then(|v| v.trim().parse::<i64>().ok())
        else {
            continue;
        };
        if n > 0 {
            let note = if n > 100 { ", very high" } else { "" };
            out.push(format!("{} (tabindex={n}{note})", sample(doc, i)));
        }
    }
    out
}

fn accesskey_dup(doc: &Doc) -> Vec<String> {
    let mut by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for i in visible(doc) {
        if let Some(k) = doc.attr_text(i, "accesskey") {
            by_key.entry(k.to_ascii_lowercase()).or_default().push(i);
        }
    }
    by_key
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .map(|(k, v)| {
            let who: Vec<String> = v.iter().map(|&i| sample(doc, i)).collect();
            format!("accesskey=\"{k}\" used by {}", who.join(", "))
        })
        .collect()
}

/// Duplicate id values. With `focusable_only`, only ids on focus targets count.
fn duplicate_ids(doc: &Doc, focusable_only: bool) -> Vec<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (id, elems) in &doc.ids {
        let n = if focusable_only {
            elems
                .iter()
                .filter(|&&i| {
                    matches!(doc.tag(i), "a" | "button" | "input" | "select" | "textarea")
                        || doc.attr(i, "tabindex").is_some_and(|t| t.trim() != "-1")
                })
                .count()
        } else {
            elems.len()
        };
        if n > 1 {
            counts.insert(id.as_str(), n);
        }
    }
    counts
        .into_iter()
        .map(|(id, n)| format!("id=\"{id}\" ({n} occurrences)"))
        .collect()
}

// ─────────────────────────────────────────────────────────────────────────────
// Language
// ─────────────────────────────────────────────────────────────────────────────

/// Syntax check for a BCP 47 tag: a 2- or 3-letter primary subtag, then alphanumeric subtags of
/// up to eight characters. The ISO 639-1 list is not checked.
pub fn valid_lang_tag(v: &str) -> bool {
    let v = v.trim();
    let mut parts = v.split('-');
    let primary = parts.next().unwrap_or("");
    (2..=3).contains(&primary.len())
        && primary.bytes().all(|b| b.is_ascii_alphabetic())
        && parts
            .all(|p| !p.is_empty() && p.len() <= 8 && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn primary(v: &str) -> String {
    v.trim()
        .split('-')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn html_lang(doc: &Doc) -> Vec<String> {
    let Some(html) = doc.all().find(|&i| doc.tag(i) == "html") else {
        return Vec::new();
    };
    match doc.attr(html, "lang").map(str::trim) {
        None | Some("") => vec!["<html> has no lang attribute".to_string()],
        Some(v) if !valid_lang_tag(v) => {
            vec![format!("<html lang=\"{v}\"> is not a valid language tag")]
        }
        Some(_) => Vec::new(),
    }
}

fn valid_lang(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.tag(i) != "html")
        .filter_map(|i| {
            let v = doc.attr(i, "lang")?;
            (!valid_lang_tag(v)).then(|| format!("{} lang=\"{}\"", sample(doc, i), v.trim()))
        })
        .collect()
}

fn xml_lang(doc: &Doc) -> Vec<String> {
    let Some(html) = doc.all().find(|&i| doc.tag(i) == "html") else {
        return Vec::new();
    };
    let (Some(lang), Some(xml)) = (doc.attr(html, "lang"), doc.attr(html, "xml:lang")) else {
        return Vec::new();
    };
    if primary(lang) != primary(xml) {
        vec![format!(
            "lang=\"{}\" and xml:lang=\"{}\" name different languages",
            lang.trim(),
            xml.trim()
        )]
    } else if norm_plain(lang) != norm_plain(xml) {
        vec![format!(
            "lang=\"{}\" and xml:lang=\"{}\" differ in subtags",
            lang.trim(),
            xml.trim()
        )]
    } else {
        Vec::new()
    }
}
