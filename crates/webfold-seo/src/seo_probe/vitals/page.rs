//! The per-page model: render-blocking set, FCP, LCP, CLS, INP and TBT for one crawled page. The
//! formulas are in the module doc of `crate::seo_probe::vitals`.

use super::blocking::{self, Blocking, HeadScan};
use super::cls;
use super::timing::{duration_of, origin_of, Duration, Source, Timer};
use super::{VitalsFacts, METHOD};
use crate::seo_audit::CrawledPage;
use crate::seo_probe::layoutfacts::LayoutFacts;
use crate::seo_rules::Probes;
use std::collections::BTreeSet;

/// Connection setup charged once per origin other than the page's own, in milliseconds.
const CONNECTION_OVERHEAD_MS: u64 = 50;
/// A task longer than this counts its excess as blocking time.
const LONG_TASK_MS: u64 = 50;

/// What the model reads for one page.
pub(super) struct Inputs<'a> {
    pub page: &'a CrawledPage,
    pub probes: &'a Probes,
    /// Index of `page` in the crawl, which is also its index in every per-page probe list.
    pub index: usize,
    /// Measured TTFB, `Some` only on the start page.
    pub ttfb: Option<u64>,
    /// First-byte time the duration estimates use: the measured start-page TTFB, else the fallback.
    pub ttfb_est: u64,
}

/// Requests spent and notes written while modelling one page.
#[derive(Debug, Default)]
pub(super) struct Scratch {
    /// Timed requests this page has made so far.
    pub budget: usize,
    pub notes: Vec<String>,
}

/// Model one page. A page whose status is not 2xx is not modelled.
pub(super) fn model(inp: &Inputs<'_>, timer: &mut Timer<'_, '_>) -> VitalsFacts {
    let page = inp.page;
    let mut f = VitalsFacts {
        method: METHOD.to_string(),
        ttfb_ms: inp.ttfb,
        ..VitalsFacts::default()
    };
    if !(200..300).contains(&page.status) {
        f.error = Some(format!("page status {} is not modelled", page.status));
        return f;
    }
    let mut s = Scratch::default();
    let layout_raw = inp.probes.layout.get(inp.index);
    let layout = layout_raw.filter(|l| l.error.is_none() && !l.layout_mode.is_empty());
    let render = inp
        .probes
        .render
        .get(inp.index)
        .filter(|r| r.ran && r.error.is_none());
    let head = blocking::scan(&page.html, &page.url);

    let rb = render_blocking(inp, &head.blocking, timer, &mut s);
    f.render_blocking_count = head.blocking.len();
    f.render_blocking_ms = rb;

    let fcp = fcp(inp, rb, &mut s);
    f.fcp_ms = Some(fcp);

    match layout {
        Some(l) => lcp(inp, l, &head, fcp, timer, &mut s, &mut f),
        None => s
            .notes
            .push(format!("{}: lcp not modelled", layout_gap(layout_raw))),
    }

    match layout {
        Some(l) => {
            let c = cls::model(l, &inp.probes.linkscan.images);
            f.cls = Some(c.score as f32);
            f.cls_sources = c.sources;
            s.notes.extend(c.notes);
        }
        None => s
            .notes
            .push(format!("{}: cls not modelled", layout_gap(layout_raw))),
    }
    match render {
        Some(r) => {
            let added = r.rendered_node_count.saturating_sub(r.static_node_count);
            if added > 0 {
                s.notes.push(format!(
                    "{added} nodes inserted by script: their own heights are not modelled; what is inserted after the load finished moves content already on screen and is scored (see cls_sources), what is inserted while the document loads is not a shift"
                ));
            }
        }
        None => s.notes.push(
            "no engine facts (scripts did not run): script-inserted content is not counted in cls"
                .to_string(),
        ),
    }

    match render {
        Some(r) => {
            let slowest = r
                .interactions
                .iter()
                .filter(|i| i.error.is_none())
                .map(|i| i.handler_ms)
                .max();
            if slowest.is_none() {
                s.notes
                    .push("no interaction ran without error: inp_ms is None".to_string());
            }
            f.inp_ms = slowest;
            f.tbt_ms = Some(r.script_ms.saturating_sub(LONG_TASK_MS));
            s.notes
                .push("tbt_ms treats all script time as one task: it is a lower bound".to_string());
        }
        None => s.notes.push(
            "no engine facts (scripts did not run): inp_ms and tbt_ms are not modelled".to_string(),
        ),
    }

    f.notes = s.notes;
    f
}

/// Render-blocking time: the slowest resource plus one connection setup per other origin.
fn render_blocking(
    inp: &Inputs<'_>,
    blocking: &[Blocking],
    timer: &mut Timer<'_, '_>,
    s: &mut Scratch,
) -> u64 {
    if blocking.is_empty() {
        return 0;
    }
    let page_origin = origin_of(&inp.page.url);
    let mut slowest = 0u64;
    let mut origins = BTreeSet::new();
    let mut without_duration = 0usize;
    for b in blocking {
        if let Some(origin) = origin_of(&b.url) {
            if page_origin.as_deref() != Some(origin.as_str()) {
                origins.insert(origin);
            }
        }
        match duration_of(
            timer,
            &mut s.budget,
            &b.url,
            inp.ttfb_est,
            fact_bytes(inp, &b.url),
        ) {
            Ok(d) => {
                slowest = slowest.max(d.ms);
                note_estimate(&d, s);
            }
            Err(e) => {
                without_duration += 1;
                s.notes.push(e);
            }
        }
    }
    if without_duration > 0 {
        s.notes.push(format!(
            "{without_duration} of {} render-blocking resources have no duration: render_blocking_ms covers only the rest",
            blocking.len()
        ));
    }
    slowest + CONNECTION_OVERHEAD_MS * origins.len() as u64
}

