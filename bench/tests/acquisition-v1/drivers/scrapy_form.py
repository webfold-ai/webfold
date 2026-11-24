"""Scrapy driver, the typical idiom: FormRequest.from_response(response, formid='aspnetForm', formdata={__EVENTTARGET, __EVENTARGUMENT}, dont_click=True)
chained page after page (from_response carries every hidden field of the LATEST response, as it should). Session-expiry handling: if the banner
says the session timed out, restart from the search page, re-apply the filters and navigate back to the checkpoint page; --resume reads a
checkpoint. Requests are sequential (one in flight), as the state machine requires. usage: scrapy_form.py BASE WORKFLOW OUT [resume]"""
import json, re, sys
from pathlib import Path
import scrapy
from scrapy.crawler import CrawlerProcess

base, workflow, outdir = sys.argv[1], sys.argv[2], Path(sys.argv[3])
resume = len(sys.argv) > 4 and sys.argv[4] == "resume"
(outdir / "attachments").mkdir(parents=True, exist_ok=True)
ck = outdir / "checkpoint.json"
W2 = {"j": "2", "t": "Policy"}


def links(t):
    return {int(x) for x in re.findall(r"__doPostBack\(&#39;ctl00\$Content\$gv&#39;,&#39;Page\$(\d+)&#39;\)", t)}


def curpage(t):
    m = re.search(r"\(page (\d+) of (\d+)\)", t)
    return int(m.group(1)), int(m.group(2))


class S(scrapy.Spider):
    name = "wf"
    custom_settings = {"ROBOTSTXT_OBEY": False, "CONCURRENT_REQUESTS": 1, "LOG_LEVEL": "ERROR", "COOKIES_ENABLED": True, "RETRY_ENABLED": False, "HTTPERROR_ALLOW_ALL": True,
                       "REDIRECT_ENABLED": True, "DOWNLOAD_DELAY": 0, "REQUEST_FINGERPRINTER_IMPLEMENTATION": "2.7", "TELNETCONSOLE_ENABLED": False}

    async def start(self):
        self.target = (json.loads(ck.read_text())["next_page"] if resume and ck.exists() else 1)
        self.pf = open(outdir / "pages.jsonl", "a")
        self.restarts = 0
        yield scrapy.Request(base + "/Default.aspx", callback=self.home, dont_filter=True)

    def home(self, r):
        yield scrapy.Request(base + "/Search.aspx", callback=self.setup0, dont_filter=True)

    def post(self, r, target, arg, cb, extra=None, click=None, **kw):
        fd = {"__EVENTTARGET": target, "__EVENTARGUMENT": arg}
        fd.update(extra or {})
        return scrapy.FormRequest.from_response(r, formid="aspnetForm", formdata=fd, dont_click=click is None, clickdata=click, callback=cb, dont_filter=True, **kw)

    def setup0(self, r):
        if workflow in ("W2", "W3"):
            yield self.post(r, "ctl00$Content$ddlJurisdiction", "", self.setup1, {"ctl00$Content$ddlJurisdiction": W2["j"]})
        else:
            yield from self.arrived(r)

    def setup1(self, r):
        if r.status != 200:
            return
        yield self.post(r, "", "", self.setup2, {"ctl00$Content$ddlType": W2["t"]}, click={"name": "ctl00$Content$btnSearch"})

    def setup2(self, r):
        if r.status != 200:
            return
        yield self.post(r, "ctl00$Content$gv", "Sort$Title", self.setup3)

    def setup3(self, r):
        if r.status != 200:
            return
        yield self.post(r, "ctl00$Content$gv", "Sort$Title", self.arrived)

    def arrived(self, r):
        if r.status != 200 or "timed out" in r.text:
            return self.restart()
        cur, total = curpage(r.text)
        if cur < self.target:  # navigating back to the checkpoint after a (re)start: farthest forward link not past the target
            nxt = max(x for x in links(r.text) if cur < x <= self.target)
            return iter([self.post(r, "ctl00$Content$gv", f"Page${nxt}", self.arrived)])
        return self.record(r)

    def record(self, r):
        cur, total = curpage(r.text)
        self.pf.write(json.dumps({"kind": "results", "page": cur, "text": r.text}) + "\n"); self.pf.flush()
        ck.write_text(json.dumps({"next_page": cur + 1}))
        self.target = cur + 1
        if workflow == "W3":
            self.dl = [k for k in re.findall(r"ctl(\d\d)_lnkDownload", r.text)]
            self.cur_resp = r
            return self.downloads(r)
        return self.advance(r)

    def downloads(self, r, k=None):
        if self.dl:
            k = self.dl.pop(0)
            return iter([self.post(self.cur_resp, f"ctl00$Content$gv$ctl{k}$lnkDownload", "", self.got_pdf, cb_kwargs={"k": k})])
        if self.target - 1 == 1 and self.det < 10:  # detail pages of the first 10 records (W3), then back to the results
            return iter([self.post(self.cur_resp, "ctl00$Content$gv", f"Select${self.det}", self.got_detail)])
        return self.advance(self.cur_resp)

    det = 0

    def got_detail(self, r):
        self.pf.write(json.dumps({"kind": "detail", "page": 1, "text": r.text}) + "\n"); self.pf.flush()
        self.det += 1
        return iter([self.post(r, "", "", self.after_back, click={"name": "ctl00$Content$btnBack"})])

    def after_back(self, r):
        self.cur_resp = r
        self.dl = []
        return self.downloads(r)

    def got_pdf(self, r, k):
        if r.status == 200 and b"%PDF" in r.body[:8]:
            (outdir / "attachments" / f"p{self.target-1}-{k}.pdf").write_bytes(r.body)
        elif "timed out" in r.text or r.status in (302, 500):
            pass
        return self.downloads(self.cur_resp)

    def advance(self, r):
        cur, total = curpage(r.text)
        if cur >= total:
            return iter(())
        return iter([self.post(r, "ctl00$Content$gv", f"Page${cur+1}" if cur + 1 in links(r.text) else f"Page${min(x for x in links(r.text) if x > cur)}", self.arrived)])

    def restart(self):
        self.restarts += 1
        (outdir / "run.json").write_text(json.dumps({"restarts": self.restarts}))
        return iter([scrapy.Request(base + "/Default.aspx", callback=self.home, dont_filter=True, headers={"Cookie": ""})])


p = CrawlerProcess()
p.crawl(S)
p.start()
