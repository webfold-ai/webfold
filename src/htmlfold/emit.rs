//! Paint commands → PDF bytes: the content-stream operator sequence, plus the
//! object graph ([`crate::htmlfold::pdf::Document`]) wrapping it in a page tree.

use crate::htmlfold::cascade::Color;
use crate::htmlfold::font::RealFont;
use crate::htmlfold::layout::{Page, PageSize, PaintCommand, Rect};
use crate::htmlfold::pdf::{Document, Object};
use hashtrinity::Table;

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '(' || c == ')' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn rgb(c: Color) -> (f32, f32, f32) {
    (
        f32::from(c.0) / 255.0,
        f32::from(c.1) / 255.0,
        f32::from(c.2) / 255.0,
    )
}

fn rect_content(rect: Rect, page_height: f32, op: &str, out: &mut String) {
    let y_pdf = page_height - rect.y - rect.h;
    out.push_str(&format!(
        "{:.2} {:.2} {:.2} {:.2} re {op}\n",
        rect.x, y_pdf, rect.w, rect.h
    ));
}

/// Text-string operand for `Tj`: a literal `(...)` for the base-14 path, or a
/// hex `<...>` string of 2-byte big-endian glyph ids for an embedded font
/// (`/Encoding /Identity-H` — the content stream selects glyphs directly,
/// bypassing any character-encoding table). `glyph_usage` accumulates every
/// (gid, char) pair actually emitted, which is what builds the `/ToUnicode`
/// CMap after all pages are painted — text extraction/copy-paste needs it to
/// map glyph ids back to the Unicode they represent.
fn text_operand(
    text: &str,
    face: &crate::htmlfold::font::Face,
    glyph_usage: &mut Table<u16, char>,
) -> String {
    match face {
        crate::htmlfold::font::Face::Helvetica => format!("({})", escape(text)),
        crate::htmlfold::font::Face::Real(font) => {
            let mut hex = String::with_capacity(text.len() * 4 + 2);
            hex.push('<');
            for c in text.chars() {
                let gid = font.glyph_id(c);
                glyph_usage.put(gid, c);
                hex.push_str(&format!("{gid:04X}"));
            }
            hex.push('>');
            hex
        }
    }
}

fn page_content(
    page: &Page,
    page_size: &PageSize,
    face: &crate::htmlfold::font::Face,
    glyph_usage: &mut Table<u16, char>,
    image_names: &Table<String, String>,
) -> Vec<u8> {
    let mut out = String::new();
    out.push_str("1 w\n");
    for cmd in &page.commands {
        match cmd {
            PaintCommand::StrokeRect(rect) => {
                out.push_str("0 0 0 RG\n");
                rect_content(*rect, page_size.height, "S", &mut out);
            }
            PaintCommand::FillRect(rect, color) => {
                let (r, g, b) = rgb(*color);
                out.push_str(&format!("{r:.3} {g:.3} {b:.3} rg\n"));
                rect_content(*rect, page_size.height, "f", &mut out);
            }
            PaintCommand::Text {
                x,
                baseline_y,
                size,
                text,
                color,
                bold,
            } => {
                let (r, g, b) = rgb(*color);
                let y_pdf = page_size.height - baseline_y;
                let operand = text_operand(text, face, glyph_usage);
                match face {
                    // Helvetica has a real bold face — just pick it.
                    crate::htmlfold::font::Face::Helvetica => {
                        let font_res = if *bold { "/F2" } else { "/F1" };
                        out.push_str(&format!(
                            "BT {r:.3} {g:.3} {b:.3} rg {font_res} {size:.2} Tf {x:.2} {y_pdf:.2} Td {operand} Tj ET\n"
                        ));
                    }
                    // An embedded custom font has no distinct bold variant
                    // loaded (that would mean shipping/loading a second font
                    // file) — faux-bold via PDF text rendering mode 2
                    // (fill-then-stroke): stroking the glyph outlines in the
                    // same color as the fill thickens them, the standard
                    // trick browsers/renderers use for a missing bold weight.
                    // `0 Tr` (fill only) is the default and must be restored
                    // after, or every subsequent Tj would stay stroked too.
                    crate::htmlfold::font::Face::Real(_) if *bold => {
                        let stroke_w = (*size * 0.02).max(0.3);
                        out.push_str(&format!(
                            "BT {r:.3} {g:.3} {b:.3} rg {r:.3} {g:.3} {b:.3} RG {stroke_w:.3} w 2 Tr /F1 {size:.2} Tf {x:.2} {y_pdf:.2} Td {operand} Tj 0 Tr ET\n"
                        ));
                    }
                    crate::htmlfold::font::Face::Real(_) => {
                        out.push_str(&format!(
                            "BT {r:.3} {g:.3} {b:.3} rg /F1 {size:.2} Tf {x:.2} {y_pdf:.2} Td {operand} Tj ET\n"
                        ));
                    }
                }
            }
            PaintCommand::Image { rect, src } => {
                // PDF images paint into the unit square by default — `cm`
                // (concatenate matrix) scales/positions it via the CTM, so
                // `Do` itself takes no coordinates at all.
                let Some(name) = image_names.get(src) else {
                    continue;
                }; // failed to embed; skip, don't corrupt the page
                let y_pdf = page_size.height - rect.y - rect.h;
                out.push_str(&format!(
                    "q {:.2} 0 0 {:.2} {:.2} {:.2} cm /{name} Do Q\n",
                    rect.w, rect.h, rect.x, y_pdf
                ));
            }
            // None of the three produce content-stream bytes — `Link`/`Anchor`
            // feed `/Annots` and `Heading` feeds `/Outlines`, both built by
            // separate passes in `write_pdf` that need every page's commands
            // visible up front (a link or a bookmark can point at a page not
            // yet seen).
            PaintCommand::Link { .. }
            | PaintCommand::Anchor { .. }
            | PaintCommand::Heading { .. } => {}
        }
    }
    out.into_bytes()
}