/// First Contentful Paint. See the module doc for the two forms.
fn fcp(inp: &Inputs<'_>, render_blocking_ms: u64, s: &mut Scratch) -> u64 {
    let fetch_ms = inp.page.fetch_ms;
    match inp.ttfb {
        Some(ttfb) => {
            if fetch_ms < ttfb {
                s.notes.push(format!(
                    "fetch_ms {fetch_ms} is below ttfb {ttfb}: document transfer counted as 0 ms"
                ));
            }
            let transfer = fetch_ms.saturating_sub(ttfb);
            ttfb + transfer + render_blocking_ms
        }
        None => {
            s.notes.push(
                "ttfb not measured for this page: fcp uses the crawl's fetch_ms, which includes the first byte"
                    .to_string(),
            );
            fetch_ms + render_blocking_ms
        }
    }
}

/// Largest Contentful Paint and the candidate's kind and selector.
fn lcp(
    inp: &Inputs<'_>,
    layout: &LayoutFacts,
    head: &HeadScan,
    fcp: u64,
    timer: &mut Timer<'_, '_>,
    s: &mut Scratch,
    f: &mut VitalsFacts,
) {
    let candidate = match (
        &layout.largest_above_fold_mobile,
        &layout.largest_above_fold_desktop,
    ) {
        (Some(m), _) => m.clone(),
        (None, Some(d)) => {
            s.notes
                .push("no mobile LCP candidate: the desktop candidate is used".to_string());
            d.clone()
        }
        (None, None) => {
            s.notes
                .push("no above-the-fold LCP candidate in the layout".to_string());
            return;
        }
    };
    f.lcp_element = Some(candidate.selector.clone());
    if candidate.kind != "image" {
        f.lcp_kind = Some("text".to_string());
        f.lcp_ms = Some(fcp);
        return;
    }
    f.lcp_kind = Some("image".to_string());
    let Some(src) = candidate.src.clone() else {
        s.notes
            .push("image LCP candidate has no src: lcp_ms is not modelled".to_string());
        return;
    };
    let image = layout
        .images
        .iter()
        .find(|i| i.selector == candidate.selector);
    let lazy = image
        .and_then(|i| i.loading_attr.as_deref())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("lazy"));
    let mut lcp = fcp;
    let d = match duration_of(
        timer,
        &mut s.budget,
        &src,
        inp.ttfb_est,
        fact_bytes(inp, &src),
    ) {
        Ok(d) => d,
        Err(e) => {
            s.notes.push(format!("lcp image: {e}"));
            return;
        }
    };
    note_estimate(&d, s);
    lcp += d.ms;
    if lazy {
        lcp += inp.ttfb_est;
        s.notes.push(format!(
            "lcp image has loading=\"lazy\": one extra request round trip of {} ms is added",
            inp.ttfb_est
        ));
    }
    if image
        .and_then(|i| i.fetchpriority_attr.as_deref())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("high"))
    {
        s.notes
            .push("lcp image has fetchpriority=\"high\": recorded, not subtracted".to_string());
    }
    if head.preloads.iter().any(|p| *p == src) {
        s.notes
            .push("lcp image is preloaded: recorded, not subtracted".to_string());
    }
    f.lcp_ms = Some(lcp);
}

/// The byte count of `url` from the facts, for an estimate: linkscan asset bytes (this page first),
/// layout stylesheet bytes, engine script bytes, or linkscan image bytes. `None` when no fact has it.
fn fact_bytes(inp: &Inputs<'_>, url: &str) -> Option<u64> {
    let assets = &inp.probes.linkscan.assets;
    let ok = |status: u16| (200..300).contains(&status);
    let page_url = inp.page.url.as_str();
    assets
        .iter()
        .find(|a| a.page == page_url && a.url == url && ok(a.status))
        .or_else(|| assets.iter().find(|a| a.url == url && ok(a.status)))
        .map(|a| a.body_bytes)
        .or_else(|| {
            inp.probes
                .layout
                .get(inp.index)
                .and_then(|l| l.stylesheets.iter().find(|s| s.url == url))
                .map(|s| s.bytes as u64)
        })
        .or_else(|| {
            inp.probes
                .render
                .get(inp.index)
                .and_then(|r| {
                    r.external_scripts
                        .iter()
                        .find(|s| s.url == url && ok(s.status))
                })
                .map(|s| s.bytes as u64)
        })
        .or_else(|| {
            inp.probes
                .linkscan
                .images
                .iter()
                .find(|i| i.url == url)
                .map(|i| i.bytes)
        })
}

/// Record an estimated duration as a note; measured durations need no note.
fn note_estimate(d: &Duration, s: &mut Scratch) {
    if let Source::Estimated(why) = &d.source {
        s.notes.push(format!("estimated: {why}"));
    }
}

/// Why the layout facts of a page are absent, for a note.
fn layout_gap(layout: Option<&LayoutFacts>) -> String {
    match layout {
        Some(l) if l.error.is_some() => format!(
            "layout facts missing ({})",
            l.error.as_deref().unwrap_or_default()
        ),
        _ => "no layout facts for this page".to_string(),
    }
}
