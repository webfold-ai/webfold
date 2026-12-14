//! The Emulation domain and the viewport-dependent Page methods: per-page viewport, device
//! scale factor, emulated media, locale, timezone, touch, geolocation, script execution,
//! `Page.getLayoutMetrics` and `Page.captureScreenshot` (both through `render::*`).
//!
//! Emulated media (`prefers-color-scheme`, `prefers-reduced-motion`, `forced-colors`, `print`,
//! the viewport size) reaches three places: `window.matchMedia` in page script, the `@media`
//! rules of the document's own `<style>` blocks (flattened against the emulated medium before
//! layout and rendering, because `layout::rich_stylesheet` always evaluates `@media` against the
//! default medium), and the cascade used by `css::*` callers.

use super::*;
use crate::css::{ColorScheme, MediaFeatures, MediaQueryList};
use crate::dom::Document;
use std::borrow::Cow;

#[derive(Default, Clone)]
pub(super) struct EmuState {
    pub dsf: f64,
    pub mobile: bool,
    pub screen_w: i64,
    pub screen_h: i64,
    /// `""`, `"screen"` or `"print"`.
    pub media_type: String,
    pub features: Vec<(String, String)>,
    pub locale: Option<String>,
    pub timezone: Option<String>,
    /// `(r, g, b, alpha 0..=1)` from `setDefaultBackgroundColorOverride`.
    pub background: Option<(u8, u8, u8, f64)>,
    pub touch: bool,
    pub max_touch_points: i64,
    pub scripts_disabled: bool,
    pub geolocation: Option<(f64, f64, f64)>,
}