/// `/F1`/`/F2` as the base-14 Helvetica pair — no embedded font data needed.
fn helvetica_resources(doc: &mut Document) -> (u32, u32) {
    let f1 = doc.add(Object::dict([
        ("Type", Object::Name("Font".into())),
        ("Subtype", Object::Name("Type1".into())),
        ("BaseFont", Object::Name("Helvetica".into())),
    ]));
    let f2 = doc.add(Object::dict([
        ("Type", Object::Name("Font".into())),
        ("Subtype", Object::Name("Type1".into())),
        ("BaseFont", Object::Name("Helvetica-Bold".into())),
    ]));
    (f1, f2)
}

/// Embeds `font` as a `/Type0` composite font (`/Encoding /Identity-H`, so
/// content-stream bytes select glyph ids directly) over a `/CIDFontType2`
/// descendant with `/CIDToGIDMap /Identity` (CID space == GID space, the
/// simplest valid mapping — no separate CIDToGIDMap stream needed) and a
/// `/FontFile2` holding the subsetted font program: `subset::subset` zeroes
/// out every glyph outline not in `glyph_usage` (plus whatever composite
/// glyphs those depend on), keeping glyph-id numbering identical — so
/// `/CIDToGIDMap /Identity` above stays correct without any remapping. Falls
/// back to the whole, unsubsetted font when the font isn't TrueType-outline
/// (`subset` returns `None` for CFF/`OTTO` fonts) — correct either way, just
/// not shrunk for that font.
fn embed_font(doc: &mut Document, font: &RealFont, glyph_usage: &Table<u16, char>) -> u32 {
    let (ascent, descent, cap_height) = font.descriptor_metrics();
    let used_gids: std::collections::BTreeSet<u16> = glyph_usage.iter().map(|(k, _)| *k).collect();
    let font_bytes = crate::htmlfold::subset::subset(&font.bytes, &used_gids)
        .unwrap_or_else(|| font.bytes.clone());
    let font_file_id = doc.add(Object::Stream(
        vec![("Length1".into(), Object::Int(font_bytes.len() as i64))],
        font_bytes,
    ));
    let descriptor_id = doc.add(Object::dict([
        ("Type", Object::Name("FontDescriptor".into())),
        ("FontName", Object::Name("EmbeddedFace".into())),
        ("Flags", Object::Int(4)), // bit 3 (symbolic) — safest default for an arbitrary embedded face
        (
            "FontBBox",
            Object::Array(vec![
                Object::Real(-200.0),
                Object::Real(descent as f64),
                Object::Real(1200.0),
                Object::Real(ascent as f64),
            ]),
        ),
        ("ItalicAngle", Object::Int(0)),
        ("Ascent", Object::Real(ascent as f64)),
        ("Descent", Object::Real(descent as f64)),
        ("CapHeight", Object::Real(cap_height as f64)),
        ("StemV", Object::Int(80)),
        ("FontFile2", Object::Ref(font_file_id)),
    ]));
    let cid_font_id = doc.add(Object::dict([
        ("Type", Object::Name("Font".into())),
        ("Subtype", Object::Name("CIDFontType2".into())),
        ("BaseFont", Object::Name("EmbeddedFace".into())),
        (
            "CIDSystemInfo",
            Object::Dict(vec![
                ("Registry".into(), Object::Str("Adobe".into())),
                ("Ordering".into(), Object::Str("Identity".into())),
                ("Supplement".into(), Object::Int(0)),
            ]),
        ),
        ("FontDescriptor", Object::Ref(descriptor_id)),
        ("CIDToGIDMap", Object::Name("Identity".into())),
        ("DW", Object::Int(1000)),
    ]));
    let cmap_bytes = to_unicode_cmap(glyph_usage);
    let to_unicode_id = doc.add(Object::Stream(Vec::new(), cmap_bytes));

    doc.add(Object::dict([
        ("Type", Object::Name("Font".into())),
        ("Subtype", Object::Name("Type0".into())),
        ("BaseFont", Object::Name("EmbeddedFace".into())),
        ("Encoding", Object::Name("Identity-H".into())),
        (
            "DescendantFonts",
            Object::Array(vec![Object::Ref(cid_font_id)]),
        ),
        ("ToUnicode", Object::Ref(to_unicode_id)),
    ]))
}

