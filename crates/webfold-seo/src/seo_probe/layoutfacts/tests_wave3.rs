//! Offline tests for the facts added in wave 3: background images, text decoration, font weight, parent
//! links, snippets, hidden text text and links, image boxes, sheet facts, DOM size, doctype, form
//! controls, animations, above-fold blocks, the intrinsic-size entry point and the axe run.

use super::tests::{facts_for, page, runtime, MockSite, ORIGIN};
use super::{
    collect, collect_with_images, doctype, intrinsic::NaturalSizes, ElementFact, ImageBoxFact,
};
use super::{sheets, LayoutFacts};
use crate::seo_probe::linkscan::ImageFact;
use crate::seo_probe::{AuditOptions, ProbeCx};

const PAGE_URL: &str = "https://ex.test/page";

/// Collect one page served at `PAGE_URL`, with image facts and linked sheets.
fn collect_one(html: &str, sheets: &[(&str, &str)], images: &[ImageFact]) -> LayoutFacts {
    let mut routes: Vec<(&str, u16, &str)> = vec![(PAGE_URL, 200, html)];
    routes.extend(sheets.iter().map(|(u, b)| (*u, 200, *b)));
    let site = MockSite::new(&routes);
    let rt = runtime();
    let options = AuditOptions::offline();
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: PAGE_URL,
        origin: ORIGIN,
        options: &options,
    };
    let pages = vec![page(PAGE_URL, 200, html)];
    let mut out = collect_with_images(&cx, &pages, &[], images);
    assert_eq!(out.len(), 1);
    out.remove(0)
}

/// Collect one page with rendering off.
fn collect_unrendered(html: &str) -> LayoutFacts {
    let site = MockSite::new(&[(PAGE_URL, 200, html)]);
    let rt = runtime();
    let options = AuditOptions {
        render: false,
        ..AuditOptions::offline()
    };
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: PAGE_URL,
        origin: ORIGIN,
        options: &options,
    };
    let pages = vec![page(PAGE_URL, 200, html)];
    let mut out = collect(&cx, &pages, &[]);
    out.remove(0)
}

/// Collect one page through the legacy layout (no bundled font), which is `page_facts` with no font.
fn collect_legacy(html: &str, images: &[ImageFact]) -> LayoutFacts {
    let site = MockSite::new(&[(PAGE_URL, 200, html)]);
    let rt = runtime();
    let options = AuditOptions::offline();
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: PAGE_URL,
        origin: ORIGIN,
        options: &options,
    };
    let mut cache = sheets::SheetCache::default();
    let natural = NaturalSizes::new(images);
    let result = super::page_facts(
        &cx,
        &page(PAGE_URL, 200, html),
        html,
        &mut cache,
        None,
        &natural,
        false,
    );
    result.expect("legacy page facts")
}

fn image_fact(url: &str, w: u32, h: u32) -> ImageFact {
    ImageFact {
        url: url.to_string(),
        status: 200,
        bytes: 100,
        format: Some("png"),
        natural_width: Some(w),
        natural_height: Some(h),
        animated: Some(false),
        declared: Vec::new(),
    }
}

fn element_with_id<'a>(f: &'a LayoutFacts, id: &str) -> &'a ElementFact {
    super::tests::by_id(f, id)
}

fn image_by_src<'a>(f: &'a LayoutFacts, src: &str) -> &'a ImageBoxFact {
    f.images
        .iter()
        .find(|i| i.src.as_deref() == Some(src) && !i.is_css_background)
        .unwrap_or_else(|| panic!("no image {src}: {:?}", f.images))
}

#[test]
fn background_image_is_resolved_against_the_page() {
    let f = facts_for(
        r#"<html><head><title>Background page title</title></head><body>
        <div id="hero" style="background-image:url('/img/hero.jpg');width:200px;height:100px"></div>
        </body></html>"#,
        &[],
    );
    assert_eq!(
        element_with_id(&f, "hero").background_image.as_deref(),
        Some("https://ex.test/img/hero.jpg")
    );
}

