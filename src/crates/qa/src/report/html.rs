//! Self-contained HTML report: inline CSS and JavaScript, screenshots embedded as data URIs,
//! no external fetches. Each item offers side-by-side, overlay-slider and diff views, its
//! accessibility findings, console/network logs and warnings.
//!
//! The page works without JavaScript (every view is shown); the script only adds the view
//! switcher, the overlay slider and the status filter. The report is itself audited by the
//! repository's accessibility audit in the test suite.

// The markup is assembled from templates whose line endings are part of the output; `write!`
// with an explicit trailing newline keeps each template readable next to its content.
#![allow(clippy::write_with_newline)]

use crate::capture::run::{ItemReport, ItemStatus, RunReport};
use base64::Engine as _;
use std::fmt::Write as _;
use std::path::Path;

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) < 0x20 && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

fn data_uri(out_dir: &Path, rel: &str) -> Option<String> {
    let bytes = std::fs::read(out_dir.join(rel)).ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

fn status_label(s: ItemStatus) -> &'static str {
    match s {
        ItemStatus::Passed => "Passed",
        ItemStatus::Failed => "Failed",
        ItemStatus::New => "New",
        ItemStatus::Accepted => "Accepted",
        ItemStatus::Error => "Error",
    }
}

fn status_key(s: ItemStatus) -> &'static str {
    match s {
        ItemStatus::Passed => "passed",
        ItemStatus::Failed => "failed",
        ItemStatus::New => "new",
        ItemStatus::Accepted => "accepted",
        ItemStatus::Error => "error",
    }
}

/// Text glyph so status never relies on colour alone.
fn status_glyph(s: ItemStatus) -> &'static str {
    match s {
        ItemStatus::Passed | ItemStatus::Accepted => "\u{2713}",
        ItemStatus::Failed | ItemStatus::Error => "\u{2717}",
        ItemStatus::New => "+",
    }
}

fn item_title(i: &ItemReport) -> String {
    format!(
        "{} \u{2014} {} {}\u{d7}{} \u{b7} {} \u{b7} {}",
        i.name, i.viewport.name, i.viewport.width, i.viewport.height, i.theme, i.locale
    )
}

fn fmt_opt(v: Option<f64>, digits: usize) -> String {
    v.map_or_else(|| "\u{2014}".to_string(), |x| format!("{x:.digits$}"))
}

