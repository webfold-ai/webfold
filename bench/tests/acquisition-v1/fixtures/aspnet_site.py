"""Stateful-acquisition fixture (track 1): an ASP.NET-Web-Forms-style legacy records portal with a KNOWN INVENTORY.
Behaviour implemented, from the Microsoft Learn pages 'Understanding ASP.NET View State' (MAC over the serialised state, optionally
salted with ViewStateUserKey; tampering -> 'Validation of viewstate MAC failed') and Page.EnableEventValidation (a postback or callback
may only name events/values the page rendered; otherwise 'Invalid postback or callback argument'):
  * __VIEWSTATE = serialised page state + HMAC-SHA256, keyed per session (ViewStateUserKey = session id) and per page (__VIEWSTATEGENERATOR).
  * __EVENTVALIDATION = MAC over the exact set of (control, argument/value) pairs rendered in THIS state; a posted event outside that set is rejected.
  * stock mode ('--viewstate stock'): any validly MAC'd state of the same session is accepted (an old page's state is applied as given).
    strict mode (default, STRICTER THAN STOCK, labelled so): additionally only the newest state issued to the session is accepted
    (a per-session nonce inside the state, as with ViewStateUserKey + one-time token), so replayed/stale hidden fields are rejected.
  * __doPostBack paging (numeric GridView pager with '...' windows), sorting, dependent dropdowns (type list depends on jurisdiction),
    cookie sessions with expiry (after --expire-after requests; a request on an expired session is redirected and its POST is lost),
    UpdatePanel async partial responses ('len|type|id|content|' records) when the request carries X-MicrosoftAjax: Delta=true,
    downloads reached through POST (row link and detail page), an Export CSV button capped at 500 rows,
    and identical URLs returning different records by session state (Search.aspx and Record.aspx carry no query string).
Inventory: 5,200 records, 20 per page (260 pages), 400 with a PDF attachment. Every rejection is logged with a reason code.
Localhost only; ephemeral port printed as {"port": N}."""
import argparse, base64, hashlib, hmac, html, json, os, re, secrets, sys, threading, time, zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, quote, unquote_plus, urlsplit

N, PAGE = 5200, 20
JURIS = ["Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot"]
TYPE_POOL = ["Act", "Regulation", "Rule", "Order", "Notice", "Policy", "Guideline", "Determination"]
WORDS = ["Water", "Road", "Health", "Land", "Energy", "Trade", "Mining", "Fisheries", "Transport", "Education", "Forestry", "Planning"]
WORDS2 = ["Management", "Safety", "Licensing", "Standards", "Reform", "Administration", "Protection", "Services", "Control"]
KEY = b"fixture-machine-key-validationKey"


def types_for(j):
    return [] if j < 0 else [TYPE_POOL[(j * 2 + k) % 8] for k in range(4)]