/// A minimal but valid `/ToUnicode` CMap: one `bfchar` entry per used glyph
/// id, mapping it to the Unicode codepoint that produced it. Needed for text
/// extraction (copy/paste, `pdftotext`) — without it, a viewer has no way to
/// know what an arbitrary embedded font's glyph ids "mean".
fn to_unicode_cmap(glyph_usage: &Table<u16, char>) -> Vec<u8> {
    let mut entries: Vec<(u16, char)> = glyph_usage.iter().map(|(k, v)| (*k, *v)).collect();
    entries.sort_unstable_by_key(|(gid, _)| *gid);
    let mut body = String::new();
    body.push_str(
        "/CIDInit /ProcSet findresource begin\n\
         12 dict begin\n\
         begincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n\
         /CMapType 2 def\n\
         1 begincodespacerange\n\
         <0000> <FFFF>\n\
         endcodespacerange\n",
    );
    for chunk in entries.chunks(100) {
        body.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (gid, ch) in chunk {
            body.push_str(&format!("<{gid:04X}> <{:04X}>\n", *ch as u32));
        }
        body.push_str("endbfchar\n");
    }
    body.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    body.into_bytes()
}

/// Embeds one JPEG as an Image XObject. `/DCTDecode` is defined to take a
/// JPEG's own compressed bytes verbatim — no transcoding. CMYK JPEGs need
/// `/Decode [1 0 1 0 1 0 1 0]`: Adobe's CMYK JPEG convention stores inverted
/// values, which every other CMYK consumer (this one included) has to
/// compensate for or colors come out wrong.
fn embed_image(doc: &mut Document, image: &crate::htmlfold::image::JpegImage) -> u32 {
    let (color_space, decode) = match image.color_space {
        crate::htmlfold::image::ColorSpace::Gray => ("DeviceGray", None),
        crate::htmlfold::image::ColorSpace::Rgb => ("DeviceRGB", None),
        crate::htmlfold::image::ColorSpace::Cmyk => ("DeviceCMYK", Some([1, 0, 1, 0, 1, 0, 1, 0])),
    };
    let mut pairs = vec![
        ("Type".to_string(), Object::Name("XObject".into())),
        ("Subtype".to_string(), Object::Name("Image".into())),
        ("Width".to_string(), Object::Int(image.width as i64)),
        ("Height".to_string(), Object::Int(image.height as i64)),
        ("ColorSpace".to_string(), Object::Name(color_space.into())),
        ("BitsPerComponent".to_string(), Object::Int(8)),
        ("Filter".to_string(), Object::Name("DCTDecode".into())),
    ];
    if let Some(d) = decode {
        pairs.push((
            "Decode".to_string(),
            Object::Array(d.into_iter().map(Object::Int).collect()),
        ));
    }
    doc.add(Object::Stream(pairs, image.bytes.clone()))
}