#[test]
fn background_image_of_a_linked_sheet_resolves_against_the_sheet() {
    let f = facts_for(
        r#"<html><head><title>Sheet background title</title>
        <link rel="stylesheet" href="/css/site.css"></head><body>
        <div id="hero" class="hero" style="width:200px;height:100px"></div>
        </body></html>"#,
        &[(
            "https://ex.test/css/site.css",
            ".hero{background-image:url(../img/a.png)}",
        )],
    );
    assert_eq!(
        element_with_id(&f, "hero").background_image.as_deref(),
        Some("https://ex.test/img/a.png")
    );
}

#[test]
fn background_image_is_none_without_a_url() {
    let f = facts_for(
        r#"<html><head><title>No background title</title></head><body>
        <div id="grad" style="background-image:linear-gradient(red,blue);width:50px;height:50px"></div>
        <p id="plain">Plain words</p></body></html>"#,
        &[],
    );
    assert_eq!(element_with_id(&f, "grad").background_image, None);
    assert_eq!(element_with_id(&f, "plain").background_image, None);
}

#[test]
fn text_decoration_and_font_weight_are_computed() {
    let f = facts_for(
        r#"<html><head><title>Decoration page title</title></head><body>
        <a id="l" href="/x" style="text-decoration:underline">Link words</a>
        <p id="b" style="font-weight:700">Bold words</p>
        <p id="n">Normal words</p></body></html>"#,
        &[],
    );
    assert!(element_with_id(&f, "l")
        .text_decoration
        .as_deref()
        .is_some_and(|d| d.contains("underline")));
    assert_eq!(element_with_id(&f, "b").font_weight, Some(700));
    let normal = element_with_id(&f, "n");
    assert_eq!(normal.font_weight, Some(400));
    assert_eq!(normal.text_decoration.as_deref(), Some("none"));
}

#[test]
fn parent_index_points_at_the_enclosing_element() {
    let f = facts_for(
        r#"<html><head><title>Parent page title</title></head><body>
        <div id="outer"><span id="inner">x</span></div></body></html>"#,
        &[],
    );
    let outer = element_with_id(&f, "outer");
    assert_eq!(element_with_id(&f, "inner").parent_idx, Some(outer.el_idx));
    let root = f.elements.iter().find(|e| e.tag == "html").expect("html");
    assert_eq!(root.parent_idx, None);
}

#[test]
fn snippet_is_the_opening_tag_as_written_and_is_capped() {
    let long = "y".repeat(400);
    let f = facts_for(
        &format!(
            r#"<html><head><title>Snippet page title</title></head><body>
            <a id="s" href="/y" data-q='a"b'>Link words</a>
            <p>plain</p>
            <div id="long" data-x="{long}">z</div></body></html>"#
        ),
        &[],
    );
    assert_eq!(
        element_with_id(&f, "s").snippet,
        r#"<a id="s" href="/y" data-q="a&quot;b">"#
    );
    let long_snippet = &element_with_id(&f, "long").snippet;
    assert_eq!(long_snippet.chars().count(), 200);
    assert!(f
        .elements
        .iter()
        .any(|e| e.tag == "p" && e.snippet == "<p>"));
}

#[test]
fn hidden_text_carries_its_text_and_link_count() {
    let f = facts_for(
        r#"<html><head><title>Hidden page title</title></head><body>
        <div id="h" style="display:none">Secret <a href="/x">link</a> words here</div>
        <p>Visible</p></body></html>"#,
        &[],
    );
    let hidden = f
        .hidden_text
        .iter()
        .find(|h| h.reason == "display:none")
        .expect("hidden entry");
    assert_eq!(hidden.text, "Secret link words here");
    assert_eq!(hidden.link_count, 1);
}

#[test]
fn hidden_text_is_capped_at_500_characters() {
    let body = "x".repeat(600);
    let f = facts_for(
        &format!(
            r#"<html><head><title>Long hidden title</title></head><body>
            <div style="display:none">{body}</div></body></html>"#
        ),
        &[],
    );
    assert_eq!(f.hidden_text[0].text.chars().count(), 500);
}

#[test]
fn page_with_no_hidden_text_has_none() {
    let f = facts_for(
        r#"<html><head><title>Clean page title</title></head><body><p>Visible</p></body></html>"#,
        &[],
    );
    assert!(f.hidden_text.is_empty());
}

