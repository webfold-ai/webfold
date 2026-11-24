"""REFERENCE driver: a competent hand-written requests script that does what a careful engineer would do for a Web Forms site: carry every hidden
field from the LATEST response, use the dependent-dropdown autopostback, walk the pager windows, detect session expiry, restart cleanly and
resume (re-apply filters, page forward to the checkpoint). It is the ceiling a scripted baseline can reach, not a general tool.
usage: careful_requests.py --base URL --workflow W1|W2|W3 --out DIR [--async] [--resume]"""
import argparse, json, re, sys, html
from pathlib import Path
import requests

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "fixtures"))
import aspnet_site as A
import workflows as W


def fields(h):
    d = {}
    for m in re.finditer(r'<input[^>]*type="(?:hidden|text)"[^>]*>', h):
        t = m.group(0)
        n, v = re.search(r'name="([^"]*)"', t), re.search(r'value="([^"]*)"', t)
        if n:
            d[n.group(1)] = html.unescape(v.group(1)) if v else ""
    for m in re.finditer(r'<select[^>]*name="([^"]*)"[^>]*>(.*?)</select>', h, re.S):
        sel = re.search(r'<option selected="selected" value="([^"]*)"', m.group(2))
        d[m.group(1)] = sel.group(1) if sel else re.search(r'value="([^"]*)"', m.group(2)).group(1)
    return d


def parse_delta(t):
    out, p = [], 0
    while p < len(t):
        a = t.index("|", p); ln = int(t[p:a]); b = t.index("|", a + 1); ty = t[a + 1:b]; c = t.index("|", b + 1); id_ = t[b + 1:c]
        out.append((ty, id_, t[c + 1:c + 1 + ln])); p = c + 1 + ln + 1
    return out


class Expired(Exception):
    pass


class Client:
    def __init__(self, base, use_async):
        self.base, self.use_async, self.s = base, use_async, requests.Session()
        self.html, self.f, self.requests = "", {}, 0

    def get(self, path):
        r = self.s.get(self.base + path, allow_redirects=True)
        self.requests += 1
        self.html, self.f = r.text, fields(r.text)
        return r

    def post(self, target, arg, extra=None, button=None, path="/Search.aspx"):
        data = dict(self.f)
        data.update({"__EVENTTARGET": target, "__EVENTARGUMENT": arg})
        if extra:
            data.update(extra)
            self.f.update(extra)  # the dropdowns keep what the user chose (an async response does not re-render them)
        if button:
            data[button] = {"ctl00$Content$btnSearch": "Search", "ctl00$Content$btnExport": "Export", "ctl00$Content$btnDownload": "Download attachment", "ctl00$Content$btnBack": "Back to results"}[button]
            data["__EVENTTARGET"] = ""
        hdr = {}
        is_async = self.use_async and "lnkDownload" not in target and button is None
        if is_async:
            hdr = {"X-MicrosoftAjax": "Delta=true", "X-Requested-With": "XMLHttpRequest"}
            data["ctl00$ScriptManager1"] = "ctl00$Content$UpdatePanel1|" + target
        r = self.s.post(self.base + path, data=data, headers=hdr, allow_redirects=False)
        self.requests += 1
        if r.status_code == 302:
            loc = r.headers["Location"]
            if "expired" in loc:
                raise Expired()
            r = self.s.get(self.base + loc)
            self.requests += 1
            self.html, self.f = r.text, fields(r.text)
            return r
        if r.status_code >= 400:
            raise RuntimeError(f"HTTP {r.status_code}: {re.sub('<[^>]+>', ' ', r.text)[:160]}")
        if "application/pdf" in r.headers.get("content-type", "") or "text/csv" in r.headers.get("content-type", ""):
            return r
        if is_async:
            recs = parse_delta(r.text)
            for ty, id_, c in recs:
                if ty == "updatePanel":
                    self.html = re.sub(r'(<div id="ctl00_Content_UpdatePanel1">).*?(</div>\s*</form>)', lambda m: m.group(1) + c + m.group(2), self.html, flags=re.S)
                elif ty == "hiddenField":
                    self.f[id_] = c
                elif ty == "pageRedirect":
                    from urllib.parse import unquote
                    if "expired" in unquote(c):
                        raise Expired()
                    rr = self.s.get(self.base + unquote(c)); self.requests += 1
                    self.html, self.f = rr.text, fields(rr.text)
            return r
        self.html, self.f = r.text, fields(r.text)
        return r

    def cur_page(self):
        m = re.search(r"\(page (\d+) of (\d+)\)", self.html)
        return int(m.group(1)), int(m.group(2))

    def links(self):
        return {int(x) for x in re.findall(r"__doPostBack\(&#39;ctl00\$Content\$gv&#39;,&#39;Page\$(\d+)&#39;\)", self.html)}