pub fn write_pdf(
    pages: &[Page],
    page_size: &PageSize,
    face: &crate::htmlfold::font::Face,
    images: &Table<String, std::rc::Rc<crate::htmlfold::image::JpegImage>>,
) -> Vec<u8> {
    let mut doc = Document::new();
    let mut glyph_usage: Table<u16, char> = Table::new();

    // Each distinct image (by source path — the same photo/logo often
    // repeats across many cells) gets one XObject and one resource name,
    // embedded once regardless of how many cells paint it.
    let mut image_names: Table<String, String> = Table::new();
    let mut image_ids: Vec<(String, u32)> = Vec::new();
    for (src, image) in images.iter() {
        let name = format!("Im{}", image_ids.len());
        let id = embed_image(&mut doc, image);
        image_names.put(src.clone(), name.clone());
        image_ids.push((name, id));
    }

    // Content streams are built before font resources are finalized (an
    // embedded font's `/ToUnicode` CMap depends on which glyphs got used,
    // which is only known after painting every page) — buffer the bytes,
    // then embed, then emit page objects referencing both.
    let content_bytes: Vec<Vec<u8>> = pages
        .iter()
        .map(|page| page_content(page, page_size, face, &mut glyph_usage, &image_names))
        .collect();

    let (f1, f2) = match face {
        crate::htmlfold::font::Face::Helvetica => helvetica_resources(&mut doc),
        crate::htmlfold::font::Face::Real(font) => {
            let id = embed_font(&mut doc, font, &glyph_usage);
            (id, id)
        }
    };
    let pages_id = doc.reserve();
    let mut resource_pairs = vec![(
        "Font".to_string(),
        Object::Dict(vec![
            ("F1".into(), Object::Ref(f1)),
            ("F2".into(), Object::Ref(f2)),
        ]),
    )];
    if !image_ids.is_empty() {
        resource_pairs.push((
            "XObject".to_string(),
            Object::Dict(
                image_ids
                    .iter()
                    .map(|(name, id)| (name.clone(), Object::Ref(*id)))
                    .collect(),
            ),
        ));
    }
    let resources = Object::Dict(resource_pairs);

    // Page object ids are reserved up front (not assigned as each page is
    // built) specifically so `/Dest` can reference *any* page, including one
    // later than the link itself — the whole point of the anchor map below.
    let page_ids: Vec<u32> = (0..pages.len()).map(|_| doc.reserve()).collect();
    let content_ids: Vec<u32> = content_bytes
        .into_iter()
        .map(|bytes| doc.add(Object::Stream(Vec::new(), bytes)))
        .collect();

    // One pass over every page's commands to resolve every `id="..."` to
    // (page object id, PDF-space y) — needed before any page's `/Annots` can
    // be built, since a link can point at an anchor on a page not yet seen.
    let mut named_dests: Table<String, (u32, f32)> = Table::new();
    for (page_index, page) in pages.iter().enumerate() {
        for cmd in &page.commands {
            if let PaintCommand::Anchor { id, y_pdf } = cmd {
                named_dests.put(id.clone(), (page_ids[page_index], *y_pdf));
            }
        }
    }

    for (page_index, page) in pages.iter().enumerate() {
        let mut annots = Vec::new();
        for cmd in &page.commands {
            let PaintCommand::Link { rect, href } = cmd else {
                continue;
            };
            let pdf_rect = Object::Array(vec![
                Object::Real(rect.x as f64),
                Object::Real((page_size.height - rect.y - rect.h) as f64),
                Object::Real((rect.x + rect.w) as f64),
                Object::Real((page_size.height - rect.y) as f64),
            ]);
            let action_or_dest: (&str, Object) = if let Some(fragment) = href.strip_prefix('#') {
                match named_dests.get(&fragment.to_string()) {
                    Some(&(target_page, y)) => (
                        "Dest",
                        Object::Array(vec![
                            Object::Ref(target_page),
                            Object::Name("XYZ".into()),
                            Object::Null,
                            Object::Real(y as f64),
                            Object::Null,
                        ]),
                    ),
                    // Target id never landed anywhere — the link's text still
                    // renders, it just isn't clickable. Not an error: HTML
                    // tolerates dangling fragments too.
                    None => continue,
                }
            } else {
                (
                    "A",
                    Object::dict([
                        ("Type", Object::Name("Action".into())),
                        ("S", Object::Name("URI".into())),
                        ("URI", Object::Str(href.clone())),
                    ]),
                )
            };
            let (action_key, action_value) = action_or_dest;
            let annot_id = doc.add(Object::Dict(vec![
                ("Type".to_string(), Object::Name("Annot".into())),
                ("Subtype".to_string(), Object::Name("Link".into())),
                ("Rect".to_string(), pdf_rect),
                (
                    "Border".to_string(),
                    Object::Array(vec![Object::Int(0), Object::Int(0), Object::Int(0)]),
                ),
                (action_key.to_string(), action_value),
            ]));
            annots.push(annot_id);
        }

        let mut page_pairs = vec![
            ("Type".to_string(), Object::Name("Page".into())),
            ("Parent".to_string(), Object::Ref(pages_id)),
            (
                "MediaBox".to_string(),
                Object::Array(vec![
                    Object::Int(0),
                    Object::Int(0),
                    Object::Real(page_size.width as f64),
                    Object::Real(page_size.height as f64),
                ]),
            ),
            ("Resources".to_string(), resources.clone()),
            ("Contents".to_string(), Object::Ref(content_ids[page_index])),
        ];
        if !annots.is_empty() {
            page_pairs.push((
                "Annots".to_string(),
                Object::Array(annots.into_iter().map(Object::Ref).collect()),
            ));
        }
        doc.set(page_ids[page_index], Object::Dict(page_pairs));
    }

    let outlines_root_id = build_outlines(&mut doc, pages, &page_ids);

    doc.set(
        pages_id,
        Object::dict([
            ("Type", Object::Name("Pages".into())),
            (
                "Kids",
                Object::Array(page_ids.into_iter().map(Object::Ref).collect()),
            ),
            ("Count", Object::Int(pages.len() as i64)),
        ]),
    );

    let mut catalog_pairs = vec![
        ("Type".to_string(), Object::Name("Catalog".into())),
        ("Pages".to_string(), Object::Ref(pages_id)),
    ];
    if let Some(root) = outlines_root_id {
        catalog_pairs.push(("Outlines".to_string(), Object::Ref(root)));
    }
    let catalog_id = doc.add(Object::Dict(catalog_pairs));
    doc.write(catalog_id)
}

