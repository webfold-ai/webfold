#!/usr/bin/env python3
"""Generate the Lighthouse benchmark fixtures (deterministic, standard library only).

  python3 gen_fixtures.py [--out fixtures]

One control site plus one site per planted condition. Every site is a single page (plus the assets it
needs). Each condition site plants exactly ONE known problem; the control plants none. The planted
problem maps to the Lighthouse 13.6.0 audit that should fail (`expected_audit`) and to the category it
belongs to. `ground_truth.json` records both. Nothing is random except through seeded generators, and
no timestamps are written, so two runs produce byte-identical output.
"""
from __future__ import annotations

import argparse
import json
import random
import shutil
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEFAULT_OUT = HERE / "fixtures"

VIEWPORT = '<meta name="viewport" content="width=device-width, initial-scale=1">'
ICON = '<link rel="icon" href="data:,">'
PROSE = ("This fixture page is part of a controlled benchmark. It contains a short paragraph of ordinary "
         "text so that the layout has real content to measure, and nothing else that could change the "
         "result of a single audit.")


# ----- binary assets -----------------------------------------------------------------------------
def png_gray(width: int, height: int, pixels: bytes) -> bytes:
    """An 8-bit grayscale PNG. `pixels` must hold width*height bytes."""
    if len(pixels) != width * height:
        raise ValueError("pixel buffer has the wrong size")
    raw = b"".join(b"\x00" + pixels[y * width:(y + 1) * width] for y in range(height))

    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 9))
            + chunk(b"IEND", b""))