#[test]
fn css_sized_follows_fixed_sizes_and_aspect_ratio() {
    let f = facts_for(
        r#"<html><head><title>Sized image page</title></head><body>
        <img src="/a.png" style="width:100px;height:50px">
        <img src="/b.png" style="width:100px;aspect-ratio:16/9">
        <img src="/c.png"></body></html>"#,
        &[],
    );
    assert!(image_by_src(&f, "https://ex.test/a.png").css_sized);
    assert!(image_by_src(&f, "https://ex.test/b.png").css_sized);
    assert!(!image_by_src(&f, "https://ex.test/c.png").css_sized);
}

#[test]
fn css_background_urls_add_image_entries() {
    let f = facts_for(
        r#"<html><head><title>Background image page</title></head><body>
        <div id="bg" style="background-image:url(/bg.png);width:100px;height:100px"></div>
        <div id="grad" style="background-image:linear-gradient(red,blue);width:50px;height:50px"></div>
        </body></html>"#,
        &[],
    );
    let backgrounds: Vec<_> = f.images.iter().filter(|i| i.is_css_background).collect();
    assert_eq!(backgrounds.len(), 1);
    assert_eq!(
        backgrounds[0].src.as_deref(),
        Some("https://ex.test/bg.png")
    );
    assert!(backgrounds[0].css_sized);
    assert!(!backgrounds[0].has_width_height_attrs);
}

#[test]
fn page_without_background_images_has_no_css_entries() {
    let f = facts_for(
        r#"<html><head><title>Plain image page</title></head><body>
        <img src="/only.png" alt=""></body></html>"#,
        &[],
    );
    assert!(f.images.iter().all(|i| !i.is_css_background));
    assert_eq!(f.images.len(), 1);
}

#[test]
fn viewport_flags_split_by_viewport() {
    let f = facts_for(
        r#"<html><head><title>Viewport image page</title></head><body>
        <img src="/top.png" style="width:50px;height:50px">
        <img src="/low.png" style="position:absolute;top:2000px;width:50px;height:50px">
        </body></html>"#,
        &[],
    );
    let top = image_by_src(&f, "https://ex.test/top.png");
    assert!(top.in_viewport_desktop && top.in_viewport_mobile);
    let low = image_by_src(&f, "https://ex.test/low.png");
    assert!(!low.in_viewport_desktop && !low.in_viewport_mobile);
    assert_eq!(f.above_fold_images.len(), 1);
}

#[test]
fn alt_srcset_and_picture_are_read_from_the_image() {
    let f = facts_for(
        r#"<html><head><title>Picture page title</title></head><body>
        <picture><source srcset="/a.webp 1x"><img src="/p.png" alt="Cat" srcset="/p2.png 2x" style="width:10px;height:10px"></picture>
        <img src="/q.png"></body></html>"#,
        &[],
    );
    let p = image_by_src(&f, "https://ex.test/p.png");
    assert_eq!(p.alt.as_deref(), Some("Cat"));
    assert!(p.has_srcset);
    assert!(p.in_picture);
    let q = image_by_src(&f, "https://ex.test/q.png");
    assert_eq!(q.alt, None);
    assert!(!q.has_srcset);
    assert!(!q.in_picture);
}

#[test]
fn natural_size_gives_an_image_its_layout_box() {
    let html = r#"<html><head><title>Intrinsic page title</title></head><body>
        <img id="pic" src="/pic.png" alt="x"></body></html>"#;
    let f = collect_one(
        html,
        &[],
        &[image_fact("https://ex.test/pic.png", 300, 200)],
    );
    let pic = image_by_src(&f, "https://ex.test/pic.png");
    let rect = pic.desktop.expect("desktop box");
    assert_eq!((rect.w, rect.h), (300, 200));
    assert_eq!(f.intrinsic_sizes_applied, 1);
    let lcp = f.largest_above_fold_desktop.expect("lcp");
    assert_eq!(lcp.kind, "image");
    assert!(lcp.snippet.starts_with("<img"));
}

#[test]
fn image_without_natural_size_keeps_a_zero_box() {
    let f = collect_one(
        r#"<html><head><title>Unsized image page</title></head><body>
        <img id="pic" src="/pic.png" alt="x"></body></html>"#,
        &[],
        &[],
    );
    let rect = image_by_src(&f, "https://ex.test/pic.png")
        .desktop
        .expect("desktop box");
    assert_eq!((rect.w, rect.h), (0, 0));
    assert_eq!(f.intrinsic_sizes_applied, 0);
}