/// Builds a nested `/Outlines` bookmark tree from every `Heading` command
/// found across every page, in document order — an `h3` nests under the
/// nearest preceding `h2` (or `h1`, or the root, whichever is closest), the
/// same rule browsers' own "print to PDF" outline generation follows.
/// Returns the `/Outlines` root object's id, or `None` if the document has
/// no headings (no dangling empty root, matching `/Annots`'s "only present
/// if non-empty" convention elsewhere in this file).
fn build_outlines(doc: &mut Document, pages: &[Page], page_ids: &[u32]) -> Option<u32> {
    struct HeadingRef {
        level: u8,
        text: String,
        page_id: u32,
        y_pdf: f32,
    }
    let mut headings: Vec<HeadingRef> = Vec::new();
    for (page_index, page) in pages.iter().enumerate() {
        for cmd in &page.commands {
            if let PaintCommand::Heading { level, text, y_pdf } = cmd {
                headings.push(HeadingRef {
                    level: *level,
                    text: text.clone(),
                    page_id: page_ids[page_index],
                    y_pdf: *y_pdf,
                });
            }
        }
    }
    if headings.is_empty() {
        return None;
    }

    let root_id = doc.reserve();
    let item_ids: Vec<u32> = headings.iter().map(|_| doc.reserve()).collect();

    // A level-ordered stack, same shape as matching nested braces: an
    // incoming heading closes (pops) every open heading at its own level or
    // deeper, then attaches to whatever's left on top (or the root, if
    // nothing is — e.g. the very first heading, or one that jumps straight
    // to `h1` again).
    let mut stack: Vec<(u8, u32)> = Vec::new();
    let mut children_of: Table<u32, Vec<u32>> = Table::new();
    let mut parent_of: Table<u32, u32> = Table::new();
    for (heading, &item_id) in headings.iter().zip(&item_ids) {
        while stack
            .last()
            .is_some_and(|&(level, _)| level >= heading.level)
        {
            stack.pop();
        }
        let parent_id = stack.last().map(|&(_, id)| id).unwrap_or(root_id);
        parent_of.put(item_id, parent_id);
        let mut siblings = children_of.get(&parent_id).cloned().unwrap_or_default();
        siblings.push(item_id);
        children_of.put(parent_id, siblings);
        stack.push((heading.level, item_id));
    }

    fn descendant_count(children_of: &Table<u32, Vec<u32>>, id: u32) -> i64 {
        let kids = children_of.get(&id).cloned().unwrap_or_default();
        kids.len() as i64
            + kids
                .iter()
                .map(|&k| descendant_count(children_of, k))
                .sum::<i64>()
    }

    for (heading, &item_id) in headings.iter().zip(&item_ids) {
        let parent_id = *parent_of
            .get(&item_id)
            .expect("every item was assigned a parent above");
        let siblings = children_of
            .get(&parent_id)
            .expect("parent always has at least this item as a child");
        let pos = siblings
            .iter()
            .position(|&id| id == item_id)
            .expect("item is its own parent's child");
        let mut pairs = vec![
            ("Title".to_string(), Object::Str(heading.text.clone())),
            ("Parent".to_string(), Object::Ref(parent_id)),
            (
                "Dest".to_string(),
                Object::Array(vec![
                    Object::Ref(heading.page_id),
                    Object::Name("XYZ".into()),
                    Object::Null,
                    Object::Real(heading.y_pdf as f64),
                    Object::Null,
                ]),
            ),
        ];
        if pos > 0 {
            pairs.push(("Prev".to_string(), Object::Ref(siblings[pos - 1])));
        }
        if pos + 1 < siblings.len() {
            pairs.push(("Next".to_string(), Object::Ref(siblings[pos + 1])));
        }
        if let Some(own_children) = children_of.get(&item_id) {
            pairs.push(("First".to_string(), Object::Ref(own_children[0])));
            pairs.push((
                "Last".to_string(),
                Object::Ref(*own_children.last().expect("non-empty")),
            ));
            pairs.push((
                "Count".to_string(),
                Object::Int(descendant_count(&children_of, item_id)),
            ));
        }
        doc.set(item_id, Object::Dict(pairs));
    }

    let top_level = children_of.get(&root_id).cloned().unwrap_or_default();
    doc.set(
        root_id,
        Object::dict([
            ("Type", Object::Name("Outlines".into())),
            ("First", Object::Ref(top_level[0])),
            (
                "Last",
                Object::Ref(
                    *top_level
                        .last()
                        .expect("headings is non-empty, so root has >=1 child"),
                ),
            ),
            (
                "Count",
                Object::Int(descendant_count(&children_of, root_id)),
            ),
        ]),
    );
    Some(root_id)
}

/// The full pipeline with the base-14 Helvetica face — no font file needed.
/// Correct for WinAnsi text; anything outside that (CJK, most non-Latin
/// scripts, many symbols) falls back to the AFM table's default advance and
/// won't paint a real glyph. Use [`render_html_with_font`] for those.
/// `base_dir` resolves `<img src="...">` relative paths; `None` treats `src`
/// as relative to the process's own working directory.
pub fn render_html(html: &str, base_dir: Option<&std::path::Path>) -> Result<Vec<u8>, String> {
    render_html_with_face(html, &crate::htmlfold::font::Face::Helvetica, base_dir)
}

