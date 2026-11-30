//! In-process capture through the `webfold` library: fetch (or read) HTML, build the DOM and
//! render it with `webfold::render::render_page`, webfold's deterministic page renderer.
//!
//! Claim scope: **stable webfold-rendered regression** (the same HTML and options give the same
//! PNG bytes), never "matches Chrome". This is webfold's own layout and rasteriser with its
//! bundled Liberation fonts, not a browser engine.
//!
//! What the request options do here (verified against the pinned webfold revision, see
//! `docs/RENDER.md` in that repository):
//!
//! * `viewport`: the layout viewport in CSS pixels.
//! * `scale`: `RenderOptions::device_scale_factor`. The PNG is `viewport * scale` pixels
//!   (rounded); webfold accepts `(0, 8]` and anything else is an `InvalidRequest`.
//! * `full_page`: the capture grows to the document's true content height
//!   (`webfold::render::layout_metrics`), clamped to `[viewport height, max_full_page_height]`.
//!   The width stays the viewport width, so a wide overflowing page is cut at the viewport edge.
//! * `theme` (`light` / `dark`): `@media` rules in `<style>` blocks are resolved against the
//!   emulated viewport and `prefers-color-scheme` before rendering, the way webfold's own CDP
//!   server does it. The resolved markup is also what `CaptureOutput::html` returns, so the
//!   accessibility audit judges the same medium as the screenshot. Other theme names are
//!   reported as not applied, and `prefers-color-scheme` blocks are left unapplied (they are
//!   not resolved as light). `theme_attribute` can
//!   additionally set an `<html>` attribute for pages that switch theme with a data attribute.
//! * Linear gradients and uniform `border-radius` are painted (tested in
//!   `tests/capture_tests.rs`); webfold's `docs/RENDER.md` lists the rest of its paint coverage.
//!
//! Still unsupported, and reported as warnings on the output rather than silently ignored:
//!
//! * JavaScript is not executed (a page with `<script>` gets a warning).
//! * External stylesheets (`<link rel="stylesheet">`) are not loaded.
//! * External images are not fetched (only `data:` URLs decode); every image the renderer could
//!   not load is listed.
//! * Locales are not emulated.
//! * CSS outside webfold's subset (flexbox, grid, floats, `calc()`, pseudo-elements, ...) is
//!   laid out differently from a browser without any warning: webfold does not report it.

use super::{
    validate_request, CaptureBackend, CaptureError, CaptureFuture, CaptureOutput, CaptureRequest,
    NetworkEntry,
};
use webfold::css::{ColorScheme, MediaFeatures, MediaQueryList};
use webfold::dom::Document;
use webfold::fetch::native::NativeFetcher;
use webfold::fetch::{FetchBackend, FetchOptions};
use webfold::render::{
    layout_metrics, render_page_with_images, Clip, NoImages, RenderError, RenderOptions,
    ScreenshotFormat,
};

/// Capture backend that renders in this process with webfold.
#[derive(Debug, Clone, Default)]
pub struct WebfoldBackend {
    /// Permit fetching `http://127.0.0.1` / `localhost` pages. Sets webfold's process-wide
    /// destination policy; leave `false` (the default) for untrusted URLs.
    pub allow_loopback: bool,
    /// When set, the theme name is written to this attribute on `<html>` (for example
    /// `data-theme`), the only theme switch webfold's renderer can honour.
    pub theme_attribute: Option<String>,
}

impl WebfoldBackend {
    pub fn new() -> Self {
        Self::default()
    }
}

/// End index of the CSS string (`"..."` / `'...'`, backslash escapes, ended by an unescaped
/// newline like a CSS bad-string) or `/* ... */` comment that starts at byte `i`, or `None` when
/// `css[i..]` starts neither. Braces inside them are not syntax.
fn skip_literal(css: &str, i: usize) -> Option<usize> {
    let b = css.as_bytes();
    match b.get(i)? {
        &q @ (b'"' | b'\'') => {
            let mut j = i + 1;
            while j < b.len() {
                match b[j] {
                    b'\\' => j += 2,
                    c if c == q => return Some(j + 1),
                    b'\n' => return Some(j),
                    _ => j += 1,
                }
            }
            Some(b.len())
        }
        b'/' if b.get(i + 1) == Some(&b'*') => {
            Some(css[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2))
        }
        _ => None,
    }
}