def square_png() -> bytes:
    """A 200 x 200 image with a smooth pattern (small, cheap to decode)."""
    size = 200
    pixels = bytes(((x * y) // 200) & 0xFF for y in range(size) for x in range(size))
    return png_gray(size, size, pixels)


def hero_png() -> bytes:
    """A 700 x 600 noise image, about 420 KB, uncompressed-looking and far from optimised."""
    width, height = 700, 600
    rng = random.Random(20260301)
    return png_gray(width, height, rng.randbytes(width * height))


def large_css(limit: int = 300_000) -> str:
    """About `limit` bytes (300 KB by default) of rules, none of which the page uses."""
    out: list[str] = ["/* large render-blocking stylesheet (benchmark fixture) */"]
    size = 0
    i = 0
    while size < limit:
        rule = (f".block-{i} .item-{i % 97} > span.label-{i % 31}:hover {{ margin: {i % 9}px {i % 7}px; "
                f"padding: {i % 5}px; color: #{(i * 2654435761) & 0xFFFFFF:06x}; "
                f"border-radius: {i % 4}px; }}\n")
        out.append(rule)
        size += len(rule)
        i += 1
    return "".join(out)


def unminified_js() -> str:
    """About 60 KB of readable, commented JavaScript."""
    out: list[str] = ["// Unminified utility module (benchmark fixture).\n"]
    size = 0
    i = 0
    while size < 60_000:
        block = (f"// Helper {i}: sums the first {i % 50 + 1} items of an array and returns the total.\n"
                 f"function sumFirst{i}(items) {{\n"
                 f"    let total = 0;\n"
                 f"    for (let index = 0; index < items.length && index < {i % 50 + 1}; index += 1) {{\n"
                 f"        total += items[index];\n"
                 f"    }}\n"
                 f"    return total;\n"
                 f"}}\n\n")
        out.append(block)
        size += len(block)
        i += 1
    out.append("window.__unminifiedLoaded = true;\n")
    return "".join(out)


# ----- heavier fixtures: helpers (added for the wide run; the old helpers above are unchanged) -----
FONT_A_SRC = Path("/usr/share/fonts/truetype/crosextra/Carlito-Regular.ttf")
FONT_B_SRC = Path("/usr/share/fonts/truetype/crosextra/Caladea-Regular.ttf")


def system_font(path: Path) -> bytes:
    """Bytes of a system TrueType font (copied as-is; no font is generated or subset)."""
    try:
        return path.read_bytes()
    except OSError as exc:
        raise FileNotFoundError(f"font not found for the heavy fixtures: {path}") from exc


def gray_png(width: int, height: int, seed: int = 0, noise: bool = False) -> bytes:
    """A grayscale PNG. Smooth bands by default (compress well); seeded noise when `noise` is true."""
    if noise:
        rng = random.Random(seed)
        pixels = rng.randbytes(width * height)
    else:
        row = bytes((x * 7 + seed) & 0xFF for x in range(256)) * (width // 256 + 2)
        pixels = b"".join(row[(y * 3) % 256:(y * 3) % 256 + width] for y in range(height))
    return png_gray(width, height, pixels)


def big_js(limit: int = 1_000_000, used: int = 0) -> str:
    """About `limit` bytes of compact, mostly unused functions. Only function `used` is called on load."""
    out: list[str] = []
    size = 0
    i = 0
    while size < limit:
        line = (f"function f{i}(a,b){{var c=a*{i % 97}+b,d=0;while(d<{i % 11 + 1}){{c=(c*31+d)%{100003 + i};d++}}"
                f"return c}}\n")
        out.append(line)
        size += len(line)
        i += 1
    out.append(f"window.__bigLoaded=f{used}(1,2);\n")
    return "".join(out)


def prose_html(limit: int) -> str:
    """Paragraphs of ordinary text until the markup reaches about `limit` bytes."""
    out: list[str] = []
    size = 0
    i = 0
    while size < limit:
        p = f"<p>Paragraph {i}. {PROSE}</p>\n"
        out.append(p)
        size += len(p)
        i += 1
    return "".join(out)


def dom_markup(chains: int = 94, wrappers: int = 31) -> str:
    """chains x (wrappers divs + 1 span) elements; the span sits at depth wrappers + 4 (html, body, main)."""
    parts: list[str] = []
    for c in range(chains):
        opened = "".join(f'<div class="n{c % 7}">' for _ in range(wrappers))
        parts.append(opened + f"<span>Item {c}</span>" + "</div>" * wrappers + "\n")
    return "".join(parts)


def bare_html(title: str, head: str, body: str, lang: str = "en") -> str:
    """A complete page with the same metadata as `page()`, for layouts `page()` cannot express."""
    return ("<!DOCTYPE html>\n"
            f'<html lang="{lang}">\n<head>\n<meta charset="utf-8">\n<title>{title}</title>\n'
            '<meta name="description" content="A benchmark fixture page.">\n' + VIEWPORT + "\n" + ICON + "\n"
            + head + "</head>\n<body>\n" + body + "</body>\n</html>\n")


# ----- page template -----------------------------------------------------------------------------
def page(*, title: str | None = "Benchmark fixture page", lang: bool = True, doctype: bool = True,
         charset: bool = True, description: str | None = "A benchmark fixture page.",
         viewport: str | None = VIEWPORT, head: str = "", body: str = "", h1: str = "Field notes",
         second_heading: str = "<h2>Details</h2>") -> str:
    parts: list[str] = []
    if doctype:
        parts.append("<!DOCTYPE html>\n")
    parts.append("<html lang=\"en\">\n" if lang else "<html>\n")
    parts.append("<head>\n")
    if charset:
        parts.append('<meta charset="utf-8">\n')
    if title is not None:
        parts.append(f"<title>{title}</title>\n")
    if description is not None:
        parts.append(f'<meta name="description" content="{description}">\n')
    if viewport:
        parts.append(viewport + "\n")
    parts.append(ICON + "\n")
    parts.append(head)
    parts.append("</head>\n<body>\n")
    parts.append(f"<main>\n<h1>{h1}</h1>\n<p>{PROSE}</p>\n{second_heading}\n<p>{PROSE}</p>\n{body}</main>\n")
    parts.append("</body>\n</html>\n")
    return "".join(parts)


# ----- fixture catalogue -------------------------------------------------------------------------
# Each entry: id, category (the planted condition's category), expected_audit (Lighthouse 13.6.0 id, or
# None when no 13.6.0 audit covers the condition), start_path, files (name -> content), routes, note.
def catalogue() -> list[dict]:
    sites: list[dict] = []

    def add(site_id: str, category: str | None, expected: str | None, condition: str,
            files: dict, start: str = "/", routes: dict | None = None, note: str = "",
            group: str = "basic", expected_audits: list | None = None, negative: bool = False) -> None:
        # `expected_audit` is the primary audit (used for recall). `expected_audits` lists every audit the
        # planted condition should fail (the primary first). A negative site plants a condition that a
        # correct tool should NOT flag: it has no expected audit and its category is still set.
        if expected_audits is None:
            expected_audits = [expected] if expected else []
        sites.append({"id": site_id, "category": category, "expected_audit": expected,
                      "expected_audits": expected_audits, "group": group, "negative": negative,
                      "condition": condition, "start_path": start, "files": files,
                      "routes": routes or {}, "note": note})

    # Control: nothing planted. Has a correctly sized image with alt text, and clean markup.
    add("control", None, None, "no condition planted (control)", {
        "index.html": page(body='<p><img src="/square.png" width="200" height="200" alt="A square sample"></p>'
                                '<p><a href="#top">Back to top</a></p>\n',
                           second_heading="<h2>Details</h2>"),
         "square.png": square_png()})

    # ----- performance -----
    add("perf-render-blocking-css", "performance", "render-blocking-insight",
        "a 300 KB stylesheet in the head with no media attribute",
        {"index.html": page(head='<link rel="stylesheet" href="/large.css">\n'),
         "large.css": large_css()})
    add("perf-parser-blocking-scripts", "performance", "render-blocking-insight",
        "three parser-blocking scripts in the head",
        {"index.html": page(head='<script src="/p1.js"></script>\n<script src="/p2.js"></script>\n'
                                 '<script src="/p3.js"></script>\n'),
         "p1.js": "window.__p1 = true;\n", "p2.js": "window.__p2 = true;\n", "p3.js": "window.__p3 = true;\n"})
    add("perf-large-png-lcp", "performance", "image-delivery-insight",
        "a 420 KB unoptimised PNG as the largest element",
        {"index.html": page(body='<p><img src="/hero.png" width="700" height="600" alt="Large hero picture"></p>\n'),
         "hero.png": hero_png()})
    add("perf-unsized-image", "performance", "unsized-images",
        "an image without width and height",
        {"index.html": page(body='<p><img src="/square.png" alt="A square sample"></p>\n'),
         "square.png": square_png()})
    add("perf-long-task", "performance", "total-blocking-time",
        "a busy loop of about 300 ms on the main thread",
        {"index.html": page(body='<script>function busy(ms){var end=performance.now()+ms;'
                                 'while(performance.now()<end){}}'
                                 'window.addEventListener("load",function(){setTimeout(function(){busy(300);},0);});'
                                 '</script>\n')})
    add("perf-unminified-js", "performance", "unminified-javascript",
        "an unminified 60 KB script",
        {"index.html": page(body='<script src="/app.js" defer></script>\n'),
         "app.js": unminified_js()})
    add("perf-redirect", "performance", "redirects",
        "a redirect (301) before the page",
        {"index.html": page()}, start="/start",
        routes={"/start": {"status": 301, "location": "__BASE__/"}})

    # ----- accessibility -----
    add("a11y-image-alt", "accessibility", "image-alt",
        "an image with no alt attribute",
        {"index.html": page(body='<p><img src="/square.png" width="200" height="200"></p>\n'),
         "square.png": square_png()})
    add("a11y-button-name", "accessibility", "button-name",
        "a button with no accessible name",
        {"index.html": page(body='<p><button type="button"></button></p>\n')})
    add("a11y-low-contrast", "accessibility", "color-contrast",
        "text with a contrast ratio of about 1.6 to 1",
        {"index.html": page(head="<style>.faint{color:#c8c8c8;background:#ffffff;}</style>\n",
                            body='<p class="faint">Faint text that is hard to read.</p>\n')})
    add("a11y-missing-lang", "accessibility", "html-has-lang",
        "no lang attribute on the html element",
        {"index.html": page(lang=False)})
    add("a11y-form-label", "accessibility", "label",
        "a text input with no label",
        {"index.html": page(body='<form><p><input type="text" name="email"></p></form>\n')})
    add("a11y-invalid-role", "accessibility", "aria-roles",
        "an invalid ARIA role",
        {"index.html": page(body='<div role="banana">Content in an invalid role.</div>\n')})
    add("a11y-duplicate-aria-id", "accessibility", "duplicate-id-aria",
        "a duplicate id referenced by aria-labelledby",
        {"index.html": page(body='<p><span id="name">First</span><span id="name">Second</span></p>\n'
                                 '<p><label>Name <input type="text" aria-labelledby="name"></label></p>\n')})
    add("a11y-skipped-heading", "accessibility", "heading-order",
        "a heading level skipped (h1 then h3)",
        {"index.html": page(second_heading="<h3>Skipped level</h3>")})
    add("a11y-link-name", "accessibility", "link-name",
        "a link with no text",
        {"index.html": page(body='<p><a href="#top"></a></p>\n')})
    add("a11y-user-scalable", "accessibility", "meta-viewport",
        "a viewport that disables zoom (user-scalable=no)",
        {"index.html": page(viewport='<meta name="viewport" content="width=device-width, initial-scale=1, '
                                     'user-scalable=no">')})

    # ----- best practices -----
    add("bp-console-error", "best-practices", "errors-in-console",
        "a console error logged on load",
        {"index.html": page(body='<script>console.error("benchmark planted console error");</script>\n')})
    add("bp-deprecated-api", "best-practices", "deprecations",
        "a call to a deprecated browser API on load",
        {"index.html": page(body='<script>try{document.domain = document.domain;}catch(e){}</script>\n')})
    add("bp-missing-doctype", "best-practices", "doctype",
        "no doctype declaration",
        {"index.html": page(doctype=False)})
    add("bp-no-charset", "best-practices", "charset",
        "no charset declared in the page or its headers",
        {"index.htm": page(charset=False)}, start="/index.htm")
    add("bp-image-aspect-ratio", "best-practices", "image-aspect-ratio",
        "an image displayed at a different aspect ratio (300 x 100 for a 200 x 200 image)",
        {"index.html": page(body='<p><img src="/square.png" width="300" height="100" alt="A square sample"></p>\n'),
         "square.png": square_png()})
    add("bp-geolocation-on-load", "best-practices", "geolocation-on-start",
        "a geolocation request made on page load",
        {"index.html": page(body='<script>navigator.geolocation.getCurrentPosition(function(){},function(){});'
                                 '</script>\n')})

    # ----- SEO -----
    add("seo-missing-title", "seo", "document-title",
        "no title element",
        {"index.html": page(title=None)})
    add("seo-missing-meta-description", "seo", "meta-description",
        "no meta description",
        {"index.html": page(description=None)})
    add("seo-noindex", "seo", "is-crawlable",
        "a robots meta tag with noindex",
        {"index.html": page(head='<meta name="robots" content="noindex">\n')})
    add("seo-link-without-href", "seo", "crawlable-anchors",
        "an anchor with no href",
        {"index.html": page(body='<p><a>Read more about this</a></p>\n')})
    add("seo-invalid-hreflang", "seo", "hreflang",
        "an hreflang value that is not a language code",
        {"index.html": page(head='<link rel="alternate" hreflang="not_a_language" href="/">\n')})
    add("seo-small-font", "seo", None,
        "text at 6 px (no Lighthouse 13.6.0 audit covers legibility; see the note)",
        {"index.html": page(body='<p style="font-size:6px">Tiny print that cannot be read.</p>\n')},
        note="Lighthouse 13.6.0 has no font-size audit, so this condition is recorded but not scored.")

    add_heavy(add)
    return sites


def _css_font_face(swap: bool) -> str:
    disp = "font-display:swap;" if swap else ""
    return ('@font-face{font-family:"Bench A";src:url("/font-a.ttf") format("truetype");' + disp + "}\n"
            '@font-face{font-family:"Bench B";src:url("/font-b.ttf") format("truetype");' + disp + "}\n"
            'body{font-family:"Bench A",sans-serif}\np.b{font-family:"Bench B",serif}\n')


def _padding_css(size: int) -> str:
    """A stylesheet of about `size` bytes with no comments and no rules that could be unused."""
    return "body{margin:8px}\nbody::after{content:\"" + ("x" * size) + "\"}\n"


def _padding_js(size: int) -> str:
    """A small used script padded with one long string literal (no unused code, no whitespace)."""
    return "window.__app=true;\nvar pad=\"" + ("y" * size) + "\";\n"


def _json(obj) -> str:
    return json.dumps(obj, indent=2, sort_keys=True) + "\n"


def add_heavy(add) -> None:
    """The heavier pages (group "heavy") and the optimised page (group "optimised").

    Each page is its own fixture site. `expected_audits` lists the audits the planted condition should
    fail; `expected_audit` is the primary one. Negative pages (`negative=True`) plant nothing a tool should
    flag. Delays are in milliseconds and go in `_delays.json`, read by the benchmark's server.
    """
    H = "heavy"
    # Second origin: third-party-like resources on a second loopback port (placeholder __ORIGIN2__).
    add("heavy-second-origin", "performance", "third-parties-insight",
        "scripts, a stylesheet, an image and a fetch from a second origin, with no preconnect",
        {"index.html": page(head='<link rel="stylesheet" href="__ORIGIN2__/style.css">\n',
                            body='<script src="__ORIGIN2__/lib.js"></script>\n'
                                 '<img src="__ORIGIN2__/hero.png" width="400" height="300" alt="Third-party hero">\n'
                                 '<script>fetch("__ORIGIN2__/data.json").then(function(r){return r.json()});</script>\n'),
         "third-party/style.css": large_css(30_000),
         "third-party/lib.js": big_js(60_000),
         "third-party/hero.png": gray_png(400, 300, seed=3),
         "third-party/data.json": '{"items":[1,2,3]}\n',
         "third-party/_headers.json": _json({"default": {"Access-Control-Allow-Origin": "*"}})},
        group=H, expected_audits=["third-parties-insight", "network-dependency-tree-insight"])

    # Fonts: two TrueType faces, without and with font-display: swap.
    add("heavy-font-no-swap", "performance", "font-display-insight",
        "two web fonts without font-display",
        {"index.html": page(head=f"<style>{_css_font_face(False)}</style>\n"),
         "font-a.ttf": system_font(FONT_A_SRC), "font-b.ttf": system_font(FONT_B_SRC)},
        group=H, note="Font files are copies of system TrueType fonts (Carlito and Caladea, OFL).")
    add("heavy-font-swap", "performance", None,
        "two web fonts with font-display: swap (negative: should not fail font-display)",
        {"index.html": page(head=f"<style>{_css_font_face(True)}</style>\n"),
         "font-a.ttf": system_font(FONT_A_SRC), "font-b.ttf": system_font(FONT_B_SRC)},
        group=H, negative=True, note="Negative: the same faces with font-display: swap.")

    # Large script: about 1 MB, one function used.
    add("heavy-large-script", "performance", "unused-javascript",
        "a 1 MB script in which almost every function is unused",
        {"index.html": page(body='<script src="/bundle.js"></script>\n'),
         "bundle.js": big_js(1_000_000)},
        group=H)

    # Main-thread tasks of 400 ms and 1200 ms after load.
    for ms in (400, 1200):
        add(f"heavy-long-task-{ms}", "performance", "total-blocking-time",
            f"a synchronous main-thread task of {ms} ms after load",
            {"index.html": page(body='<script>function busy(ms){var end=performance.now()+ms;'
                                     'while(performance.now()<end){}}'
                                     'window.addEventListener("load",function(){setTimeout(function(){'
                                     f'busy({ms});}},0);}});</script>\n')},
            group=H)

    # Many images: 40 files, some far larger than displayed, some below the fold without lazy loading,
    # some without dimensions.
    files: dict = {}
    body_imgs: list[str] = []
    for i in range(40):
        kind = i % 4
        w, h, dw, dh = {0: (960, 720, 240, 180), 1: (300, 200, 300, 200),
                        2: (640, 480, 160, 120), 3: (200, 150, 200, 150)}[kind]
        files[f"img-{i:02d}.png"] = gray_png(w, h, seed=i)
        nodims = i % 8 == 3
        lazy = i >= 8 and i % 3 == 0
        attrs = f'src="/img-{i:02d}.png" alt="Picture {i}"'
        attrs += ' class="thumb"' if nodims else f' width="{dw}" height="{dh}"'
        attrs += ' loading="lazy"' if lazy else ""
        body_imgs.append(f"<p><img {attrs}></p>\n")
    files["index.html"] = page(head="<style>.thumb{width:200px;height:auto}</style>\n",
                               body="".join(body_imgs))
    add("heavy-many-images", "performance", "image-size-responsive",
        "40 images: oversized for their display size, some below the fold without lazy loading, some without "
        "dimensions",
        files, group=H, expected_audits=["image-size-responsive", "image-delivery-insight", "unsized-images"])

    # Deep and large DOM: about 3000 elements, the innermost at depth 35.
    add("heavy-dom", "performance", "dom-size-insight",
        "about 3000 elements with the deepest at depth 35",
        {"index.html": page(body=dom_markup())}, group=H)

    # Request chain: CSS imports CSS that loads a font; a script injects a script that fetches JSON.
    add("heavy-request-chain", "performance", "network-dependency-tree-insight",
        "CSS that imports CSS that loads a font, and a script that injects a script that fetches JSON",
        {"index.html": page(head='<link rel="stylesheet" href="/chain-a.css">\n<script src="/loader.js"></script>\n'),
         "chain-a.css": '@import url("/chain-b.css");\nbody{margin:8px}\n',
         "chain-b.css": '@font-face{font-family:"Chain";src:url("/font-a.ttf") format("truetype")}\n'
                        'body{font-family:"Chain",sans-serif}\n',
         "font-a.ttf": system_font(FONT_A_SRC),
         "loader.js": "var s=document.createElement('script');s.src='/inner.js';document.head.appendChild(s);\n",
         "inner.js": "fetch('/data.json').then(function(r){return r.json()}).then(function(d){window.__data=d});\n",
         "data.json": '{"ok":true,"items":[1,2,3]}\n'},
        group=H)

    # Slow server: document after 800 ms; stylesheet after 600 ms; three redirect hops of 150 ms each.
    add("heavy-slow-document", "performance", "document-latency-insight",
        "the main document answered after 800 ms",
        {"index.html": page(), "_delays.json": _json({"/": 800})},
        group=H, expected_audits=["document-latency-insight", "server-response-time"])
    add("heavy-slow-stylesheet", "performance", "render-blocking-insight",
        "a render-blocking stylesheet answered after 600 ms",
        {"index.html": page(head='<link rel="stylesheet" href="/slow.css">\n'),
         "slow.css": _padding_css(2_000), "_delays.json": _json({"/slow.css": 600})},
        group=H)
    add("heavy-redirect-chain", "performance", "redirects",
        "a three-hop redirect chain, 150 ms per hop",
        {"index.html": page(),
         "_delays.json": _json({"/hop1": 150, "/hop2": 150, "/hop3": 150})},
        start="/hop1",
        routes={"/hop1": {"status": 301, "location": "__BASE__/hop2"},
                "/hop2": {"status": 301, "location": "__BASE__/hop3"},
                "/hop3": {"status": 301, "location": "__BASE__/"}},
        group=H)

    # Uncompressed large text: a 300 KB document and a 200 KB stylesheet, served without content-encoding.
    add("heavy-uncompressed-text", "performance", "document-latency-insight",
        "a 300 KB HTML document and a 200 KB stylesheet, served uncompressed",
        {"index.html": page(head='<link rel="stylesheet" href="/styles.css">\n', body=prose_html(300_000)),
         "styles.css": large_css(200_000),
         "_options.json": _json({"gzip": False})},
        group=H, note="The server's gzip is switched off for this site only (_options.json).")

    # Cache headers: the same assets with and without a long max-age.
    cache_files = {
        "index.html": page(head='<link rel="stylesheet" href="/app.css">\n<script src="/app.js" defer></script>\n',
                           body='<p><img src="/cache.png" width="300" height="200" alt="Cached picture"></p>\n'),
        "app.css": _padding_css(40_000),
        "app.js": _padding_js(60_000),
        "cache.png": gray_png(300, 200, seed=5, noise=True),
    }
    add("heavy-cache-none", "performance", "cache-insight",
        "static assets with no Cache-Control header", dict(cache_files), group=H)
    long_headers = {"/app.css": {"Cache-Control": "public, max-age=31536000"},
                    "/app.js": {"Cache-Control": "public, max-age=31536000"},
                    "/cache.png": {"Cache-Control": "public, max-age=31536000"}}
    add("heavy-cache-long", "performance", None,
        "the same assets with a one-year max-age (negative: should not fail the cache audit)",
        {**cache_files, "_headers.json": _json(long_headers)}, group=H, negative=True)

    # Layout shift: an unsized image above the text (loaded late) and a banner inserted after 500 ms.
    add("heavy-layout-shift", "performance", "cumulative-layout-shift",
        "an image without dimensions above the text, loaded after 400 ms, and a banner inserted after 500 ms",
        {"index.html": bare_html(
            "Layout shift fixture", "",
            '<main><img src="/late.png" alt="Late picture"><h1>Field notes</h1>'
            f"<p>{PROSE}</p>\n<p>{PROSE}</p>\n</main>\n"
            '<script>setTimeout(function(){var b=document.createElement("div");b.textContent="Banner";'
            'b.style.height="160px";b.style.background="#dde";'
            'document.body.insertBefore(b,document.body.firstChild);},500);</script>\n'),
         "late.png": gray_png(200, 200, seed=2),
         "_delays.json": _json({"/late.png": 400})},
        group=H, expected_audits=["cumulative-layout-shift", "unsized-images"])

    # Heavy everything: several of the above on one page.
    add("heavy-everything", "performance", "render-blocking-insight",
        "slow document, 300 KB render-blocking stylesheet, 1 MB unused script, 1200 ms task, 3000 elements, a "
        "font without swap, unsized images below the fold, no caching",
        {"index.html": page(head='<link rel="stylesheet" href="/large.css">\n'
                                 f'<style>{_css_font_face(False)}</style>\n',
                            body='<script src="/bundle.js"></script>\n'
                                 '<script>function busy(ms){var end=performance.now()+ms;'
                                 'while(performance.now()<end){}}'
                                 'window.addEventListener("load",function(){setTimeout(function(){'
                                 'busy(1200);},0);});</script>\n'
                                 + dom_markup(chains=94)
                                 + "".join('<p><img src="/square.png" alt="Sample"></p>\n' for _ in range(10))),
         "large.css": large_css(),
         "bundle.js": big_js(1_000_000),
         "font-a.ttf": system_font(FONT_A_SRC), "font-b.ttf": system_font(FONT_B_SRC),
         "square.png": square_png(),
         "_delays.json": _json({"/": 800})},
        group=H, expected_audits=["render-blocking-insight", "unused-javascript", "total-blocking-time",
                                  "dom-size-insight", "font-display-insight", "cache-insight",
                                  "image-size-responsive", "unsized-images", "document-latency-insight"])

    # Optimised: fast, cached, sized images, deferred script, a larger page. Negative: nothing should fail.
    opt_headers = {"/app.css": {"Cache-Control": "public, max-age=31536000"},
                   "/app.js": {"Cache-Control": "public, max-age=31536000"},
                   "/hero.png": {"Cache-Control": "public, max-age=31536000"},
                   "/photo.png": {"Cache-Control": "public, max-age=31536000"}}
    add("heavy-optimised", "performance", None,
        "a well-optimised larger page: cached assets, sized images, lazy images below the fold, deferred script "
        "(negative: should pass)",
        {"index.html": page(head='<link rel="stylesheet" href="/app.css">\n<script src="/app.js" defer></script>\n',
                            body='<p><img src="/hero.png" width="200" height="200" alt="Hero sample"></p>\n'
                                 '<p><img src="/photo.png" width="300" height="200" loading="lazy" '
                                 'alt="Photo sample"></p>\n' + prose_html(60_000)),
         "app.css": "body{margin:8px;font-family:sans-serif}\np{line-height:1.5}\n",
         "app.js": "window.__app=true;\n",
         "hero.png": square_png(),
         "photo.png": gray_png(300, 200, seed=9),
         "_headers.json": _json(opt_headers)},
        group="optimised", negative=True)


def generate(out: Path) -> dict:
    """Write every site under `out` and return the ground truth dict (also written to ground_truth.json)."""
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    truth: dict = {"version": 1, "sites": {}}
    for site in catalogue():
        site_dir = out / site["id"]
        site_dir.mkdir()
        for name, content in sorted(site["files"].items()):
            data = content if isinstance(content, bytes) else content.encode("utf-8")
            (site_dir / name).parent.mkdir(parents=True, exist_ok=True)
            (site_dir / name).write_bytes(data)
        if site["routes"]:
            (site_dir / "_routes.json").write_text(json.dumps(site["routes"], indent=2, sort_keys=True) + "\n",
                                                   encoding="utf-8")
        truth["sites"][site["id"]] = {
            "category": site["category"],
            "expected_audit": site["expected_audit"],
            "expected_audits": site.get("expected_audits", []),
            "group": site.get("group", "basic"),
            "negative": bool(site.get("negative", False)),
            "condition": site["condition"],
            "start_path": site["start_path"],
            "note": site["note"],
        }
    (out / "ground_truth.json").write_text(json.dumps(truth, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return truth


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", default=str(DEFAULT_OUT))
    args = ap.parse_args(argv)
    truth = generate(Path(args.out))
    print(f"wrote {len(truth['sites'])} sites to {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