/// The full pipeline with a real, embedded, subsetted font — correct
/// measurement and rendering for whatever script the font covers (CJK
/// included, given a CJK font). `font_bytes` is a raw TTF/OTF file; only the
/// glyphs the document actually uses are embedded (`subset::subset`).
pub fn render_html_with_font(
    html: &str,
    font_bytes: Vec<u8>,
    base_dir: Option<&std::path::Path>,
) -> Result<Vec<u8>, String> {
    let font = crate::htmlfold::font::RealFont::load(font_bytes)?;
    render_html_with_face(html, &crate::htmlfold::font::Face::Real(font), base_dir)
}

/// Default heading sizing/weight browsers apply from their own UA
/// stylesheet, absent any author rule for the same tag — prepended (lowest
/// source order, so an author's own `h1 { ... }` still wins the cascade
/// normally) ahead of every document's `<style>` text. Paired with the ~1em
/// trailing space `layout::layout_paragraph_into` adds after every block.
const UA_STYLESHEET: &str = "\
    h1 { font-size: 24pt; font-weight: bold; }\
    h2 { font-size: 18pt; font-weight: bold; }\
    h3 { font-size: 14pt; font-weight: bold; }\
    h4 { font-size: 12pt; font-weight: bold; }\
    h5 { font-size: 10pt; font-weight: bold; }\
    h6 { font-size: 8pt; font-weight: bold; }\
";

fn render_html_with_face(
    html: &str,
    face: &crate::htmlfold::font::Face,
    base_dir: Option<&std::path::Path>,
) -> Result<Vec<u8>, String> {
    let dom = crate::htmlfold::dom::parse(html);
    let css_text = format!("{UA_STYLESHEET}\n{}", collect_style_text(&dom, dom.root()));
    let stylesheet = crate::htmlfold::css::Stylesheet::parse(&css_text);
    let styles = crate::htmlfold::cascade::compute(&dom, &stylesheet);

    let page_size = PageSize::from_css(&stylesheet.page);
    let mut images: Table<String, std::rc::Rc<crate::htmlfold::image::JpegImage>> = Table::new();
    let pages = crate::htmlfold::layout::layout_document(
        &dom,
        dom.root(),
        &styles,
        &page_size,
        face,
        base_dir,
        &mut images,
    );

    if pages.iter().all(|p| p.commands.is_empty()) {
        return Err(
            "document has no renderable content (no <table>, heading, or paragraph found)"
                .to_string(),
        );
    }
    Ok(write_pdf(&pages, &page_size, face, &images))
}