const CSS: &str = r#"
:root{--bg:#ffffff;--fg:#111827;--muted:#374151;--panel:#f3f4f6;--border:#9ca3af;--link:#1d4ed8;
--ok:#14532d;--bad:#7f1d1d;--warn:#78350f;--info:#1e3a8a;--focus:#1d4ed8}
@media (prefers-color-scheme:dark){:root{--bg:#0b1020;--fg:#f9fafb;--muted:#d1d5db;--panel:#1f2937;
--border:#6b7280;--link:#93c5fd;--ok:#bbf7d0;--bad:#fecaca;--warn:#fde68a;--info:#bfdbfe;--focus:#93c5fd}}
*{box-sizing:border-box}
body{margin:0;padding:16px;background:var(--bg);color:var(--fg);
font:16px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif}
main{max-width:1200px;margin:0 auto}
h1{font-size:1.75rem;margin:0 0 .5rem}h2{font-size:1.25rem;margin:0 0 .5rem}h3{font-size:1.05rem;margin:1rem 0 .25rem}
a{color:var(--link)}
:focus-visible{outline:3px solid var(--focus);outline-offset:2px}
table{border-collapse:collapse;width:100%;font-size:.9rem}
th,td{border:1px solid var(--border);padding:.35rem .5rem;text-align:left;vertical-align:top}
th{background:var(--panel)}
.table-wrap{overflow-x:auto}
.meta{color:var(--muted);margin:0 0 1rem}
.summary{display:flex;flex-wrap:wrap;gap:.5rem;margin:1rem 0;padding:0;list-style:none}
.summary li{border:2px solid var(--border);border-radius:6px;padding:.4rem .8rem;background:var(--panel)}
.badge{display:inline-block;border:2px solid currentColor;border-radius:4px;padding:0 .4rem;font-weight:700}
.s-passed,.s-accepted{color:var(--ok)}.s-failed,.s-error{color:var(--bad)}.s-new{color:var(--info)}
.item{border:1px solid var(--border);border-radius:8px;padding:12px;margin:1.5rem 0;background:var(--bg)}
.views{margin:.5rem 0;padding:0;border:0}.views legend{font-weight:700}
.views label{margin-right:1rem}.views input{margin-right:.25rem}
.shots{display:flex;flex-wrap:wrap;gap:12px}
figure{margin:0;flex:1 1 280px;min-width:0}
figcaption{font-size:.9rem;color:var(--muted)}
img.shot{max-width:100%;height:auto;border:1px solid var(--border);background:#fff;display:block}
.overlay{position:relative;display:inline-block;max-width:100%}
.overlay .top{position:absolute;left:0;top:0;width:100%;height:100%;clip-path:inset(0 50% 0 0)}
.overlay .top img{width:100%;height:100%}
.js .panel[hidden]{display:none}
.warn{color:var(--warn)}
.controls{display:flex;flex-wrap:wrap;gap:1rem;align-items:center;margin:1rem 0}
details{margin:.5rem 0}summary{cursor:pointer;font-weight:600}
code{font-family:ui-monospace,Menlo,Consolas,monospace;font-size:.85em;word-break:break-all}
@media (prefers-reduced-motion:no-preference){.item{transition:border-color .2s}}
"#;

const JS: &str = r#"
(function(){
document.documentElement.classList.add('js');
function setView(item,view){
  var panels=item.querySelectorAll('.panel');
  for(var i=0;i<panels.length;i++){panels[i].hidden=(panels[i].getAttribute('data-view')!==view);}
}
var items=document.querySelectorAll('.item');
for(var i=0;i<items.length;i++){
  (function(item){
    var radios=item.querySelectorAll('input[type=radio]');
    for(var r=0;r<radios.length;r++){
      radios[r].addEventListener('change',function(e){if(e.target.checked){setView(item,e.target.value);}});
    }
    var checked=item.querySelector('input[type=radio]:checked');
    setView(item,checked?checked.value:'side');
    var slider=item.querySelector('input[type=range]');
    var top=item.querySelector('.overlay .top');
    if(slider&&top){
      var upd=function(){top.style.clipPath='inset(0 '+(100-slider.value)+'% 0 0)';};
      slider.addEventListener('input',upd);upd();
    }
  })(items[i]);
}
var filter=document.getElementById('status-filter');
if(filter){
  filter.addEventListener('change',function(){
    var v=filter.value;
    for(var i=0;i<items.length;i++){
      items[i].hidden=!(v==='all'||items[i].getAttribute('data-status')===v);
    }
    var rows=document.querySelectorAll('#summary-table tbody tr');
    for(var j=0;j<rows.length;j++){
      rows[j].hidden=!(v==='all'||rows[j].getAttribute('data-status')===v);
    }
  });
}
})();
"#;

fn img_tag(out_dir: &Path, rel: Option<&str>, alt: &str) -> String {
    match rel.and_then(|r| data_uri(out_dir, r)) {
        Some(uri) => format!("<img class=\"shot\" src=\"{uri}\" alt=\"{}\">", escape(alt)),
        None => "<p>Image not available.</p>".to_string(),
    }
}

fn render_item(out_dir: &Path, i: &ItemReport, n: usize) -> String {
    let title = item_title(i);
    let mut h = String::new();
    let _ = write!(
        h,
        "<section class=\"item\" id=\"item-{n}\" data-status=\"{}\" aria-labelledby=\"item-{n}-title\">\n",
        status_key(i.status)
    );
    let _ = write!(
        h,
        "<h2 id=\"item-{n}-title\">{} <span class=\"badge s-{}\">{} {}</span></h2>\n",
        escape(&title),
        status_key(i.status),
        status_glyph(i.status),
        status_label(i.status)
    );
    if !i.url.is_empty() {
        let _ = write!(h, "<p class=\"meta\">URL: <code>{}</code> \u{b7} backend: {} \u{b7} captured in {} ms</p>\n", escape(&i.url), escape(&i.backend), i.capture_ms);
    }
    if let Some(e) = &i.error {
        let _ = write!(
            h,
            "<p class=\"s-failed\"><strong>Error:</strong> {}</p>\n",
            escape(e)
        );
    }
    for w in &i.warnings {
        let _ = write!(
            h,
            "<p class=\"warn\"><strong>Warning:</strong> {}</p>\n",
            escape(w)
        );
    }

    // Views.
    let has_base = i.files.baseline.is_some();
    let has_diff = i.files.diff.is_some();
    let _ = write!(h, "<fieldset class=\"views\"><legend>View mode</legend>\n");
    let _ = write!(h, "<input type=\"radio\" id=\"view-{n}-side\" name=\"view-{n}\" value=\"side\" checked> <label for=\"view-{n}-side\">Side by side</label>\n");
    if has_base {
        let _ = write!(h, "<input type=\"radio\" id=\"view-{n}-overlay\" name=\"view-{n}\" value=\"overlay\"> <label for=\"view-{n}-overlay\">Overlay slider</label>\n");
    }
    if has_diff {
        let _ = write!(
            h,
            "<input type=\"radio\" id=\"view-{n}-diff\" name=\"view-{n}\" value=\"diff\"> <label for=\"view-{n}-diff\">Diff</label>\n"
        );
    }
    h.push_str("</fieldset>\n");

    let cur = i.files.current.as_deref();
    let base = i.files.baseline.as_deref();
    let _ = write!(h, "<div class=\"panel shots\" data-view=\"side\">\n");
    if has_base {
        let _ = write!(
            h,
            "<figure><figcaption>Baseline{}</figcaption>{}</figure>\n",
            i.baseline_branch
                .as_deref()
                .map(|b| format!(" (branch {})", escape(b)))
                .unwrap_or_default(),
            img_tag(out_dir, base, &format!("Baseline screenshot of {title}"))
        );
    }
    let _ = write!(
        h,
        "<figure><figcaption>Current</figcaption>{}</figure>\n",
        img_tag(out_dir, cur, &format!("Current screenshot of {title}"))
    );
    h.push_str("</div>\n");

    if has_base {
        let _ = write!(h, "<div class=\"panel\" data-view=\"overlay\"><div class=\"overlay\">{}<div class=\"top\">{}</div></div>\n",
            img_tag(out_dir, cur, &format!("Current screenshot of {title}, overlay base")),
            img_tag(out_dir, base, &format!("Baseline screenshot of {title}, overlay top")));
        let _ = write!(h, "<p><label for=\"slider-{n}\">Reveal baseline (left) over current (right)</label> <input id=\"slider-{n}\" type=\"range\" min=\"0\" max=\"100\" value=\"50\"></p></div>\n");
    }
    if has_diff {
        let _ = write!(h, "<div class=\"panel\" data-view=\"diff\"><figure><figcaption>Differences highlighted</figcaption>{}</figure></div>\n",
            img_tag(out_dir, i.files.diff.as_deref(), &format!("Diff of {title}")));
    }

    // Metrics and regions.
    if let Some(d) = &i.diff {
        let _ = write!(h, "<h3>Comparison</h3>\n<p>{} of {} pixels differ ({:.4}%); {} ignored, {} anti-aliasing pixels discounted; baseline {}\u{d7}{}, current {}\u{d7}{}.</p>\n",
            d.diff_pixels, d.total_pixels, d.diff_percentage, d.ignored_pixels, d.antialiasing_pixels_ignored,
            d.baseline_size.0, d.baseline_size.1, d.current_size.0, d.current_size.1);
        if !d.regions.is_empty() {
            h.push_str("<div class=\"table-wrap\"><table><caption>Changed regions</caption><thead><tr><th scope=\"col\">#</th><th scope=\"col\">x</th><th scope=\"col\">y</th><th scope=\"col\">Width</th><th scope=\"col\">Height</th><th scope=\"col\">Pixels</th><th scope=\"col\">SSIM</th></tr></thead><tbody>\n");
            for (k, r) in d.regions.iter().enumerate() {
                let _ = write!(h, "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                    k + 1, r.x, r.y, r.w, r.h, r.pixels, fmt_opt(r.ssim, 4));
            }
            h.push_str("</tbody></table></div>\n");
        }
    }

    // Steps.
    if i.steps.len() > 1 {
        h.push_str("<h3>Steps</h3>\n<ol>\n");
        for s in &i.steps {
            let _ = write!(h, "<li>{}</li>\n", escape(&s.name));
        }
        h.push_str("</ol>\n");
    }

    // Accessibility findings.
    if let Some(a) = &i.a11y {
        let _ = write!(h, "<h3>Accessibility audit</h3>\n<p>{} of {} checks passed (score {:.1}%), {} finding(s).</p>\n",
            a.passed_checks, a.total_checks, a.score, a.violations.len());
        if !a.violations.is_empty() {
            h.push_str("<div class=\"table-wrap\"><table><caption>Accessibility findings</caption><thead><tr><th scope=\"col\">Rule</th><th scope=\"col\">Severity</th><th scope=\"col\">Description</th></tr></thead><tbody>\n");
            for v in &a.violations {
                let _ = write!(
                    h,
                    "<tr><td>{}</td><td>{:?}</td><td>{}</td></tr>\n",
                    escape(&v.rule),
                    v.severity,
                    escape(&v.description)
                );
            }
            h.push_str("</tbody></table></div>\n");
        }
    }

    // Logs.
    if !i.console.is_empty() {
        let _ = write!(
            h,
            "<details><summary>Console ({})</summary><ul>\n",
            i.console.len()
        );
        for c in &i.console {
            let _ = write!(
                h,
                "<li><strong>{}</strong>: {}</li>\n",
                escape(&c.level),
                escape(&c.text)
            );
        }
        h.push_str("</ul></details>\n");
    }
    if !i.network.is_empty() {
        let _ = write!(h, "<details><summary>Network ({})</summary><div class=\"table-wrap\"><table><caption>Network requests</caption><thead><tr><th scope=\"col\">Method</th><th scope=\"col\">URL</th><th scope=\"col\">Status</th><th scope=\"col\">Type</th></tr></thead><tbody>\n", i.network.len());
        for n in &i.network {
            let status = if n.failed {
                format!(
                    "failed: {}",
                    escape(n.error.as_deref().unwrap_or("unknown"))
                )
            } else {
                n.status
                    .map_or_else(|| "\u{2014}".into(), |s| s.to_string())
            };
            let _ = write!(
                h,
                "<tr><td>{}</td><td><code>{}</code></td><td>{}</td><td>{}</td></tr>\n",
                escape(&n.method),
                escape(&n.url),
                status,
                escape(n.mime_type.as_deref().unwrap_or("\u{2014}"))
            );
        }
        h.push_str("</tbody></table></div></details>\n");
    }
    h.push_str("</section>\n");
    h
}

/// Renders the whole report. `out_dir` is where the screenshots referenced by the items live.
pub fn render(report: &RunReport, out_dir: &Path) -> String {
    let mut h = String::new();
    h.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    h.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    h.push_str("<title>Visual regression report</title>\n");
    let _ = write!(h, "<style>{CSS}</style>\n</head>\n<body>\n<main>\n");
    h.push_str("<h1>Visual regression report</h1>\n");
    let _ = write!(h, "<p class=\"meta\">Branch <code>{}</code> \u{b7} backend {} \u{b7} started {} \u{b7} {} ms</p>\n",
        escape(&report.branch), escape(&report.backend), report.started_at.to_rfc3339(), report.duration_ms);

    let s = &report.summary;
    let verdict = if report.has_regressions() {
        "Regressions found"
    } else {
        "No regressions"
    };
    let _ = write!(h, "<h2>Summary: {verdict}</h2>\n<ul class=\"summary\">\n");
    for (label, n) in [
        ("Total", s.total),
        ("Passed", s.passed),
        ("Failed", s.failed),
        ("New", s.new),
        ("Accepted", s.accepted),
        ("Errors", s.errors),
    ] {
        let _ = write!(h, "<li>{label}: <strong>{n}</strong></li>\n");
    }
    h.push_str("</ul>\n");

    h.push_str("<div class=\"controls\"><label for=\"status-filter\">Show</label> <select id=\"status-filter\"><option value=\"all\">All results</option><option value=\"failed\">Failed</option><option value=\"error\">Errors</option><option value=\"new\">New</option><option value=\"accepted\">Accepted</option><option value=\"passed\">Passed</option></select></div>\n");

    h.push_str("<div class=\"table-wrap\"><table id=\"summary-table\"><caption>All screenshots</caption><thead><tr><th scope=\"col\">Page</th><th scope=\"col\">Viewport</th><th scope=\"col\">Theme</th><th scope=\"col\">Locale</th><th scope=\"col\">Status</th><th scope=\"col\">Diff %</th><th scope=\"col\">Regions</th><th scope=\"col\">SSIM</th><th scope=\"col\">\u{394}E00 mean / max</th></tr></thead><tbody>\n");
    for (n, i) in report.items.iter().enumerate() {
        let (pct, regions, ssim, de) = match &i.diff {
            Some(d) => (
                format!("{:.4}", d.diff_percentage),
                d.regions.len().to_string(),
                fmt_opt(d.ssim, 4),
                format!(
                    "{} / {}",
                    fmt_opt(d.ciede2000_mean, 2),
                    fmt_opt(d.ciede2000_max, 2)
                ),
            ),
            None => (
                "\u{2014}".into(),
                "\u{2014}".into(),
                "\u{2014}".into(),
                "\u{2014}".into(),
            ),
        };
        let _ = write!(h, "<tr data-status=\"{}\"><th scope=\"row\"><a href=\"#item-{n}\">{}</a></th><td>{} {}\u{d7}{}</td><td>{}</td><td>{}</td><td><span class=\"badge s-{}\">{} {}</span></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            status_key(i.status), escape(&i.name), escape(&i.viewport.name), i.viewport.width, i.viewport.height,
            escape(&i.theme), escape(&i.locale), status_key(i.status), status_glyph(i.status), status_label(i.status),
            pct, regions, ssim, de);
    }
    h.push_str("</tbody></table></div>\n");

    if report.items.is_empty() {
        h.push_str("<p>No screenshots were captured.</p>\n");
    }
    for (n, i) in report.items.iter().enumerate() {
        h.push_str(&render_item(out_dir, i, n));
    }
    let _ = write!(h, "</main>\n<script>{JS}</script>\n</body>\n</html>\n");
    h
}

#[cfg(test)]
mod tests {
    use super::escape;

    #[test]
    fn escape_neutralises_markup_and_controls() {
        assert_eq!(
            escape("<script>\"x\" & 'y'</script>"),
            "&lt;script&gt;&quot;x&quot; &amp; &#39;y&#39;&lt;/script&gt;"
        );
        assert_eq!(escape("a\u{1}b\nc"), "ab\nc");
    }
}