#[test]
fn legacy_layout_takes_the_natural_size_as_attributes() {
    let f = collect_legacy(
        r#"<html><head><title>Legacy image page</title></head><body>
        <img id="pic" src="/pic.png" alt="x"></body></html>"#,
        &[image_fact("https://ex.test/pic.png", 300, 200)],
    );
    assert_eq!(f.layout_mode, "legacy");
    let rect = image_by_src(&f, "https://ex.test/pic.png")
        .desktop
        .expect("desktop box");
    assert_eq!((rect.w, rect.h), (300, 200));
    assert_eq!(f.intrinsic_sizes_applied, 1);
}

#[test]
fn linked_sheet_facts_record_content_placement_and_unused_bytes() {
    let body = ".used{color:#111111}\n.gone{color:#222222}";
    let f = facts_for(
        r#"<html><head><title>Sheet page title</title>
        <link rel="stylesheet" href="/s.css"></head><body><p class="used">Used words</p></body></html>"#,
        &[("https://ex.test/s.css", body)],
    );
    let sheet = &f.stylesheets[0];
    assert_eq!(sheet.url, "https://ex.test/s.css");
    assert!(!sheet.inline);
    assert_eq!(sheet.content.as_deref(), Some(body));
    assert!(sheet.in_head);
    assert_eq!(sheet.media, None);
    assert!(sheet.render_blocking);
    assert_eq!(
        sheet.unused_bytes,
        Some(".gone{color:#222222}".len() as u64)
    );
}

#[test]
fn body_link_with_print_media_is_not_render_blocking() {
    let f = facts_for(
        r#"<html><head><title>Print sheet page</title></head><body>
        <link rel="stylesheet" href="/p.css" media="print"><p>x</p></body></html>"#,
        &[("https://ex.test/p.css", ".x{color:red}")],
    );
    let sheet = &f.stylesheets[0];
    assert_eq!(sheet.media.as_deref(), Some("print"));
    assert!(!sheet.in_head);
    assert!(!sheet.render_blocking);
}

#[test]
fn inline_style_blocks_get_entries_with_their_own_unused_bytes() {
    let f = facts_for(
        r#"<html><head><title>Inline style page</title>
        <style media="(max-width: 1000px)">.nope{color:red}</style>
        <style>.used{color:blue}</style></head>
        <body><p class="used">x</p><style>.z{}</style></body></html>"#,
        &[],
    );
    assert_eq!(f.stylesheets.len(), 3);
    let first = &f.stylesheets[0];
    assert!(first.inline);
    assert_eq!(first.url, "");
    assert_eq!(first.media.as_deref(), Some("(max-width: 1000px)"));
    assert_eq!(first.content.as_deref(), Some(".nope{color:red}"));
    assert!(first.in_head);
    assert!(first.render_blocking);
    assert_eq!(first.unused_bytes, Some(".nope{color:red}".len() as u64));
    let second = &f.stylesheets[1];
    assert_eq!(second.media, None);
    assert_eq!(second.unused_bytes, Some(0));
    let in_body = &f.stylesheets[2];
    assert!(!in_body.in_head);
    assert!(!in_body.render_blocking);
}

#[test]
fn page_without_sheets_has_no_stylesheet_facts() {
    let f = facts_for(
        r#"<html><head><title>No sheet page title</title></head><body><p>x</p></body></html>"#,
        &[],
    );
    assert!(f.stylesheets.is_empty());
}

#[test]
fn dom_facts_count_body_elements_depth_and_children() {
    let f = facts_for(
        r#"<html><head><title>Dom facts page title</title></head><body>
        <div><div><span id="deep">x</span></div></div>
        <ul><li>a</li><li>b</li><li>c</li><li>d</li></ul><p>e</p></body></html>"#,
        &[],
    );
    assert_eq!(f.dom.total_body_elements, 9);
    assert_eq!(f.dom.max_depth, 5);
    assert!(f
        .dom
        .max_depth_selector
        .as_deref()
        .unwrap_or("")
        .contains("deep"));
    assert_eq!(f.dom.max_children, 4);
    assert!(f
        .dom
        .max_children_selector
        .as_deref()
        .unwrap_or("")
        .contains("ul"));
}