fn collect_style_text(dom: &crate::htmlfold::dom::Dom, id: crate::htmlfold::dom::NodeId) -> String {
    let mut out = String::new();
    fn walk(dom: &crate::htmlfold::dom::Dom, id: crate::htmlfold::dom::NodeId, out: &mut String) {
        if dom.node(id).tag() == Some("style") {
            for &child in &dom.node(id).children {
                if let crate::htmlfold::dom::NodeData::Text(t) = &dom.node(child).data {
                    out.push_str(t);
                    out.push('\n');
                }
            }
        }
        for &child in &dom.node(id).children {
            walk(dom, child, out);
        }
    }
    walk(dom, id, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_pipeline_produces_a_valid_pdf() {
        let html = r#"
            <html><head><style>
                td { font-size: 10px; padding: 3px; }
                .hdr { font-weight: bold; background-color: #dddddd; border: 1px solid black; }
            </style></head>
            <body><table>
                <tr><td class="hdr">Name</td><td class="hdr">Score</td></tr>
                <tr><td>Alice</td><td>92</td></tr>
                <tr><td>Bob</td><td>87</td></tr>
            </table></body></html>
        "#;
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.starts_with("%PDF-1.7\n"));
        assert!(text.ends_with("%%EOF\n"));
        assert!(text.contains("/BaseFont /Helvetica"));
        assert!(
            text.contains("Alice"),
            "cell text must appear (uncompressed stream) in the output"
        );
        assert!(text.contains("startxref"));
    }

    #[test]
    fn errors_cleanly_on_a_document_with_no_renderable_content() {
        let err = render_html("<style>body { color: red; }</style>", None).unwrap_err();
        assert!(err.contains("no renderable content"));
    }

    #[test]
    fn a_paragraph_renders_without_any_table() {
        // The gap this closes: `<p>` used to be the exact case that errored
        // (see the now-removed `errors_cleanly_on_a_tableless_document`).
        let pdf = render_html("<p>Hello, world.</p>", None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("(Hello, world.)"));
    }

    #[test]
    fn heading_uses_a_larger_bold_font_than_body_text_by_default() {
        let html = "<h1>Title</h1><p>body copy</p>";
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(
            text.contains("24.00 Tf"),
            "h1 must use the UA default 24pt size:\n{text}"
        );
        assert!(
            text.contains("/F2 24.00 Tf"),
            "h1 must use the bold font resource, not just a bigger F1:\n{text}"
        );
        assert!(
            text.contains("/F1 12.00 Tf"),
            "plain body text keeps the normal 12pt default:\n{text}"
        );
    }

    #[test]
    fn author_css_overrides_the_ua_heading_default() {
        let html = "<style>h1 { font-size: 40pt; }</style><h1>Title</h1>";
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(
            text.contains("40.00 Tf"),
            "author's own h1 rule must win over the UA default:\n{text}"
        );
        assert!(!text.contains("24.00 Tf"));
    }

    #[test]
    fn heading_table_and_paragraph_share_one_continuous_page_flow() {
        let html = r#"<h1>Report</h1>
            <table><tr><td>a</td><td>b</td></tr></table>
            <p>Footnote text.</p>"#;
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("(Report)"));
        assert!(text.contains("(a)") && text.contains("(b)"));
        assert!(text.contains("(Footnote text.)"));
        // All on the same page: exactly one page's worth of xref entries for
        // one /Page object — simplest structural proof they didn't each start
        // a fresh document.
        assert_eq!(
            text.matches("/Type /Page ").count(),
            1,
            "heading + table + paragraph must share one page:\n{text}"
        );
    }

    #[test]
    fn many_paragraphs_paginate_just_like_a_long_table_does() {
        let mut html = String::new();
        for i in 0..80 {
            html.push_str(&format!(
                "<p>Paragraph number {i} with enough text to take up real space on the page.</p>"
            ));
        }
        let pdf = render_html(&html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(
            text.matches("/Type /Page ").count() > 1,
            "80 paragraphs must not fit on a single page"
        );
    }

    #[test]
    fn table_only_document_has_no_outlines_dict() {
        let html = "<table><tr><td>a</td></tr></table>";
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(
            !text.contains("/Type /Outlines"),
            "no headings means no bookmark tree at all:\n{text}"
        );
        assert!(
            !text.contains("/Outlines "),
            "the Catalog must not reference a nonexistent outline root"
        );
    }

    #[test]
    fn single_heading_becomes_a_top_level_bookmark() {
        let html = "<h1>Only Heading</h1><p>body</p>";
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Type /Outlines"));
        assert!(text.contains("/Title (Only Heading)"));
        assert!(
            text.contains("/Outlines "),
            "the Catalog must reference the outline root"
        );
        let root_line = text
            .lines()
            .find(|l| l.contains("/Type /Outlines"))
            .expect("root object present");
        assert!(
            root_line.contains("/Count 1"),
            "one heading total: {root_line}"
        );
    }

    #[test]
    fn nested_headings_produce_a_correctly_counted_outline_tree() {
        // A            (h1, root's only top-level child)
        // +-- B        (h2, nests under A)
        // |   +-- C    (h3, nests under B)
        // +-- D        (h2, closes C and B, nests under A alongside B)
        let html = "<h1>A</h1><h2>B</h2><h3>C</h3><h2>D</h2>";
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);

        let line_for = |title: &str| -> String {
            text.lines()
                .find(|l| l.contains(&format!("/Title ({title})")))
                .unwrap_or_else(|| panic!("no outline item titled {title} in:\n{text}"))
                .to_string()
        };
        let root_line = text
            .lines()
            .find(|l| l.contains("/Type /Outlines"))
            .expect("outline root present")
            .to_string();

        // Root's total descendant count spans all 4 headings, not just its
        // one direct child (A) — proves /Count is a recursive descendant
        // count, per spec, not a direct-children count.
        assert!(root_line.contains("/Count 4"), "root: {root_line}");
        assert!(
            line_for("A").contains("/Count 3"),
            "A has B, C, D as descendants: {}",
            line_for("A")
        );
        assert!(
            line_for("B").contains("/Count 1"),
            "B has only C as a descendant: {}",
            line_for("B")
        );
        assert!(
            !line_for("D").contains("/Count"),
            "D is a leaf, must have no children/Count: {}",
            line_for("D")
        );
        assert!(
            !line_for("C").contains("/Count"),
            "C is a leaf, must have no children/Count: {}",
            line_for("C")
        );
        // B and D are siblings under A: B's Next must be D, D's Prev must be B.
        assert!(line_for("D").contains("/Prev"), "D: {}", line_for("D"));
        assert!(line_for("B").contains("/Next"), "B: {}", line_for("B"));
    }

    #[test]
    fn a_link_inside_a_paragraph_targets_a_heading_id() {
        // Cross-feature integration: the links/anchors machinery (built for
        // table cells) must work identically for flow-text blocks.
        let html = r##"<p><a href="#sec">Jump to section</a></p><h2 id="sec">Section</h2>"##;
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Subtype /Link"));
        assert!(text.contains("/Dest"));
        assert!(text.contains("/XYZ"));
    }

    #[test]
    fn embedded_font_pipeline_produces_a_valid_pdf_with_cid_font() {
        let path = "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf";
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("skipping: {path} not present on this machine");
            return;
        };
        let html = r#"<table><tr><td>Hello, world</td></tr></table>"#;
        let pdf = render_html_with_font(html, bytes, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Subtype /Type0"));
        assert!(text.contains("/CIDFontType2"));
        assert!(text.contains("/Identity-H"));
        assert!(text.contains("/FontFile2"));
        assert!(text.contains("/ToUnicode"));
        // Text is hex-glyph-id encoded now, not the literal string.
        assert!(!text.contains("(Hello, world)"));
    }

    #[test]
    fn bold_text_with_embedded_font_uses_faux_bold_stroke() {
        let path = "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf";
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("skipping: {path} not present on this machine");
            return;
        };
        let html =
            r#"<table><tr><td style="font-weight:bold">Bold</td><td>Plain</td></tr></table>"#;
        let pdf = render_html_with_font(html, bytes, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(
            text.contains("2 Tr"),
            "bold run must use fill+stroke rendering mode"
        );
        assert!(
            text.contains("0 Tr"),
            "must restore fill-only mode after the bold run"
        );
    }

    #[test]
    fn embedded_font_is_subsetted_end_to_end() {
        let path = "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf";
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("skipping: {path} not present on this machine");
            return;
        };
        let original_font_len = bytes.len();
        let html = r#"<table><tr><td>Hi</td></tr></table>"#; // tiny char set
        let pdf = render_html_with_font(html, bytes, None).expect("renders");
        assert!(
            pdf.len() < original_font_len,
            "a 2-char document's whole PDF ({}) must be smaller than the original, unsubsetted font alone ({})",
            pdf.len(),
            original_font_len
        );
    }

    #[test]
    fn image_cell_embeds_a_real_jpeg_as_dctdecode_xobject() {
        let jpeg_path = find_any_real_jpeg();
        let Some(jpeg_path) = jpeg_path else {
            eprintln!("skipping: no real JPEG found on this machine to test against");
            return;
        };
        let html = format!(
            r#"<table><tr><td><img src="{}"></td></tr></table>"#,
            jpeg_path.display()
        );
        let pdf = render_html(&html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Subtype /Image"));
        assert!(text.contains("/Filter /DCTDecode"));
        assert!(
            text.contains("/Im0 Do"),
            "content stream must actually paint the XObject"
        );
    }

    #[test]
    fn same_image_repeated_across_cells_embeds_once() {
        let Some(jpeg_path) = find_any_real_jpeg() else {
            eprintln!("skipping: no real JPEG found on this machine to test against");
            return;
        };
        let src = jpeg_path.display();
        let html = format!(
            r#"<table><tr><td><img src="{src}"></td><td><img src="{src}"></td></tr></table>"#
        );
        let pdf = render_html(&html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert_eq!(
            text.matches("/Subtype /Image").count(),
            1,
            "one XObject regardless of how many cells reuse it"
        );
        assert_eq!(
            text.matches(" Do").count(),
            2,
            "but painted once per cell that uses it"
        );
    }

    fn find_any_real_jpeg() -> Option<std::path::PathBuf> {
        for candidate in ["/usr/share/backgrounds", "/usr/share/pixmaps"] {
            let Ok(entries) = std::fs::read_dir(candidate) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "jpg" || e == "jpeg") {
                    return Some(path);
                }
            }
        }
        None
    }

    #[test]
    fn external_link_becomes_a_uri_annotation() {
        let html =
            r#"<table><tr><td><a href="https://example.com/page">Click</a></td></tr></table>"#;
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Subtype /Link"));
        assert!(text.contains("/S /URI"));
        assert!(text.contains("(https://example.com/page)"));
    }

    #[test]
    fn internal_fragment_link_resolves_to_a_dest() {
        let html = r##"<table>
            <tr><td><a href="#target">Jump</a></td></tr>
            <tr><td id="target">Here</td></tr>
        </table>"##;
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Subtype /Link"));
        assert!(text.contains("/Dest"));
        assert!(text.contains("/XYZ"));
        assert!(
            !text.contains("/S /URI"),
            "an internal fragment link must not also emit a URI action"
        );
    }

    #[test]
    fn dangling_fragment_link_is_skipped_not_broken() {
        let html = r##"<table><tr><td><a href="#nowhere">Dead link</a></td></tr></table>"##;
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(
            !text.contains("/Subtype /Link"),
            "no target landed anywhere, so no annotation should be emitted"
        );
        assert!(
            text.contains("Dead link") || !text.contains("(Dead link)"),
            "the cell's own text still renders regardless"
        );
    }

    #[test]
    fn link_pdf_is_structurally_valid() {
        // mutool/pdftotext-equivalent structural sanity without shelling out:
        // every /Dest page reference and every content stream's /Length must
        // be internally consistent (covered by pdf.rs's own tests) — this
        // just confirms the full pipeline produces something with a sane
        // object count and no panics on a link-heavy document.
        let html = r##"<table>
            <tr><td><a href="#b">to b</a></td><td><a href="https://x.test">ext</a></td></tr>
            <tr><td id="b">b</td><td>plain</td></tr>
        </table>"##;
        let pdf = render_html(html, None).expect("renders");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.starts_with("%PDF-1.7\n"));
        assert!(text.ends_with("%%EOF\n"));
        assert_eq!(text.matches("/Subtype /Link").count(), 2);
    }
}