def setup(c, workflow):
    c.get("/Default.aspx"); c.get("/Search.aspx")
    if workflow in ("W2", "W3"):
        c.post("ctl00$Content$ddlJurisdiction", "", extra={"ctl00$Content$ddlJurisdiction": str(W.W2["j"])})
        c.post("", "", extra={"ctl00$Content$ddlType": W.W2["t"]}, button="ctl00$Content$btnSearch")
        c.post("ctl00$Content$gv", "Sort$Title"); c.post("ctl00$Content$gv", "Sort$Title")  # asc then desc


def goto(c, page):
    cur, total = c.cur_page()
    while cur != page:
        ls = c.links()
        if page in ls:
            nxt = page
        elif page > cur:
            nxt = max(x for x in ls if cur < x <= page)  # farthest forward link not past the target ('...' jumps a window)
        else:
            nxt = min(x for x in ls if page <= x < cur)
        c.post("ctl00$Content$gv", f"Page${nxt}")
        cur, total = c.cur_page()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True); ap.add_argument("--workflow", required=True); ap.add_argument("--out", required=True)
    ap.add_argument("--async", dest="use_async", action="store_true"); ap.add_argument("--resume", action="store_true")
    ap.add_argument("--stop-after-pages", type=int, default=0, help="harness uses this to simulate an interrupted run")
    a = ap.parse_args()
    out = Path(a.out); (out / "attachments").mkdir(parents=True, exist_ok=True)
    ck = out / "checkpoint.json"
    done_pages = json.loads(ck.read_text())["next_page"] - 1 if a.resume and ck.exists() else 0
    pf = open(out / "pages.jsonl", "a")
    c = Client(a.base, a.use_async)
    restarts = 0
    page = done_pages + 1
    setup(c, a.workflow)
    if page > 1:
        goto(c, page)
    emitted = 0
    while True:
        try:
            cur, total = c.cur_page()
            assert cur == page, (cur, page)
            rids = re.findall(r"REC-\d{5}", re.search(r'<table id="ctl00_Content_gv".*?</table>\s*</td></tr></table>', c.html, re.S).group(0))
            pf.write(json.dumps({"kind": "results", "page": cur, "text": c.html}) + "\n"); pf.flush()
            if a.workflow == "W3":
                rows = re.findall(r"ctl(\d\d)_lnkDownload", c.html)
                for k in rows:
                    r = c.post(f"ctl00$Content$gv$ctl{k}$lnkDownload", "")
                    (out / "attachments" / f"p{cur}-{k}.pdf").write_bytes(r.content)
                if cur == 1:
                    for k in range(10):
                        c.post("ctl00$Content$gv", f"Select${k}")
                        pf.write(json.dumps({"kind": "detail", "page": cur, "text": c.html}) + "\n")
                        c.post("", "", button="ctl00$Content$btnBack", path="/Record.aspx")
            ck.write_text(json.dumps({"next_page": cur + 1}))
            emitted += 1
            if a.stop_after_pages and emitted >= a.stop_after_pages:
                break
            if cur >= total:
                break
            page = cur + 1
            c.post("ctl00$Content$gv", f"Page${page}" if page in c.links() else f"Page${min(x for x in c.links() if x > cur)}")
        except Expired:
            restarts += 1
            c = Client(a.base, a.use_async)
            setup(c, a.workflow)
            goto(c, page)
    (out / "run.json").write_text(json.dumps({"requests": c.requests, "restarts": restarts}))


if __name__ == "__main__":
    main()