impl EmuState {
    fn feature(&self, name: &str) -> Option<&str> {
        self.features
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// The medium `@media` rules are evaluated against.
    pub(super) fn media_features(&self, vw: i64, vh: i64) -> MediaFeatures {
        MediaFeatures {
            width: vw.max(0) as u32,
            height: vh.max(0) as u32,
            color_scheme: if self.feature("prefers-color-scheme") == Some("dark") {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            },
            reduced_motion: self.feature("prefers-reduced-motion") == Some("reduce"),
            forced_colors: self.feature("forced-colors") == Some("active"),
            print: self.media_type == "print",
        }
    }
}

// ───────────────────────────── @media flattening ──────────────────────────────

/// Replace every `@media` block of `css` by its body when the query matches `m`, and drop it
/// when it does not. Nested blocks are flattened recursively; everything else is untouched.
pub(super) fn flatten_media(css: &str, m: &MediaFeatures) -> String {
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut i = 0;
    while i < bytes.len() {
        if css[i..].starts_with("@media") {
            if let Some(open) = css[i..].find('{').map(|o| i + o) {
                let prelude = css[i + "@media".len()..open].trim();
                // find the matching close brace
                let mut depth = 0usize;
                let mut end = None;
                for (j, ch) in css[open..].char_indices() {
                    match ch {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(open + j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(end) = end {
                    if MediaQueryList::parse(prelude).matches(m) {
                        out.push_str(&flatten_media(&css[open + 1..end], m));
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

/// `doc` with its `<style>` blocks' and linked sheets' `@media` rules resolved against `m`.
/// A linked sheet's `media` attribute is wrapped as an `@media` block first, so it is resolved
/// against the same medium as the CSS it guards (layout later re-reads the flattened text with
/// the default medium, so resolving it here is what makes layout and computed style agree).
/// Borrowed when nothing uses `@media` and no link carries a `media` attribute.
pub(super) fn with_media_applied<'a>(doc: &'a Document, m: &MediaFeatures) -> Cow<'a, Document> {
    let uses_media = doc.elements.iter().enumerate().any(|(i, e)| {
        e.tag_name.eq_ignore_ascii_case("style") && doc.inner_text(i).contains("@media")
    }) || doc
        .linked_styles
        .iter()
        .any(|(_, s)| !s.meta.media.is_empty() || s.css.contains("@media"));
    if !uses_media {
        return Cow::Borrowed(doc);
    }
    let mut d = doc.clone();
    for i in 0..d.elements.len() {
        if !d.elements[i].tag_name.eq_ignore_ascii_case("style") {
            continue;
        }
        let kids: Vec<usize> = d.elements[i]
            .node
            .children
            .iter()
            .filter_map(|c| match c {
                crate::dom::ChildRef::Text(t) => Some(*t),
                crate::dom::ChildRef::Element(_) => None,
            })
            .collect();
        for t in kids {
            let flat = flatten_media(&d.nodes[t].node_value, m);
            d.nodes[t].node_value = flat;
        }
    }
    for (_, sheet) in &mut d.linked_styles {
        let media = std::mem::take(&mut sheet.meta.media);
        let guarded = if media.is_empty() {
            sheet.css.clone()
        } else {
            format!("@media {media} {{\n{}\n}}", sheet.css)
        };
        sheet.css = flatten_media(&guarded, m);
    }
    Cow::Owned(d)
}

// ──────────────────────────────── state → engine ────────────────────────────────

/// Send the page's emulated environment to the engine (what script can observe).
pub(super) async fn push_env(session: &mut Session, id: u64) {
    let url = session_url(session, id).await;
    push_env_for(session, id, &url).await;
}

/// [`push_env`] for a page that is about to load `url` (its origin decides permissions).
pub(super) async fn push_env_for(session: &mut Session, id: u64, url: &str) {
    let (vw, vh) = viewport_size(session, id);
    let ctx = session.context_of(id);
    let origin = origin_for_url(url);
    let geolocation_allowed = session.contexts.get(&ctx).is_some_and(|c| {
        [origin.as_str(), "*"].iter().any(|key| {
            c.permissions
                .get(*key)
                .is_some_and(|p| p.iter().any(|x| x == "geolocation"))
        })
    });
    // the origin's own entries win over the context-wide ones; `!name` marks a denial
    let mut permissions: Vec<(String, String)> = Vec::new();
    if let Some(c) = session.contexts.get(&ctx) {
        for key in ["*", origin.as_str()] {
            for entry in c.permissions.get(key).into_iter().flatten() {
                let (name, state) = match entry.strip_prefix('!') {
                    Some(n) => (n.to_string(), "denied"),
                    None => (entry.clone(), "granted"),
                };
                permissions.retain(|(n, _)| *n != name);
                permissions.push((name, state.to_string()));
            }
        }
    }
    let st = session.page_state(id);
    let emu = st.emu.clone();
    let env = crate::engine::PageEnv {
        width: st.viewport_width,
        height: st.viewport_height,
        device_scale_factor: emu.dsf,
        screen_width: emu.screen_w,
        screen_height: emu.screen_h,
        scroll_x: st.scroll_x,
        scroll_y: st.scroll_y,
        media: emu.media_features(vw, vh),
        locale: emu.locale.clone(),
        max_touch_points: if emu.touch {
            emu.max_touch_points.max(1)
        } else {
            0
        },
        scripts_disabled: emu.scripts_disabled,
        geolocation: emu.geolocation,
        geolocation_allowed,
        permissions,
    };
    session.engine.lock().await.set_environment(id, env);
}

type R = Result<Value, (i64, String)>;

fn bad(msg: &str) -> (i64, String) {
    (-32602, msg.to_string())
}

pub(super) async fn set_device_metrics_override(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let w = params["width"]
        .as_i64()
        .ok_or_else(|| bad("missing width"))?;
    let h = params["height"]
        .as_i64()
        .ok_or_else(|| bad("missing height"))?;
    let dsf = params["deviceScaleFactor"]
        .as_f64()
        .ok_or_else(|| bad("missing deviceScaleFactor"))?;
    if !(0..=10_000_000).contains(&w) || !(0..=10_000_000).contains(&h) {
        return Err(bad(
            "Width and height values must be positive, not greater than 10000000",
        ));
    }
    if !(0.0..=10.0).contains(&dsf) {
        return Err(bad("deviceScaleFactor must be between 0 and 10"));
    }
    let st = session.page_state(id);
    st.viewport_width = w;
    st.viewport_height = h;
    st.emu.dsf = dsf;
    st.emu.mobile = params["mobile"].as_bool().unwrap_or(false);
    st.emu.screen_w = params["screenWidth"].as_i64().unwrap_or(0);
    st.emu.screen_h = params["screenHeight"].as_i64().unwrap_or(0);
    push_env(session, id).await;
    Ok(empty())
}

pub(super) async fn clear_device_metrics_override(session: &mut Session) -> R {
    let id = target_id(session)?;
    let st = session.page_state(id);
    st.viewport_width = 0;
    st.viewport_height = 0;
    st.emu.dsf = 0.0;
    st.emu.mobile = false;
    st.emu.screen_w = 0;
    st.emu.screen_h = 0;
    push_env(session, id).await;
    Ok(empty())
}

pub(super) async fn set_visible_size(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let w = params["width"]
        .as_i64()
        .ok_or_else(|| bad("missing width"))?;
    let h = params["height"]
        .as_i64()
        .ok_or_else(|| bad("missing height"))?;
    if w <= 0 || h <= 0 {
        return Err(bad("Width and height values must be positive"));
    }
    let st = session.page_state(id);
    st.viewport_width = w;
    st.viewport_height = h;
    push_env(session, id).await;
    Ok(empty())
}

pub(super) async fn set_emulated_media(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let media = params["media"].as_str().unwrap_or("").to_ascii_lowercase();
    if !matches!(media.as_str(), "" | "screen" | "print") {
        return Err(bad("media must be '', 'screen' or 'print'"));
    }
    let features: Vec<(String, String)> = params["features"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| {
                    Some((
                        f["name"].as_str()?.to_string(),
                        f["value"].as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let st = session.page_state(id);
    st.emu.media_type = media;
    st.emu.features = features;
    push_env(session, id).await;
    Ok(empty())
}

pub(super) async fn set_locale_override(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let loc = params["locale"].as_str().unwrap_or("");
    let valid = loc.is_empty()
        || (loc.split('-').all(|p| {
            !p.is_empty() && p.len() <= 8 && p.chars().all(|c| c.is_ascii_alphanumeric())
        }) && loc.split('-').next().is_some_and(|l| {
            (2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_alphabetic())
        }));
    if !valid {
        return Err((-32000, format!("Invalid locale: {loc}")));
    }
    session.page_state(id).emu.locale = (!loc.is_empty()).then(|| loc.to_string());
    push_env(session, id).await;
    Ok(empty())
}

pub(super) fn set_timezone_override(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let tz = params["timezoneId"].as_str().unwrap_or("");
    let segment_ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))
    };
    let valid = tz.is_empty()
        || matches!(tz, "UTC" | "GMT")
        || (tz.contains('/')
            && tz.split('/').all(segment_ok)
            && tz.chars().next().is_some_and(|c| c.is_ascii_uppercase()));
    if !valid {
        return Err((-32000, format!("Invalid timezone id: {tz}")));
    }
    session.page_state(id).emu.timezone = (!tz.is_empty()).then(|| tz.to_string());
    Ok(empty())
}

pub(super) fn set_default_background(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let color = params.get("color").filter(|c| c.is_object());
    session.page_state(id).emu.background = match color {
        None => None,
        Some(c) => {
            let ch = |k: &str| {
                c[k].as_i64()
                    .filter(|v| (0..=255).contains(v))
                    .ok_or_else(|| bad("color components must be 0..255"))
            };
            let a = c["a"].as_f64().unwrap_or(1.0);
            if !(0.0..=1.0).contains(&a) {
                return Err(bad("alpha must be 0..1"));
            }
            Some((ch("r")? as u8, ch("g")? as u8, ch("b")? as u8, a))
        }
    };
    Ok(empty())
}

pub(super) async fn set_touch_emulation(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let enabled = params["enabled"]
        .as_bool()
        .ok_or_else(|| bad("missing enabled"))?;
    let max = params["maxTouchPoints"].as_i64().unwrap_or(1);
    if !(1..=16).contains(&max) {
        return Err(bad("maxTouchPoints must be between 1 and 16"));
    }
    let st = session.page_state(id);
    st.emu.touch = enabled;
    st.emu.max_touch_points = max;
    push_env(session, id).await;
    Ok(empty())
}

pub(super) async fn set_script_execution_disabled(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    session.page_state(id).emu.scripts_disabled = params["value"]
        .as_bool()
        .ok_or_else(|| bad("missing value"))?;
    push_env(session, id).await;
    Ok(empty())
}

pub(super) async fn set_geolocation_override(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    session.page_state(id).emu.geolocation =
        match (params["latitude"].as_f64(), params["longitude"].as_f64()) {
            (Some(lat), Some(lon)) => {
                if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
                    return Err(bad("latitude must be -90..90 and longitude -180..180"));
                }
                Some((
                    lat,
                    lon,
                    params["accuracy"].as_f64().unwrap_or(0.0).max(0.0),
                ))
            }
            (None, None) => None,
            _ => return Err(bad("latitude and longitude must be given together")),
        };
    push_env(session, id).await;
    Ok(empty())
}

pub(super) fn emulation_state(session: &mut Session) -> R {
    let id = target_id(session)?;
    let (vw, vh) = viewport_size(session, id);
    let e = session.page_state(id).emu.clone();
    Ok(json!({
        "viewport": {"width": vw, "height": vh},
        "deviceScaleFactor": if e.dsf > 0.0 { e.dsf } else { 1.0 },
        "mobile": e.mobile,
        "media": e.media_type,
        "features": e.features.iter().map(|(n, v)| json!({"name": n, "value": v})).collect::<Vec<_>>(),
        "locale": e.locale,
        "timezoneId": e.timezone,
        "touch": e.touch,
        "scriptExecutionDisabled": e.scripts_disabled,
        "geolocation": e.geolocation.map(|(la, lo, ac)| json!({"latitude": la, "longitude": lo, "accuracy": ac})),
        "defaultBackground": e.background.map(|(r, g, b, a)| json!({"r": r, "g": g, "b": b, "a": a})),
    }))
}

// ─────────────────────────── layout metrics and screenshots ───────────────────────────

fn render_error(e: &crate::render::RenderError) -> (i64, String) {
    use crate::render::RenderError as E;
    match e {
        E::ContentTooLarge { .. } => (-32000, format!("Cannot take screenshot: {e}")),
        E::InvalidOptions(_) | E::EmptyCapture => (-32602, e.to_string()),
        _ => (-32000, e.to_string()),
    }
}

fn base_options(session: &mut Session, id: u64) -> crate::render::RenderOptions {
    let (vw, vh) = viewport_size(session, id);
    let emu = session.page_state(id).emu.clone();
    let mut o = crate::render::RenderOptions {
        viewport_w: vw.clamp(1, i64::from(u32::MAX)) as u32,
        viewport_h: vh.clamp(1, i64::from(u32::MAX)) as u32,
        device_scale_factor: if emu.dsf > 0.0 { emu.dsf as f32 } else { 1.0 },
        ..Default::default()
    };
    if let Some((r, g, b, a)) = emu.background {
        o.background = if a <= 0.0 {
            crate::render::Background::Transparent
        } else {
            crate::render::Background::Opaque(crate::render::Rgba(
                r,
                g,
                b,
                (a * 255.0).round() as u8,
            ))
        };
    }
    o
}

pub(super) async fn page_get_layout_metrics(session: &mut Session) -> R {
    let id = target_id(session)?;
    let opts = base_options(session, id);
    let (vw, vh) = viewport_size(session, id);
    let media = session.page_state(id).emu.media_features(vw, vh);
    let (sx, sy) = {
        let st = session.page_state(id);
        (st.scroll_x, st.scroll_y)
    };
    let m = session
        .engine
        .lock()
        .await
        .with_document(id, |doc| {
            let doc = with_media_applied(doc, &media);
            crate::render::layout_metrics(&doc, None, &crate::render::NoImages, &opts)
        })
        .ok_or((-32000, "no document".to_string()))?
        .map_err(|e| render_error(&e))?;
    let (cw, ch) = (m.layout_viewport.0, m.layout_viewport.1);
    let layout_vp = json!({"pageX": sx, "pageY": sy, "clientWidth": cw, "clientHeight": ch});
    let visual_vp = json!({
        "offsetX": 0, "offsetY": 0, "pageX": sx, "pageY": sy,
        "clientWidth": cw, "clientHeight": ch, "scale": 1, "zoom": 1
    });
    let content = json!({"x": 0, "y": 0, "width": m.content_size.0, "height": m.content_size.1});
    Ok(json!({
        "layoutViewport": layout_vp,
        "visualViewport": visual_vp,
        "contentSize": content,
        "cssLayoutViewport": layout_vp,
        "cssVisualViewport": visual_vp,
        "cssContentSize": content,
    }))
}

pub(super) async fn page_capture_screenshot(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let mut opts = base_options(session, id);
    opts.focus = session.engine.lock().await.focused_element(id);
    opts.format = match params["format"].as_str().unwrap_or("png") {
        "jpeg" | "jpg" => crate::render::ScreenshotFormat::Jpeg,
        _ => crate::render::ScreenshotFormat::Png,
    };
    opts.quality = params["quality"].as_u64().map(|q| q.min(100) as u8);
    let (sx, sy) = {
        let st = session.page_state(id);
        (st.scroll_x, st.scroll_y)
    };
    if let Some(c) = params.get("clip").filter(|c| c.is_object()) {
        let f = |k: &str| {
            c[k].as_f64()
                .ok_or_else(|| (-32602, format!("clip.{k} is required")))
        };
        opts.clip = Some(crate::render::Clip {
            x: f("x")?,
            y: f("y")?,
            width: f("width")?,
            height: f("height")?,
        });
        opts.scale = c["scale"].as_f64().unwrap_or(1.0) as f32;
    } else if params["captureBeyondViewport"].as_bool().unwrap_or(false) {
        opts.full_page = true;
    } else {
        // the visible viewport at the current scroll offset
        opts.clip = Some(crate::render::Clip {
            x: sx as f64,
            y: sy as f64,
            width: f64::from(opts.viewport_w),
            height: f64::from(opts.viewport_h),
        });
    }
    let (vw, vh) = viewport_size(session, id);
    let media = session.page_state(id).emu.media_features(vw, vh);
    let mut engine = session.engine.lock().await;
    // Prefetch the subresources the painter will ask for (images from `<img>` and CSS
    // `url()`), so a screenshot is styled *and* illustrated. A failed fetch is a missing
    // image, not a failed capture.
    let images = engine.paint_images(id);
    let shot = engine
        .with_document(id, |doc| {
            let doc = with_media_applied(doc, &media);
            crate::render::render_page_with_images(&doc, None, &images, &opts)
        })
        .ok_or((-32000, "no document".to_string()))?
        .map_err(|e| render_error(&e))?;
    Ok(json!({ "data": crate::render::base64_encode(&shot.bytes) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_blocks_are_resolved_against_the_emulated_medium() {
        let css = "p{color:red} @media (prefers-color-scheme: dark){ p{color:white} @media (min-width: 500px){ p{x:y} } } @media print { p{display:none} } a{b:c}";
        let dark = MediaFeatures {
            color_scheme: ColorScheme::Dark,
            width: 800,
            ..Default::default()
        };
        let out = flatten_media(css, &dark);
        assert!(out.contains("color:white") && out.contains("x:y"), "{out}");
        assert!(
            !out.contains("display:none") && !out.contains("@media"),
            "{out}"
        );
        assert!(out.contains("p{color:red}") && out.contains("a{b:c}"));
        let light_print = MediaFeatures {
            print: true,
            width: 300,
            ..Default::default()
        };
        let out = flatten_media(css, &light_print);
        assert!(
            out.contains("display:none") && !out.contains("color:white") && !out.contains("x:y"),
            "{out}"
        );
    }
}