def record(i):
    j = i % 6
    return dict(id=i, rid=f"REC-{i:05d}", title=f"{WORDS[i % 12]} {WORDS2[(i // 7) % 9]} Instrument {i:05d}", j=j, juris=JURIS[j],
                type=types_for(j)[(i // 6) % 4], year=1995 + (i * 7) % 31, status=["Current", "Repealed"][i % 5 == 0], att=(i % 13 == 0))


RECS = [record(i) for i in range(1, N + 1)]
ATTACHED = [r["rid"] for r in RECS if r["att"]]


def query(st):
    rs = RECS
    if st["j"] >= 0:
        rs = [r for r in rs if r["j"] == st["j"]]
    if st["t"]:
        rs = [r for r in rs if r["type"] == st["t"]]
    if st["y"]:
        rs = [r for r in rs if r["year"] == st["y"]]
    if st["q"]:
        rs = [r for r in rs if st["q"].lower() in r["title"].lower()]
    key = {"Title": lambda r: (r["title"].lower(), r["id"]), "Year": lambda r: (r["year"], r["id"]), "ID": lambda r: r["id"]}[st["sk"]]
    return sorted(rs, key=key, reverse=(st["sd"] == "desc"))


def blank():
    return dict(p=0, sk="ID", sd="asc", j=-1, t="", y=0, q="")


def pdf(token):
    s = f"BT /F1 12 Tf 72 720 Td ({token}) Tj ET".encode()
    objs = [b"<< /Type /Catalog /Pages 2 0 R >>", b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
            b"<< /Length %d >>\nstream\n" % len(s) + s + b"\nendstream", b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"]
    out, offs = b"%PDF-1.4\n", []
    for i, o in enumerate(objs, 1):
        offs.append(len(out))
        out += f"{i} 0 obj\n".encode() + o + b"\nendobj\n"
    x = len(out)
    return out + b"xref\n0 6\n0000000000 65535 f \n" + b"".join(b"%010d 00000 n \n" % o for o in offs) + b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % x


def gen(path):
    return "%08X" % (zlib.crc32(path.upper().encode()) & 0xFFFFFFFF)


def mac(sid, page, data: bytes) -> bytes:
    return hmac.new(KEY, sid.encode() + b"|" + page.encode() + b"|" + data, hashlib.sha256).digest()


class Cfg:
    strict = True
    expire_after = 150
    updatepanel = False


SESS, LOG, LOCK = {}, [], threading.Lock()


def pages(st, n):
    P = max(1, -(-n // PAGE))
    ws = (st["p"] // 10) * 10
    shown = list(range(ws, min(ws + 10, P)))
    return P, ws, shown


def valid_events(st, rows):
    """the set of (target, argument) pairs and dropdown values this exact state renders: the EventValidation registry."""
    n = len(query(st))
    P, ws, shown = pages(st, n)
    ev = {"ctl00$Content$gv|Sort$" + k for k in ("Title", "Year", "ID")}
    for k in shown:
        if k != st["p"]:
            ev.add(f"ctl00$Content$gv|Page${k+1}")
    if ws > 0:
        ev.add(f"ctl00$Content$gv|Page${ws}")
    if ws + 10 < P:
        ev.add(f"ctl00$Content$gv|Page${ws+11}")
    for k, r in enumerate(rows):
        ev.add(f"ctl00$Content$gv|Select${k}")
        if r["att"]:
            ev.add(f"ctl00$Content$gv$ctl{k+2:02d}$lnkDownload|")
    ev |= {"ctl00$Content$btnSearch|", "ctl00$Content$btnExport|", "ctl00$Content$btnReset|", "ctl00$Content$ddlJurisdiction|", "|"}
    ev |= {f"ddlJurisdiction={v}" for v in ["-1"] + [str(i) for i in range(6)]}
    ev |= {f"ddlType={v}" for v in [""] + types_for(st["j"])}
    ev |= {f"ddlYear={v}" for v in ["0"] + [str(y) for y in range(1995, 2026)]}
    return ev


def ev_token(sid, ev):
    return base64.b64encode(mac(sid, "Search.aspx", "\n".join(sorted(ev)).encode())[:24]).decode()


def enc_vs(sid, page, state):
    data = json.dumps(state, separators=(",", ":"), sort_keys=True).encode()
    return "/wEPDwUK" + base64.b64encode(data + mac(sid, page, data)).decode()


class VSError(Exception):
    def __init__(self, reason, msg):
        self.reason, self.msg = reason, msg


MAC_MSG = ("Validation of viewstate MAC failed. If this application is hosted by a Web Farm or cluster, ensure that &lt;machineKey&gt; "
           "configuration specifies the same validationKey and validation algorithm. AutoGenerate cannot be used in a cluster.")
STATE_MSG = "The state information is invalid for this page and might be corrupted."
EV_MSG = ("Invalid postback or callback argument.  Event validation is enabled using &lt;pages enableEventValidation=\"true\"/&gt; in configuration or "
          "&lt;%@ Page EnableEventValidation=\"true\" %&gt; in a page.  For security purposes, this feature verifies that arguments to postback or callback "
          "events originate from the server control that originally rendered them.")


def dec_vs(sid, page, gen_posted, vs):
    if gen_posted != gen(page):
        raise VSError("viewstate-generator-mismatch", MAC_MSG)
    if not vs.startswith("/wEPDwUK"):
        raise VSError("viewstate-missing", STATE_MSG)
    try:
        raw = base64.b64decode(vs[8:], validate=True)
    except Exception:
        raise VSError("viewstate-malformed", STATE_MSG)
    data, m = raw[:-32], raw[-32:]
    if len(raw) < 33 or not hmac.compare_digest(m, mac(sid, page, data)):
        raise VSError("viewstate-mac-failed", MAC_MSG)  # tampered, or issued to another session (ViewStateUserKey)
    try:
        return json.loads(data)
    except Exception:
        raise VSError("viewstate-malformed", STATE_MSG)


def page_shell(title, body, vs, genv, ev=None, extra_head=""):
    hidden = (f'<input type="hidden" name="__EVENTTARGET" id="__EVENTTARGET" value="" /><input type="hidden" name="__EVENTARGUMENT" id="__EVENTARGUMENT" value="" />'
              f'<input type="hidden" name="__VIEWSTATE" id="__VIEWSTATE" value="{vs}" /><input type="hidden" name="__VIEWSTATEGENERATOR" id="__VIEWSTATEGENERATOR" value="{genv}" />' +
              (f'<input type="hidden" name="__EVENTVALIDATION" id="__EVENTVALIDATION" value="{ev}" />' if ev else ""))
    js = r"""<script type="text/javascript">//<![CDATA[
var theForm = document.forms['aspnetForm']; if (!theForm) { theForm = document.aspnetForm; }
function __applyDelta(t){var p=0,o={};while(p<t.length){var a=t.indexOf('|',p),len=parseInt(t.substring(p,a),10);var b=t.indexOf('|',a+1),ty=t.substring(a+1,b);var c=t.indexOf('|',b+1),id=t.substring(b+1,c);var ct=t.substr(c+1,len);p=c+1+len+1;
 if(ty=='updatePanel'){document.getElementById(id).innerHTML=ct;}else if(ty=='hiddenField'){var h=document.getElementById(id);if(h)h.value=ct;}else if(ty=='pageRedirect'){window.location=decodeURIComponent(ct);}}}
function __doPostBack(eventTarget, eventArgument) {
  if (!theForm.onsubmit || (theForm.onsubmit() != false)) {
    theForm.__EVENTTARGET.value = eventTarget; theForm.__EVENTARGUMENT.value = eventArgument;
    if (window.__async && !/lnkDownload|btnExport|btnDownload/.test(eventTarget)) {
      var body = new URLSearchParams(new FormData(theForm)); body.set('ctl00$ScriptManager1','ctl00$Content$UpdatePanel1|'+eventTarget);
      fetch(theForm.action,{method:'POST',headers:{'X-MicrosoftAjax':'Delta=true','X-Requested-With':'XMLHttpRequest','Content-Type':'application/x-www-form-urlencoded; charset=utf-8'},body:body.toString(),credentials:'same-origin'}).then(function(r){return r.text();}).then(__applyDelta);
    } else { theForm.submit(); }
  } }
//]]></script>"""
    if not Cfg.updatepanel:
        # a stock Web Forms page (no ScriptManager/UpdatePanel) carries only WebForms.js's __doPostBack: no async branch
        js = js[:js.index("function __doPostBack")] + """function __doPostBack(eventTarget, eventArgument) {
  if (!theForm.onsubmit || (theForm.onsubmit() != false)) {
    theForm.__EVENTTARGET.value = eventTarget;
    theForm.__EVENTARGUMENT.value = eventArgument;
    theForm.submit();
  }
}
//]]></script>"""
    return (f'<!DOCTYPE html><html><head><meta charset="utf-8"><title>{title}</title>{extra_head}</head><body>'
            f'<form method="post" action="{extra_head and ""}" id="aspnetForm">{hidden}{body}</form>{js}{"<script>window.__async=true;</script>" if Cfg.updatepanel else ""}</body></html>')


def grid_html(st, rows, n):
    P, ws, shown = pages(st, n)
    head = "".join(f'<th><a href="javascript:__doPostBack(&#39;ctl00$Content$gv&#39;,&#39;Sort${k}&#39;)">{k}</a></th>' for k in ("ID", "Title", "Year")) + "<th>Jurisdiction</th><th>Type</th><th>Status</th><th>File</th>"
    body = ""
    for k, r in enumerate(rows):
        dl = (f'<a id="ctl00_Content_gv_ctl{k+2:02d}_lnkDownload" href="javascript:__doPostBack(&#39;ctl00$Content$gv$ctl{k+2:02d}$lnkDownload&#39;,&#39;&#39;)">Download</a>' if r["att"] else "")
        body += (f'<tr><td>{r["rid"]}</td><td><a href="javascript:__doPostBack(&#39;ctl00$Content$gv&#39;,&#39;Select${k}&#39;)">{html.escape(r["title"])}</a></td>'
                 f'<td>{r["year"]}</td><td>{r["juris"]}</td><td>{r["type"]}</td><td>{r["status"]}</td><td>{dl}</td></tr>')
    cells = ""
    if ws > 0:
        cells += f'<td><a href="javascript:__doPostBack(&#39;ctl00$Content$gv&#39;,&#39;Page${ws}&#39;)">...</a></td>'
    for k in shown:
        cells += f"<td><span>{k+1}</span></td>" if k == st["p"] else f'<td><a href="javascript:__doPostBack(&#39;ctl00$Content$gv&#39;,&#39;Page${k+1}&#39;)">{k+1}</a></td>'
    if ws + 10 < P:
        cells += f'<td><a href="javascript:__doPostBack(&#39;ctl00$Content$gv&#39;,&#39;Page${ws+11}&#39;)">...</a></td>'
    empty = '<tr><td colspan="7">No records found.</td></tr>' if not rows else ""
    return (f'<span id="ctl00_Content_lblCount">Results: {n:,} records (page {st["p"]+1} of {P})</span>'
            f'<table id="ctl00_Content_gv" cellspacing="0" border="1"><tr>{head}</tr>{body}{empty}<tr class="pager"><td colspan="7"><table><tr>{cells}</tr></table></td></tr></table>')


def search_page(sid, st, seq, msg=""):
    full = query(st)
    n = len(full)
    P = max(1, -(-n // PAGE))
    st["p"] = min(st["p"], P - 1)
    rows = full[st["p"] * PAGE:(st["p"] + 1) * PAGE]
    state = dict(st, n=seq)
    vs = enc_vs(sid, "Search.aspx", state)
    ev = ev_token(sid, valid_events(st, rows))
    opts = lambda vals, cur: "".join(f'<option {"selected=\"selected\" " if str(v) == str(cur) else ""}value="{v}">{html.escape(str(l))}</option>' for v, l in vals)
    dj = opts([(-1, "All")] + list(enumerate(JURIS)), st["j"])
    dt = opts([("", "All")] + [(t, t) for t in types_for(st["j"])], st["t"])
    dy = opts([(0, "All")] + [(y, y) for y in range(1995, 2026)], st["y"])
    panel = grid_html(st, rows, n)
    controls = (f'<div class="banner">{msg}</div><h1>Instrument search</h1>'
                f'<input name="ctl00$Content$txtKeyword" type="text" id="ctl00_Content_txtKeyword" value="{html.escape(st["q"])}" />'
                f'<select name="ctl00$Content$ddlJurisdiction" onchange="javascript:setTimeout(&#39;__doPostBack(\\&#39;ctl00$Content$ddlJurisdiction\\&#39;,\\&#39;\\&#39;)&#39;, 0)" id="ctl00_Content_ddlJurisdiction">{dj}</select>'
                f'<select name="ctl00$Content$ddlType" id="ctl00_Content_ddlType">{dt}</select>'
                f'<select name="ctl00$Content$ddlYear" id="ctl00_Content_ddlYear">{dy}</select>'
                f'<input type="submit" name="ctl00$Content$btnSearch" value="Search" id="ctl00_Content_btnSearch" />'
                f'<input type="submit" name="ctl00$Content$btnReset" value="Reset" id="ctl00_Content_btnReset" />'
                f'<input type="submit" name="ctl00$Content$btnExport" value="Export CSV (max 500 rows)" id="ctl00_Content_btnExport" />'
                f'<div id="ctl00_Content_UpdatePanel1">{panel}</div>')
    return page_shell("Instrument search", controls, vs, gen("Search.aspx"), ev), vs, ev, panel


def detail_page(sid, rid, seq):
    r = RECS[int(rid[4:]) - 1]
    state = dict(rid=rid, n=seq)
    vs = enc_vs(sid, "Record.aspx", state)
    dl = '<input type="submit" name="ctl00$Content$btnDownload" value="Download attachment" id="ctl00_Content_btnDownload" />' if r["att"] else "<p>No attachment.</p>"
    body = (f'<h1>{html.escape(r["title"])}</h1><p>DETAIL-{r["rid"]}</p><p>Jurisdiction: {r["juris"]}; type: {r["type"]}; year: {r["year"]}; status: {r["status"]}.</p>'
            f'<p>This instrument is recorded in the register under {r["rid"]}. Further text of the instrument follows. {" ".join(["Lorem ipsum dolor sit amet."]*20)}</p>{dl}'
            f'<input type="submit" name="ctl00$Content$btnBack" value="Back to results" id="ctl00_Content_btnBack" />')
    return page_shell("Record " + r["rid"], body, vs, gen("Record.aspx"), "")


def error_page(msg, code=500):
    return code, ("<!DOCTYPE html><html><head><title>Invalid postback or callback argument</title></head><body bgcolor=\"white\"><span><h1>Server Error in '/' Application.<hr width=100% size=1 color=silver></h1>"
                  f"<h2><i>{msg}</i></h2></span><b>Exception Details: </b>System.Web.HttpException: {msg}</body></html>")


def delta(parts):
    out = "1|#||4|"
    for ty, id_, content in parts:
        out += f"{len(content)}|{ty}|{id_}|{content}|"
    return out


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"

    def log_message(self, *a):
        pass

    # --- plumbing
    def send(self, code, body=b"", ctype="text/html; charset=utf-8", extra=None):
        if isinstance(body, str):
            body = body.encode()
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "private")
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        for c in getattr(self, "_cookies", []):
            self.send_header("Set-Cookie", c)
        self.end_headers()
        self.wfile.write(body)
        self._status = code

    def redirect(self, loc):
        self.send(302, "", "text/html", {"Location": loc})

    def note(self, reason="ok", event=""):
        with LOCK:
            LOG.append(dict(m=self.command, p=self.path, st=getattr(self, "_status", 0), reason=reason, ev=event, sid=getattr(self, "_sid", "")[:6]))

    def session(self, create=True):
        """returns (sid, sess, expired). Expiry = the session has served `expire_after` requests (an emulated timeout)."""
        self._cookies = []
        ck = self.headers.get("Cookie", "")
        m = re.search(r"ASP\.NET_SessionId=([a-z0-9]+)", ck)
        with LOCK:
            s = SESS.get(m.group(1)) if m else None
            expired = False
            if s is not None:
                s["count"] += 1
                if s["count"] > Cfg.expire_after:
                    SESS.pop(m.group(1), None)
                    s, expired = None, True
            if s is None:
                sid = "".join(secrets.choice("abcdefghijklmnopqrstuvwxyz0123456789") for _ in range(24))
                s = dict(sid=sid, count=1, search=blank(), seq=0, selected=None)
                SESS[sid] = s
                self._cookies.append(f"ASP.NET_SessionId={sid}; path=/; HttpOnly; SameSite=Lax")
                expired = expired or bool(m)  # a cookie was presented but unknown: timed out / expired
            self._sid = s["sid"]
            return s["sid"], s, expired

    def form(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n).decode("utf-8", "replace")
        return {k: v[-1] for k, v in parse_qs(raw, keep_blank_values=True).items()}

    # --- routes
    def do_GET(self):
        p = urlsplit(self.path).path
        if p == "/__log":
            with LOCK:
                return self.send(200, json.dumps(LOG), "application/json")
        if p == "/__reset":
            with LOCK:
                LOG.clear()
                SESS.clear()
            return self.send(200, "ok", "text/plain")
        if p == "/__config":
            return self.send(200, json.dumps(dict(strict=Cfg.strict, expire_after=Cfg.expire_after, updatepanel=Cfg.updatepanel, records=N, pages=-(-N // PAGE), attachments=len(ATTACHED))), "application/json")
        sid, s, expired = self.session()
        if p in ("/", "/Default.aspx"):
            self.send(200, "<!DOCTYPE html><html><head><title>Register</title></head><body><h1>Legislative instruments register</h1>" +
                      ("<p>Your session has timed out. Please start again.</p>" if expired else "") + '<a href="Search.aspx">Search the register</a></body></html>')
            return self.note("expired-get" if expired else "ok")
        if p == "/Search.aspx":
            with LOCK:
                s["seq"] += 1
                seq = s["seq"]
            body, *_ = search_page(sid, dict(s["search"]), seq, "Your session has timed out; your search was reset." if expired else "")
            self.send(200, body)
            return self.note("expired-get" if expired else "ok")
        if p == "/Record.aspx":
            if not s["selected"]:
                self.redirect("/Search.aspx")
                return self.note("record-no-selection")
            with LOCK:
                s["seq"] += 1
                seq = s["seq"]
            self.send(200, detail_page(sid, s["selected"], seq))
            return self.note("ok")
        self.send(404, "not found", "text/plain")
        self.note("404")

    def do_POST(self):
        p = urlsplit(self.path).path
        f = self.form()
        sid, s, expired = self.session()
        asyncreq = self.headers.get("X-MicrosoftAjax", "").startswith("Delta=true")
        if p not in ("/Search.aspx", "/Record.aspx"):
            self.send(404, "not found", "text/plain")
            return self.note("404")
        if expired:  # the old session is gone: the request is NOT applied
            if asyncreq:
                self.send(200, delta([("pageRedirect", "", quote("/Search.aspx?expired=1"))]), "text/plain; charset=utf-8")
            else:
                self.redirect("/Search.aspx?expired=1")
            return self.note("session-expired-post-lost")
        page = p[1:]
        try:
            st0 = dec_vs(sid, page, f.get("__VIEWSTATEGENERATOR", ""), f.get("__VIEWSTATE", ""))
            if Cfg.strict and st0.get("n") != s["seq"]:
                raise VSError("viewstate-stale", STATE_MSG)
            if p == "/Search.aspx":
                return self.post_search(sid, s, st0, f, asyncreq)
            return self.post_record(sid, s, st0, f)
        except VSError as e:
            code, body = error_page(e.msg)
            self.send(code, body)
            self.note(e.reason)

    def post_search(self, sid, s, st, f, asyncreq):
        n_state = {k: st[k] for k in ("p", "sk", "sd", "j", "t", "y", "q")}
        rows_now = query(n_state)[n_state["p"] * PAGE:(n_state["p"] + 1) * PAGE]
        ev = valid_events(n_state, rows_now)
        if f.get("__EVENTVALIDATION", "") != ev_token(sid, ev):
            raise VSError("eventvalidation-token-mismatch", EV_MSG)
        target, arg = f.get("__EVENTTARGET", ""), f.get("__EVENTARGUMENT", "")
        button = next((k for k in ("ctl00$Content$btnSearch", "ctl00$Content$btnReset", "ctl00$Content$btnExport") if k in f), "")
        if not target and button:
            target, arg = button, ""
        if f"{target}|{arg}" not in ev:
            raise VSError("eventvalidation-argument-not-registered", EV_MSG)
        for fld, key in (("ctl00$Content$ddlJurisdiction", "ddlJurisdiction"), ("ctl00$Content$ddlType", "ddlType"), ("ctl00$Content$ddlYear", "ddlYear")):
            if fld in f and f"{key}={f[fld]}" not in ev:
                raise VSError("eventvalidation-value-not-registered", EV_MSG)
        new = dict(n_state)
        ev_name = f"{target}|{arg}"
        if target == "ctl00$Content$btnReset":
            new = blank()
        elif target == "ctl00$Content$ddlJurisdiction":  # autopostback: rebuild the dependent list, type resets
            new["j"], new["t"], new["p"] = int(f.get("ctl00$Content$ddlJurisdiction", "-1")), "", 0
            new["q"] = f.get("ctl00$Content$txtKeyword", new["q"])
            new["y"] = int(f.get("ctl00$Content$ddlYear", new["y"]))
        elif target == "ctl00$Content$btnSearch":
            new.update(j=int(f.get("ctl00$Content$ddlJurisdiction", -1)), t=f.get("ctl00$Content$ddlType", ""), y=int(f.get("ctl00$Content$ddlYear", 0)),
                       q=f.get("ctl00$Content$txtKeyword", ""), p=0)
        elif target == "ctl00$Content$gv":
            kind, _, v = arg.partition("$")
            if kind == "Page":
                new["p"] = int(v) - 1
            elif kind == "Sort":
                new["sd"] = "desc" if (new["sk"] == v and new["sd"] == "asc") else "asc"
                new["sk"], new["p"] = v, 0
            elif kind == "Select":
                rid = rows_now[int(v)]["rid"]
                with LOCK:
                    s["selected"], s["search"] = rid, new
                if asyncreq:
                    self.send(200, delta([("pageRedirect", "", quote("/Record.aspx"))]), "text/plain; charset=utf-8")
                else:
                    self.redirect("/Record.aspx")
                return self.note("ok", ev_name)
        elif target.endswith("$lnkDownload"):
            k = int(re.search(r"ctl(\d+)\$lnkDownload", target).group(1)) - 2
            r = rows_now[k]
            self.send(200, pdf(f"ATTACH-{r['rid']}"), "application/pdf", {"Content-Disposition": f'attachment; filename="{r["rid"]}.pdf"'})
            return self.note("ok-download", ev_name)
        elif target == "ctl00$Content$btnExport":
            lines = ["id,title,jurisdiction,type,year,status"] + [f'{r["rid"]},"{r["title"]}",{r["juris"]},{r["type"]},{r["year"]},{r["status"]}' for r in query(n_state)[:500]]
            self.send(200, "\r\n".join(lines) + "\r\n", "text/csv; charset=utf-8", {"Content-Disposition": 'attachment; filename="export.csv"'})
            return self.note("ok-export", ev_name)
        with LOCK:
            s["search"] = new
            s["seq"] += 1
            seq = s["seq"]
        body, vs, evt, panel = search_page(sid, dict(new), seq)
        if asyncreq:
            self.send(200, delta([("updatePanel", "ctl00_Content_UpdatePanel1", search_panel_with_selects(new, panel)), ("hiddenField", "__VIEWSTATE", vs),
                                  ("hiddenField", "__VIEWSTATEGENERATOR", gen("Search.aspx")), ("hiddenField", "__EVENTVALIDATION", evt),
                                  ("asyncPostBackControlIDs", "", ""), ("postBackControlIDs", "", ""), ("updatePanelIDs", "", "tctl00$Content$UpdatePanel1"),
                                  ("childUpdatePanelIDs", "", ""), ("panelsToRefreshIDs", "", "ctl00$Content$UpdatePanel1"), ("asyncPostBackTimeout", "", "90"),
                                  ("formAction", "", "Search.aspx"), ("pageTitle", "", "Instrument search")]), "text/plain; charset=utf-8")
        else:
            self.send(200, body)
        self.note("ok", ev_name)

    def post_record(self, sid, s, st, f):
        r = RECS[int(st["rid"][4:]) - 1]
        if "ctl00$Content$btnDownload" in f and r["att"]:
            self.send(200, pdf(f"ATTACH-{r['rid']}"), "application/pdf", {"Content-Disposition": f'attachment; filename="{r["rid"]}.pdf"'})
            return self.note("ok-download", "btnDownload")
        if "ctl00$Content$btnBack" in f:
            self.redirect("/Search.aspx")
            return self.note("ok", "btnBack")
        raise VSError("eventvalidation-argument-not-registered", EV_MSG)


def search_panel_with_selects(st, panel):
    return panel  # the UpdatePanel carries the grid; the dropdowns refresh with the next full render (as in the common partial-rendering setup)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--viewstate", choices=["strict", "stock"], default="strict")
    ap.add_argument("--expire-after", type=int, default=150)
    ap.add_argument("--updatepanel", action="store_true")
    a = ap.parse_args()
    Cfg.strict, Cfg.expire_after, Cfg.updatepanel = a.viewstate == "strict", a.expire_after, a.updatepanel
    srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
    srv.daemon_threads = True
    print(json.dumps({"port": srv.server_address[1]}), flush=True)
    srv.serve_forever()


if __name__ == "__main__":
    main()