#[test]
fn empty_body_has_no_body_elements() {
    let f = facts_for("<html><body></body></html>", &[]);
    assert_eq!(f.dom.total_body_elements, 0);
    assert_eq!(f.dom.max_depth, 2);
}

#[test]
fn doctype_is_parsed_with_its_identifiers_and_quirks() {
    let html5 = doctype::doctype("<!DOCTYPE html><html></html>").expect("doctype");
    assert_eq!(html5.name, "html");
    assert_eq!(html5.public_id, "");
    assert_eq!(html5.system_id, "");
    assert!(!html5.quirks_mode);

    let html32 =
        doctype::doctype(r#"<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 3.2//EN">"#).expect("doctype");
    assert_eq!(html32.name, "HTML");
    assert_eq!(html32.public_id, "-//W3C//DTD HTML 3.2//EN");
    assert!(html32.quirks_mode);

    let transitional = doctype::doctype(
        r#"<!doctype html public "-//W3C//DTD HTML 4.01 Transitional//EN" "http://www.w3.org/TR/html4/loose.dtd">"#,
    )
    .expect("doctype");
    assert_eq!(
        transitional.system_id,
        "http://www.w3.org/TR/html4/loose.dtd"
    );
    assert!(!transitional.quirks_mode, "limited quirks is not quirks");

    let frameset =
        doctype::doctype(r#"<!DOCTYPE html PUBLIC "-//W3C//DTD HTML 4.01 Frameset//EN">"#)
            .expect("doctype");
    assert!(frameset.quirks_mode, "no system identifier means quirks");
}

#[test]
fn doctype_comment_before_it_is_skipped() {
    let d = doctype::doctype("<!-- served by a template -->\n<!DOCTYPE html>").expect("doctype");
    assert_eq!(d.name, "html");
}

#[test]
fn page_without_doctype_has_none() {
    assert!(doctype::doctype("<html><head></head><body></body></html>").is_none());
    let f = facts_for(
        "<html><head><title>No doctype title</title></head><body></body></html>",
        &[],
    );
    assert!(f.doctype.is_none());
}

#[test]
fn page_doctype_is_read_from_the_served_html() {
    let f = facts_for(
        r#"<!DOCTYPE html><html><head><title>Doctype page title</title></head><body><p>x</p></body></html>"#,
        &[],
    );
    let d = f.doctype.expect("doctype");
    assert_eq!(d.name, "html");
    assert!(!d.quirks_mode);
}

#[test]
fn inputs_and_forms_are_read_with_labels_and_tool_attributes() {
    let f = facts_for(
        r#"<html><head><title>Form page title here</title></head><body>
        <form id="f" toolname="search" tooldescription="Find things">
        <label for="q">Query</label>
        <input id="q" name="q" type="TEXT" autocomplete="off" placeholder="Find" onpaste="return false">
        <label>Email <input name="e" type="email"></label>
        <select name="s"><option>a</option></select>
        <textarea name="t"></textarea>
        <input type="hidden" name="h" value="1">
        </form></body></html>"#,
        &[],
    );
    assert_eq!(f.inputs.len(), 5);
    let q = f
        .inputs
        .iter()
        .find(|i| i.name.as_deref() == Some("q"))
        .expect("q");
    assert_eq!(q.tag, "input");
    assert_eq!(q.input_type.as_deref(), Some("text"));
    assert_eq!(q.autocomplete.as_deref(), Some("off"));
    assert_eq!(q.placeholder.as_deref(), Some("Find"));
    assert_eq!(q.onpaste.as_deref(), Some("return false"));
    assert_eq!(q.labels, vec!["Query".to_string()]);
    assert_eq!(q.form_tool_name.as_deref(), Some("search"));
    assert_eq!(q.form_tool_description.as_deref(), Some("Find things"));
    assert!(q.snippet.starts_with("<input"));
    let e = f
        .inputs
        .iter()
        .find(|i| i.name.as_deref() == Some("e"))
        .expect("e");
    assert_eq!(e.labels, vec!["Email".to_string()]);
    let s = f.inputs.iter().find(|i| i.tag == "select").expect("select");
    assert_eq!(s.input_type, None);

    assert_eq!(f.forms.len(), 1);
    let form = &f.forms[0];
    assert_eq!(form.tool_name.as_deref(), Some("search"));
    assert_eq!(form.tool_description.as_deref(), Some("Find things"));
    assert_eq!(form.field_count, 4, "hidden inputs are not fields");
}

#[test]
fn page_without_controls_has_no_inputs_or_forms() {
    let f = facts_for(
        "<html><head><title>No controls title</title></head><body><p>No controls</p></body></html>",
        &[],
    );
    assert!(f.inputs.is_empty());
    assert!(f.forms.is_empty());
}

#[test]
fn animations_name_their_properties_and_compositing() {
    let f = facts_for(
        r#"<html><head><title>Animation page title</title>
        <style>@keyframes spin{from{transform:rotate(0deg)}to{transform:rotate(360deg)}}
        @keyframes grow{from{width:0px}to{width:10px}}</style></head><body>
        <div id="spin" style="animation: spin 1s linear infinite"></div>
        <div id="grow" style="animation-name: grow; animation-duration: 1s"></div>
        <div id="fade" style="transition: opacity 0.3s"></div>
        <div id="still"></div></body></html>"#,
        &[],
    );
    let find = |id: &str| {
        f.animations
            .iter()
            .find(|a| a.snippet.contains(&format!("id=\"{id}\"")))
    };
    let spin = find("spin").expect("spin animates");
    assert_eq!(spin.animation_name.as_deref(), Some("spin"));
    assert_eq!(spin.properties, vec!["transform".to_string()]);
    assert!(spin.composited);

    let grow = find("grow").expect("grow animates");
    assert_eq!(grow.properties, vec!["width".to_string()]);
    assert!(!grow.composited);

    let fade = find("fade").expect("fade transitions");
    assert_eq!(fade.animation_name, None);
    assert_eq!(fade.properties, vec!["opacity".to_string()]);
    assert!(fade.composited);

    assert!(find("still").is_none());
}

#[test]
fn page_without_animation_has_none() {
    let f = facts_for(
        "<html><head><title>Static page title</title></head><body><p>x</p></body></html>",
        &[],
    );
    assert!(f.animations.is_empty());
}

#[test]
fn above_fold_blocks_list_visible_boxes_largest_first() {
    let f = facts_for(
        r#"<html><head><title>Fold page title here</title></head><body>
        <h1 id="t" style="font-size:40px;font-family:'Georgia', serif">Big heading</h1>
        <img id="i" src="/hero.png" style="width:200px;height:100px">
        <div style="height:1500px"></div>
        <p id="far">Far away text</p></body></html>"#,
        &[],
    );
    let text: Vec<_> = f
        .above_fold_blocks
        .iter()
        .filter(|b| b.kind == "text")
        .collect();
    assert_eq!(text.len(), 1, "only the heading is above the fold");
    assert_eq!(text[0].font_family.as_deref(), Some("Georgia"));
    let image = f
        .above_fold_blocks
        .iter()
        .find(|b| b.kind == "image")
        .expect("image block");
    assert_eq!(image.src.as_deref(), Some("https://ex.test/hero.png"));
    assert!(image.area_desktop > 0 && image.area_mobile > 0);
    let keys: Vec<i64> = f
        .above_fold_blocks
        .iter()
        .map(|b| b.area_mobile.max(b.area_desktop))
        .collect();
    assert!(keys.windows(2).all(|w| w[0] >= w[1]), "{keys:?}");
}

#[test]
fn content_below_the_fold_gives_no_blocks() {
    let f = facts_for(
        r#"<html><head><title>Below fold title</title></head><body>
        <div style="height:2000px"></div><p>below</p></body></html>"#,
        &[],
    );
    assert!(f.above_fold_blocks.is_empty());
}

#[test]
fn hidden_content_gives_no_fold_block() {
    let f = facts_for(
        r#"<html><head><title>Hidden fold title</title></head><body>
        <p style="display:none">gone</p><p>shown</p></body></html>"#,
        &[],
    );
    assert_eq!(
        f.above_fold_blocks
            .iter()
            .filter(|b| b.kind == "text")
            .count(),
        1
    );
}

#[test]
fn lighthouse_mobile_layout_and_axe_run_are_recorded() {
    let f = facts_with_lighthouse(
        r#"<html><head><title>Axe page title here</title></head><body><p>x</p></body></html>"#,
    );
    assert_eq!(f.lighthouse_mobile.width, 412);
    assert_eq!(f.lighthouse_mobile.height, 823);
    assert_eq!(f.axe.version, "webfold-axe/1");
    assert_eq!(f.axe_desktop.version, "webfold-axe/1");
    assert!(f.final_screenshot_mobile.is_some());
}

#[test]
fn the_plain_audit_skips_the_lighthouse_viewports_axe_run_and_screenshots() {
    // Without `options.lighthouse` the Lighthouse-only work is not done: nothing is laid out at
    // 412x823 or 1350x940, and the desktop axe run and the screenshots are empty.
    let f = facts_for(
        r#"<html><head><title>Plain page title</title></head><body><p>x</p></body></html>"#,
        &[],
    );
    assert_eq!(f.lighthouse_mobile.width, 0);
    assert_eq!(f.lighthouse_desktop.width, 0);
    assert!(f.axe.version.is_empty());
    assert!(f.axe_desktop.version.is_empty());
    assert!(f.final_screenshot_mobile.is_none());
    assert!(f.final_screenshot_desktop.is_none());
    // The SEO layout facts are still there.
    assert_eq!(f.desktop.width, 1280);
}

/// The layout facts of one page, with the Lighthouse work turned on.
fn facts_with_lighthouse(html: &str) -> LayoutFacts {
    let routes: Vec<(&str, u16, &str)> = vec![("https://ex.test/page", 200, html)];
    let site = MockSite::new(&routes);
    let rt = runtime();
    let options = AuditOptions {
        lighthouse: true,
        ..AuditOptions::offline()
    };
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: "https://ex.test/page",
        origin: ORIGIN,
        options: &options,
    };
    let pages = vec![page("https://ex.test/page", 200, html)];
    let mut out = super::collect(&cx, &pages, &[]);
    out.remove(0)
}

#[test]
fn unrendered_page_has_no_axe_or_lighthouse_facts() {
    let f =
        collect_unrendered("<html><head><title>Skipped page</title></head><body></body></html>");
    assert!(f.axe.version.is_empty());
    assert_eq!(f.lighthouse_mobile.width, 0);
    assert!(f.error.is_some());
}

/// A page served as `served`, whose script made it `rendered`: the layout facts after the script ran are compared
/// with the served layout.
fn collect_after_script(served: &str, rendered: &str) -> LayoutFacts {
    use crate::seo_probe::render::RenderFacts;
    let site = MockSite::new(&[(PAGE_URL, 200, served)]);
    let rt = runtime();
    let options = AuditOptions::offline();
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: PAGE_URL,
        origin: ORIGIN,
        options: &options,
    };
    let pages = vec![page(PAGE_URL, 200, served)];
    let render = RenderFacts {
        ran: true,
        rendered_html: rendered.to_string(),
        html_at_load: Some(served.to_string()),
        static_node_count: 6,
        rendered_node_count: 8,
        ..RenderFacts::default()
    };
    let mut out = collect(&cx, &pages, &[render]);
    out.remove(0)
}