/// Replace every `@media` block of `css` by its body when the query matches `m`, and drop it
/// when it does not. Nested blocks are flattened recursively; everything else is untouched.
/// Braces inside CSS strings and comments do not end a block.
///
/// `unknown_scheme` is for an emulated theme that is neither light nor dark: a block whose
/// condition mentions `prefers-color-scheme` is dropped (it matches neither value), instead of
/// being resolved as if the page were light.
///
/// This is the same flattening webfold's CDP server applies before it renders (that function is
/// private to webfold, so it is reproduced here on top of the public `MediaQueryList`). Needed
/// because the renderer evaluates `@media` in a `<style>` block against a fixed default medium
/// (1280x720, light) unless the block was flattened first.
pub fn flatten_media(css: &str, m: &MediaFeatures, unknown_scheme: bool) -> String {
    let mut out = String::with_capacity(css.len());
    let mut i = 0;
    while i < css.len() {
        if let Some(end) = skip_literal(css, i) {
            out.push_str(&css[i..end]);
            i = end;
            continue;
        }
        if css[i..].starts_with("@media") {
            if let Some(open) = css[i..].find('{').map(|o| i + o) {
                let prelude = css[i + "@media".len()..open].trim();
                let mut depth = 0usize;
                let mut end = None;
                let mut j = open;
                while j < css.len() {
                    if let Some(lit_end) = skip_literal(css, j) {
                        j = lit_end;
                        continue;
                    }
                    match css.as_bytes()[j] {
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if let Some(end) = end {
                    let scheme_query = prelude
                        .to_ascii_lowercase()
                        .contains("prefers-color-scheme");
                    if !(unknown_scheme && scheme_query)
                        && MediaQueryList::parse(prelude).matches(m)
                    {
                        out.push_str(&flatten_media(&css[open + 1..end], m, unknown_scheme));
                        out.push('\n');
                    }
                    i = end + 1;
                    continue;
                }
            }
        }
        let ch = css[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Resolve the `@media` rules of every `<style>` block in the markup against `m`, leaving the
/// rest of the document byte-for-byte as it was. The result is both what gets rendered and what
/// the accessibility audit reads, so the two judge the same emulated medium.
pub fn flatten_media_in_html(html: &str, m: &MediaFeatures, unknown_scheme: bool) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find("<style") {
        let tag = pos + rel;
        let after = tag + "<style".len();
        if !matches!(
            lower.as_bytes().get(after),
            Some(b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/')
        ) {
            out.push_str(&html[pos..after]);
            pos = after;
            continue;
        }
        let Some(gt) = lower[after..].find('>').map(|o| after + o + 1) else {
            break;
        };
        let Some(close) = lower[gt..].find("</style").map(|o| gt + o) else {
            break;
        };
        out.push_str(&html[pos..gt]);
        let css = &html[gt..close];
        if css.contains("@media") {
            out.push_str(&flatten_media(css, m, unknown_scheme));
        } else {
            out.push_str(css);
        }
        pos = close;
    }
    out.push_str(&html[pos..]);
    out
}

/// True when the markup contains a `<script` tag. webfold's DOM builder drops `<script>`
/// elements, so this reads the source text.
fn has_script(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.match_indices("<script").any(|(i, _)| {
        matches!(
            lower.as_bytes().get(i + "<script".len()),
            Some(b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/')
        )
    })
}

/// True when the document links an external stylesheet (`<link rel="... stylesheet ...">`).
fn has_external_stylesheet(doc: &Document) -> bool {
    doc.elements.iter().any(|e| {
        e.tag_name.eq_ignore_ascii_case("link")
            && e.attr("rel").is_some_and(|rel| {
                rel.split_ascii_whitespace()
                    .any(|t| t.eq_ignore_ascii_case("stylesheet"))
            })
    })
}

/// Sets `attr="value"` on the first `<html ...>` tag, replacing an existing value for the
/// same attribute. Returns the markup unchanged if there is no `<html` tag.
pub fn set_html_attribute(html: &str, attr: &str, value: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let Some(start) = lower.find("<html") else {
        return html.to_string();
    };
    let after = start + "<html".len();
    // Must be the tag `<html`, not `<htmlfoo`.
    match lower.as_bytes().get(after) {
        Some(b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/') => {}
        _ => return html.to_string(),
    }
    let Some(rel_end) = lower[after..].find('>') else {
        return html.to_string();
    };
    let end = after + rel_end;
    let tag_body = &html[after..end];
    let esc = value.replace('&', "&amp;").replace('"', "&quot;");
    // Remove any existing occurrence of the attribute (quoted or bare).
    let re = regex::Regex::new(&format!(
        r#"(?i)\s{}\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)"#,
        regex::escape(attr)
    ));
    let cleaned = match re {
        Ok(re) => re.replace(tag_body, "").to_string(),
        Err(_) => tag_body.to_string(),
    };
    let (cleaned, self_closing) = match cleaned.strip_suffix('/') {
        Some(c) => (c.to_string(), true),
        None => (cleaned, false),
    };
    format!(
        "{}{}{} {}=\"{}\"{}>{}",
        &html[..start],
        &html[start..after],
        cleaned.trim_end(),
        attr,
        esc,
        if self_closing { "/" } else { "" },
        &html[end + 1..]
    )
}

fn file_url_to_path(url: &str) -> Result<std::path::PathBuf, CaptureError> {
    let u =
        url::Url::parse(url).map_err(|e| CaptureError::InvalidRequest(format!("{url}: {e}")))?;
    u.to_file_path()
        .map_err(|()| CaptureError::InvalidRequest(format!("not a local file URL: {url}")))
}

/// Maps a renderer error to a typed capture error: a bad option is the caller's fault, anything
/// else is a render failure.
fn render_error(e: RenderError) -> CaptureError {
    match e {
        RenderError::InvalidOptions(m) => CaptureError::InvalidRequest(m),
        other => CaptureError::Render(other.to_string()),
    }
}

impl CaptureBackend for WebfoldBackend {
    fn name(&self) -> &str {
        "webfold"
    }

    fn capture<'a>(&'a self, req: &'a CaptureRequest) -> CaptureFuture<'a> {
        Box::pin(async move {
            validate_request(req)?;
            let mut warnings = Vec::new();
            let mut network = Vec::new();

            let scheme = req.url.split(':').next().unwrap_or("").to_ascii_lowercase();
            let mut html = match scheme.as_str() {
                "file" => {
                    let path = file_url_to_path(&req.url)?;
                    tokio::fs::read_to_string(&path).await?
                }
                "http" | "https" => {
                    if self.allow_loopback {
                        webfold::fetch::hop_guard::set_destination_policy(
                            webfold::fetch::hop_guard::DestinationPolicy { loopback: true },
                        );
                    }
                    let fetcher = NativeFetcher::new();
                    let opts = FetchOptions {
                        follow_redirects: true,
                        max_redirects: 5,
                        timeout_ms: req.timeout_ms,
                        ..FetchOptions::default()
                    };
                    let resp = tokio::time::timeout(
                        std::time::Duration::from_millis(req.timeout_ms),
                        fetcher.fetch(&req.url, &opts),
                    )
                    .await
                    .map_err(|_| CaptureError::Timeout(req.timeout_ms))?
                    .map_err(CaptureError::Fetch)?;
                    let mime = resp
                        .headers
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                        .map(|(_, v)| v.clone());
                    network.push(NetworkEntry {
                        url: req.url.clone(),
                        method: "GET".into(),
                        status: Some(resp.status),
                        mime_type: mime,
                        failed: resp.status >= 400,
                        error: None,
                    });
                    if resp.status >= 400 {
                        return Err(CaptureError::Fetch(format!(
                            "{} answered HTTP {}",
                            req.url, resp.status
                        )));
                    }
                    String::from_utf8_lossy(&resp.body).into_owned()
                }
                other => {
                    return Err(CaptureError::Unsupported(format!(
                        "url scheme '{other}' (the webfold backend handles file, http, https)"
                    )))
                }
            };

            if let Some(attr) = &self.theme_attribute {
                html = set_html_attribute(&html, attr, &req.theme);
            }
            let color_scheme = match req.theme.as_str() {
                "light" => Some(ColorScheme::Light),
                "dark" => Some(ColorScheme::Dark),
                other => {
                    // A `theme_attribute` is a separate switch; without one nothing was applied.
                    let note = if self.theme_attribute.is_some() {
                        "only the <html> attribute was set"
                    } else {
                        "no theme applied"
                    };
                    warnings.push(format!(
                        "theme '{other}' is not light/dark; prefers-color-scheme not emulated, \
                         @media (prefers-color-scheme) blocks are left unapplied ({note})"
                    ));
                    None
                }
            };
            warnings.push(
                "locale not applied: the webfold backend does not emulate locales".to_string(),
            );

            let (w, h) = (req.viewport.width, req.viewport.height);
            // Resolve `@media` once, in the markup: the renderer and the accessibility audit
            // (which reads `CaptureOutput::html`) then see the same emulated viewport and scheme.
            html = flatten_media_in_html(
                &html,
                &MediaFeatures {
                    width: w,
                    height: h,
                    color_scheme: color_scheme.unwrap_or_default(),
                    ..MediaFeatures::default()
                },
                color_scheme.is_none(),
            );
            let scale = req.scale;
            let full_page = req.full_page;
            let max_h = req.max_full_page_height.max(h);
            let base = req.url.clone();
            let html_for_render = html.clone();
            let (png, render_warnings) = tokio::task::spawn_blocking(
                move || -> Result<(Vec<u8>, Vec<String>), CaptureError> {
                    let mut notes = Vec::new();
                    let doc = webfold::headless::build_dom_tree(&html_for_render, &base);
                    if has_script(&html_for_render) {
                        notes.push(
                            "JavaScript is not executed: <script> elements are ignored by the \
                             webfold renderer"
                                .to_string(),
                        );
                    }
                    if has_external_stylesheet(&doc) {
                        notes.push(
                            "external stylesheets are not loaded: <link rel=\"stylesheet\"> \
                             contributes nothing to the webfold render"
                                .to_string(),
                        );
                    }
                    let mut opts = RenderOptions {
                        viewport_w: w,
                        viewport_h: h,
                        device_scale_factor: scale as f32,
                        format: ScreenshotFormat::Png,
                        ..RenderOptions::default()
                    };
                    // One image source for measuring and rendering, so the measured content
                    // height is the height of the document that gets painted.
                    let images = NoImages;
                    if full_page {
                        // render_page's own `full_page` errors above its size limits instead of
                        // clamping, so measure the content and capture a clamped rectangle.
                        let metrics =
                            layout_metrics(&doc, None, &images, &opts).map_err(render_error)?;
                        let height = metrics.content_size.1.clamp(h, max_h);
                        opts.clip = Some(Clip {
                            x: 0.0,
                            y: 0.0,
                            width: f64::from(w),
                            height: f64::from(height),
                        });
                    }
                    let shot = render_page_with_images(&doc, None, &images, &opts)
                        .map_err(render_error)?;
                    if !shot.image_errors.is_empty() {
                        let listed: Vec<String> = shot
                            .image_errors
                            .iter()
                            .take(5)
                            .map(|(u, e)| format!("{u} ({e})"))
                            .collect();
                        notes.push(format!(
                            "{} image(s) not rendered (only data: URLs are decoded; external \
                             images are not fetched): {}",
                            shot.image_errors.len(),
                            listed.join(", ")
                        ));
                    }
                    Ok((shot.bytes, notes))
                },
            )
            .await
            .map_err(|e| CaptureError::Render(format!("render task failed: {e}")))??;
            warnings.extend(render_warnings);

            let image =
                image::load_from_memory_with_format(&png, image::ImageFormat::Png)?.to_rgba8();
            Ok(CaptureOutput {
                image,
                html: req.collect_html.then_some(html),
                console: Vec::new(),
                network,
                warnings,
                backend: self.name().to_string(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_attribute_is_added_replaced_and_escaped() {
        assert_eq!(
            set_html_attribute(
                "<html lang=\"en\"><body></body></html>",
                "data-theme",
                "dark"
            ),
            "<html lang=\"en\" data-theme=\"dark\"><body></body></html>"
        );
        assert_eq!(
            set_html_attribute("<HTML data-theme='light' lang=en>x", "data-theme", "dark"),
            "<HTML lang=en data-theme=\"dark\">x"
        );
        assert_eq!(
            set_html_attribute("<html>", "data-theme", "a\"b&c"),
            "<html data-theme=\"a&quot;b&amp;c\">"
        );
    }

    #[test]
    fn html_attribute_leaves_documents_without_an_html_tag_alone() {
        assert_eq!(
            set_html_attribute("<p>hi</p>", "data-theme", "dark"),
            "<p>hi</p>"
        );
        assert_eq!(
            set_html_attribute("<htmlfoo>", "data-theme", "dark"),
            "<htmlfoo>"
        );
    }

    fn dark() -> MediaFeatures {
        MediaFeatures {
            width: 800,
            height: 600,
            color_scheme: ColorScheme::Dark,
            ..MediaFeatures::default()
        }
    }

    #[test]
    fn flatten_media_keeps_matching_blocks_and_drops_the_rest() {
        let css = "p{a:b} @media (prefers-color-scheme: dark){ p{c:d} } \
                   @media (min-width: 2000px){ p{e:f} } @media print{ p{g:h} }";
        let dark_out = flatten_media(css, &dark(), false);
        assert!(dark_out.contains("p{c:d}"), "{dark_out}");
        assert!(dark_out.contains("p{a:b}"), "{dark_out}");
        assert!(
            !dark_out.contains("e:f") && !dark_out.contains("g:h"),
            "{dark_out}"
        );
        assert!(!dark_out.contains("@media"), "{dark_out}");
        let light_out = flatten_media(css, &MediaFeatures::default(), false);
        assert!(!light_out.contains("c:d"), "{light_out}");
    }

    #[test]
    fn flatten_media_survives_multibyte_css_and_unbalanced_blocks() {
        let m = dark();
        assert_eq!(
            flatten_media("a::after{content:'é'}", &m, false),
            "a::after{content:'é'}"
        );
        // An unterminated block is copied through untouched instead of panicking.
        assert!(
            flatten_media("@media (prefers-color-scheme: dark){ p{c:d}", &m, false)
                .contains("@media")
        );
        // Escapes and unterminated strings must not panic either.
        let _ = flatten_media("p{content:\"\\é", &m, false);
        let _ = flatten_media("p{content:'a\n}@media print{q{r:s}}", &m, false);
    }

    #[test]
    fn flatten_media_ignores_braces_in_strings_and_comments() {
        let css = "@media (prefers-color-scheme: dark){ a::before{content:\"}\"} \
                   b{background:url('data:x;y}z')} /* } */ c{d:e} } tail{f:g}";
        let out = flatten_media(css, &dark(), false);
        assert!(out.contains("c{d:e}"), "{out}");
        assert!(out.contains("url('data:x;y}z')"), "{out}");
        assert!(out.contains("tail{f:g}"), "{out}");
        assert!(!out.contains("@media"), "{out}");
        // And when the block does not match, all of it (not just up to the first `}`) goes.
        let light = flatten_media(css, &MediaFeatures::default(), false);
        assert!(
            !light.contains("c{d:e}") && !light.contains("data:x"),
            "{light}"
        );
        assert!(light.contains("tail{f:g}"), "{light}");
        // An `@media` written inside a comment or string is not a media rule.
        let quoted = flatten_media(
            "/* @media print{x{y:z}} */ a{content:\"@media\"}",
            &dark(),
            false,
        );
        assert!(quoted.contains("@media print{x{y:z}}") && quoted.contains("content:\"@media\""));
    }

    #[test]
    fn unknown_scheme_leaves_color_scheme_blocks_unapplied() {
        let css = "@media (prefers-color-scheme: light){a{b:c}} \
                   @media (prefers-color-scheme: dark){d{e:f}} @media (min-width:100px){g{h:i}}";
        let m = MediaFeatures {
            width: 800,
            ..MediaFeatures::default()
        };
        let out = flatten_media(css, &m, true);
        assert!(!out.contains("b:c") && !out.contains("e:f"), "{out}");
        assert!(out.contains("g{h:i}"), "width queries still resolve: {out}");
        assert!(flatten_media(css, &m, false).contains("b:c"));
    }

    #[test]
    fn flatten_media_in_html_rewrites_only_style_blocks() {
        let html = "<html><head><STYLE type=\"text/css\">p{color:red} \
                    @media (prefers-color-scheme: dark){p{color:blue}}</STYLE></head>\
                    <body><p>@media (x){y}</p><styles>@media</styles></body></html>";
        let out = flatten_media_in_html(html, &dark(), false);
        assert!(
            out.contains("p{color:blue}") && !out.contains("(prefers-color-scheme"),
            "{out}"
        );
        assert!(
            out.contains("<p>@media (x){y}</p><styles>@media</styles>"),
            "{out}"
        );
        // No <style> at all, and an unterminated one, come back unchanged.
        assert_eq!(
            flatten_media_in_html("<p>x</p>", &dark(), false),
            "<p>x</p>"
        );
        let open = "<style>@media print{a{b:c}}";
        assert_eq!(flatten_media_in_html(open, &dark(), false), open);
    }

    #[test]
    fn script_and_stylesheet_detection_reads_the_dom() {
        let doc = webfold::headless::build_dom_tree(
            "<html><head><link rel=\"preload stylesheet\" href=\"a.css\"></head>\
             <body><script>1</script></body></html>",
            "file:///t.html",
        );
        assert!(has_script("<body><SCRIPT type=x>1</script>"));
        assert!(has_script("<script>1</script>"));
        assert!(!has_script("<scripted>nope</scripted><p>script</p>"));
        assert!(has_external_stylesheet(&doc));
        let plain = webfold::headless::build_dom_tree(
            "<html><head><link rel=\"icon\" href=\"a.ico\"></head><body>x</body></html>",
            "file:///t.html",
        );
        assert!(!has_external_stylesheet(&plain));
    }
}
