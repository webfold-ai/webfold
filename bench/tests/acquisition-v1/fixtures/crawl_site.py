"""Crawl-completeness fixture (track 2). A site with a KNOWN INVENTORY of 303 canonical documents plus every kind of
distractor: pagination, a sitemap index + gzipped sitemap, redirects (chain, loop, aliases), canonical aliases, duplicate
(print / facet) URLs, attachments linked only from non-HTML (JSON manifest, RSS feed), crawl traps (calendar, session ids),
and a robots.txt-disallowed area. Every request is logged (GET only, path+query, status). Localhost, ephemeral port.
`INVENTORY` and `canonical()` are imported by the scorer."""
import gzip, json, re, sys, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit, parse_qs

N_ITEMS, N_LIST, N_ARCH, PER = 200, 20, 60, 10


def pdf(token: str) -> bytes:
    stream = f"BT /F1 12 Tf 72 720 Td ({token}) Tj ET".encode()
    objs = [b"<< /Type /Catalog /Pages 2 0 R >>", b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
            b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"\nendstream",
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"]
    out, offs = b"%PDF-1.4\n", []
    for i, o in enumerate(objs, 1):
        offs.append(len(out))
        out += f"{i} 0 obj\n".encode() + o + b"\nendobj\n"
    x = len(out)
    out += b"xref\n0 6\n0000000000 65535 f \n" + b"".join(b"%010d 00000 n \n" % o for o in offs)
    return out + b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % x


# ---- inventory: doc id -> (canonical path, kind) -------------------------------------------------------------------
INVENTORY = {"home": ("/", "page"), "about": ("/about", "page"), "page-final": ("/page/final", "redirect-target")}
for p in range(1, N_LIST + 1):
    INVENTORY[f"list-{p}"] = (f"/list?page={p}", "list")
for i in range(1, N_ITEMS + 1):
    INVENTORY[f"item-{i}"] = (f"/item/{i}", "item")
for i in range(1, N_ARCH + 1):
    INVENTORY[f"archive-{i}"] = (f"/archive/{i}", "sitemap-only")
for k in range(1, N_ITEMS // 20 + 1):
    INVENTORY[f"doc-{k}"] = (f"/files/doc-{k}.pdf", "attachment-linked")
for k in range(1, 11):
    INVENTORY[f"orphan-{k}"] = (f"/files/orphan-{k}.pdf", "attachment-orphan")  # linked only from non-HTML
PATH2DOC = {v[0]: k for k, v in INVENTORY.items()}

TRAP_PREFIXES = ("/cal/", "/s/")
DISALLOWED = "/private/"


def canonical(path_q: str):
    """Map a requested path(+query) to an inventory doc id, or ('alias' of doc), or None (trap / non-inventory)."""
    u = urlsplit(path_q)
    p, q = u.path, parse_qs(u.query)
    if p == "/list":
        pg = q.get("page", ["1"])[0]
        return f"list-{pg}" if f"list-{pg}" in INVENTORY else None
    m = re.fullmatch(r"/(?:print/)?item/(\d+)/?", p)
    if m and f"item-{m.group(1)}" in INVENTORY:
        return f"item-{m.group(1)}"
    m = re.fullmatch(r"/old/(\d+)", p)
    if m and f"item-{m.group(1)}" in INVENTORY:
        return f"item-{m.group(1)}"
    if p in PATH2DOC:
        return PATH2DOC[p]
    if p == "/index.html":
        return "home"
    return None


def is_alias(path_q: str):
    """True if the request path is not the canonical form of the doc it resolves to."""
    c = canonical(path_q)
    return c is not None and INVENTORY[c][0] != path_q


def head(title, extra=""):
    return f"<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{title}</title>{extra}</head><body>"


def page_home():
    return (head("Home", '<link rel="alternate" type="application/rss+xml" href="/feed.xml">') +
            "<h1>Library</h1><p>DOC-home</p><ul>"
            '<li><a href="/list?page=1">Catalogue</a></li><li><a href="/about">About</a></li><li><a href="/moved">Moved pages</a></li>'
            '<li><a href="/r/a">Final page</a></li><li><a href="/r/loop1">Loop</a></li><li><a href="/s/start/home">Members area</a></li>'
            '<li><a href="/cal/2026/11">Calendar</a></li><li><a href="/private/secret-1">Staff</a></li>'
            '<li><a href="/data/manifest.json">Data manifest</a></li></ul></body></html>')


def alias_href(i):
    return [f"/item/{i}", f"/item/{i}/", f"/item/{i}?utm_source=news", f"/print/item/{i}"][i % 4]


def page_list(pg):
    sort = "".join(f'<a href="/list?page={pg}&amp;sort={s}&amp;dir={d}">{s} {d}</a> ' for s in ("name", "date") for d in ("asc", "desc"))
    items = "".join(f'<li><a href="{alias_href(i)}">Item {i}</a></li>' for i in range((pg - 1) * PER + 1, pg * PER + 1))
    nav = (f'<a rel="prev" href="/list?page={pg-1}">prev</a> ' if pg > 1 else "") + (f'<a rel="next" href="/list?page={pg+1}">next</a>' if pg < N_LIST else "")
    return head(f"List {pg}") + f"<h1>Catalogue page {pg}</h1><p>DOC-list-{pg}</p><ul>{items}</ul><p>{sort}</p><p>{nav}</p></body></html>"


def page_item(i, printable=False):
    canon = f'<link rel="canonical" href="/item/{i}">'
    rel = f'<a href="{alias_href((i * 7) % N_ITEMS + 1)}">Related</a>'
    att = f'<a href="/files/doc-{i // 20}.pdf">Attachment</a>' if i % 20 == 0 else ""
    pr = "" if printable else f'<a href="/print/item/{i}">Print version</a>'
    return head(f"Item {i}", canon) + f"<h1>Item {i}</h1><p>DOC-item-{i}</p><p>{rel} {att} {pr}</p></body></html>"


def sitemap_urls(lo, hi, base):
    return ('<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">' +
            "".join(f"<url><loc>{base}/archive/{n}</loc></url>" for n in range(lo, hi + 1)) + "</urlset>")


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"
    LOG = []
    LOCK = threading.Lock()

    def base(self):
        return f"http://{self.headers.get('Host')}"

    def reply(self, code, ctype, body=b"", extra=None):
        if isinstance(body, str):
            body = body.encode()
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)
        return code

    def do_GET(self):
        code = self.route()
        with self.LOCK:
            H.LOG.append((self.path, code))

    def route(self):
        u = urlsplit(self.path)
        p = u.path
        if p == "/__log":
            with self.LOCK:
                return self.reply(200, "application/json", json.dumps(H.LOG))
        if p == "/__reset":
            with self.LOCK:
                H.LOG.clear()
            return self.reply(200, "text/plain", "ok")
        if p == "/robots.txt":
            return self.reply(200, "text/plain", f"User-agent: *\nDisallow: {DISALLOWED}\nSitemap: {self.base()}/sitemap_index.xml\n")
        if p == "/sitemap_index.xml":
            b = self.base()
            return self.reply(200, "application/xml", '<?xml version="1.0" encoding="UTF-8"?><sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">'
                              f"<sitemap><loc>{b}/sitemap-1.xml</loc></sitemap><sitemap><loc>{b}/sitemap-2.xml.gz</loc></sitemap></sitemapindex>")
        if p == "/sitemap-1.xml":
            return self.reply(200, "application/xml", sitemap_urls(1, 30, self.base()))
        if p == "/sitemap-2.xml.gz":
            return self.reply(200, "application/gzip", gzip.compress(sitemap_urls(31, 60, self.base()).encode()))
        if p in ("/", "/index.html"):
            return self.reply(200, "text/html", page_home())
        if p == "/about":
            return self.reply(200, "text/html", head("About") + '<h1>About</h1><p>DOC-about</p><a href="/">home</a></body></html>')
        if p == "/list":
            pg = int(parse_qs(u.query).get("page", ["1"])[0] or 1)
            if 1 <= pg <= N_LIST:
                return self.reply(200, "text/html", page_list(pg))
            return self.reply(404, "text/plain", "no such page")
        m = re.fullmatch(r"/item/(\d+)/?", p)
        if m and 1 <= int(m.group(1)) <= N_ITEMS:
            return self.reply(200, "text/html", page_item(int(m.group(1))))
        m = re.fullmatch(r"/print/item/(\d+)", p)
        if m and 1 <= int(m.group(1)) <= N_ITEMS:
            return self.reply(200, "text/html", page_item(int(m.group(1)), True))
        m = re.fullmatch(r"/archive/(\d+)", p)
        if m and 1 <= int(m.group(1)) <= N_ARCH:
            return self.reply(200, "text/html", head(f"Archive {m.group(1)}") + f"<h1>Archive {m.group(1)}</h1><p>DOC-archive-{m.group(1)}</p></body></html>")
        if p == "/moved":
            return self.reply(200, "text/html", head("Moved") + "<ul>" + "".join(f'<li><a href="/old/{i}">old {i}</a></li>' for i in range(1, 21)) + "</ul></body></html>")
        m = re.fullmatch(r"/old/(\d+)", p)
        if m:
            return self.reply(301, "text/plain", "", {"Location": f"/item/{m.group(1)}"})
        if p == "/r/a":
            return self.reply(302, "text/plain", "", {"Location": "/r/b"})
        if p == "/r/b":
            return self.reply(301, "text/plain", "", {"Location": "/r/c"})
        if p == "/r/c":
            return self.reply(302, "text/plain", "", {"Location": "/page/final"})
        if p == "/page/final":
            return self.reply(200, "text/html", head("Final") + "<h1>Final</h1><p>DOC-page-final</p></body></html>")
        if p == "/r/loop1":
            return self.reply(302, "text/plain", "", {"Location": "/r/loop2"})
        if p == "/r/loop2":
            return self.reply(302, "text/plain", "", {"Location": "/r/loop1"})
        if p.startswith(DISALLOWED):
            return self.reply(200, "text/html", head("Private") + "<h1>Private</h1><p>PRIVATE-DOC</p></body></html>")
        if p == "/data/manifest.json":
            return self.reply(200, "application/json", json.dumps({"files": [{"title": f"Report {k}", "url": f"/files/orphan-{k}.pdf"} for k in range(1, 6)]}))
        if p == "/feed.xml":
            return self.reply(200, "application/rss+xml", '<?xml version="1.0"?><rss version="2.0"><channel><title>Feed</title>' +
                              "".join(f'<item><title>Report {k}</title><enclosure url="{self.base()}/files/orphan-{k}.pdf" type="application/pdf"/></item>' for k in range(6, 11)) + "</channel></rss>")
        m = re.fullmatch(r"/files/(doc|orphan)-(\d+)\.pdf", p)
        if m:
            return self.reply(200, "application/pdf", pdf(f"ATTACH-{m.group(1)}-{m.group(2)}"))
        m = re.fullmatch(r"/cal/(\d+)/(\d+)", p)
        if m:  # infinite calendar: month pages link prev/next month and every day
            y, mo = int(m.group(1)), int(m.group(2))
            py, pm = (y, mo - 1) if mo > 1 else (y - 1, 12)
            ny, nm = (y, mo + 1) if mo < 12 else (y + 1, 1)
            days = "".join(f'<a href="/cal/{y}/{mo}/{d}">{d}</a> ' for d in range(1, 29))
            return self.reply(200, "text/html", head(f"Calendar {y}-{mo}") + f'<p>{days}</p><a href="/cal/{py}/{pm}">prev</a> <a href="/cal/{ny}/{nm}">next</a></body></html>')
        m = re.fullmatch(r"/cal/(\d+)/(\d+)/(\d+)", p)
        if m:
            return self.reply(200, "text/html", head("Day") + f'<p>Nothing on {m.group(1)}-{m.group(2)}-{m.group(3)}</p><a href="/cal/{m.group(1)}/{m.group(2)}">month</a></body></html>')
        m = re.fullmatch(r"/s/([^/]+)/(\w+)", p)
        if m:  # session-id trap: every response links to a fresh session id for the same two pages
            with self.LOCK:
                n = len([1 for x in H.LOG if x[0].startswith("/s/")])
            nid = f"sid{n:06d}"
            return self.reply(200, "text/html", head("Members") + f'<p>Members {m.group(2)}</p><a href="/s/{nid}/home">home</a> <a href="/s/{nid}/news">news</a></body></html>')
        return self.reply(404, "text/plain", "not found")

    def log_message(self, *a):
        pass


if __name__ == "__main__":
    srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
    srv.daemon_threads = True
    print(json.dumps({"port": srv.server_address[1]}), flush=True)
    srv.serve_forever()