#[test]
fn a_banner_inserted_after_load_above_text_moves_the_text() {
    let served =
        r#"<html><body><p id="text">Hello there, this is the page text.</p></body></html>"#;
    let rendered = r#"<html><body><div id="banner" style="height:100px">Sale</div><p id="text">Hello there, this is the page text.</p></body></html>"#;
    let facts = collect_after_script(served, rendered);
    assert!(facts.error.is_none(), "{:?}", facts.error);
    assert!(
        facts
            .injected_shifts
            .iter()
            .any(|s| s.inserted.contains("banner")),
        "{:?} note={:?}",
        facts.injected_shifts,
        facts.injected_note
    );
}

#[test]
fn no_inserted_nodes_means_no_injected_layout() {
    let html = r#"<html><body><p id="text">Hello there.</p></body></html>"#;
    let site = MockSite::new(&[(PAGE_URL, 200, html)]);
    let rt = runtime();
    let options = AuditOptions::offline();
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: PAGE_URL,
        origin: ORIGIN,
        options: &options,
    };
    let pages = vec![page(PAGE_URL, 200, html)];
    let mut out = collect(&cx, &pages, &[]);
    let facts = out.remove(0);
    assert!(facts.injected_shifts.is_empty());
    assert!(facts.injected_note.is_none());
}
