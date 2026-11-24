"""webfold driver: the only stateful interface the webfold CLI exposes against a loopback fixture is `webfold workflow <spec.json>` (the
native `scrape`/`bulk`/`--render` paths refuse loopback by design). This driver GENERATES the longest plan a workflow author can write: a flat
list of steps (the contract has no loop, branch or resume): the dependent-dropdown autopostback, the filter button, the sorts, then for each page a
`click` on the pager link for the next page followed by a `content` capture; for W3 also a `click` on every attachment link of every page
(`download_dir` collects the files) and the 10 detail pages. The plan knows the page layout (20 rows per page, which rows have attachments) from the
fixture's public rule, as a script author reading the site would. It cannot react to a session expiry: nothing in the contract can.
usage: webfold_workflow.py --bin WEBFOLD --base URL --workflow W --out DIR"""
import argparse, json, shutil, subprocess, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "fixtures"))
import aspnet_site as A
import workflows as W

ap = argparse.ArgumentParser()
ap.add_argument("--plan", default="click", choices=["click", "eval"], help="click: click the page's links and buttons; eval: call __doPostBack(...) from script")
ap.add_argument("--bin", required=True); ap.add_argument("--base", required=True); ap.add_argument("--workflow", required=True); ap.add_argument("--out", required=True)
a = ap.parse_args()
out = Path(a.out); out.mkdir(parents=True, exist_ok=True)
dl_dir = out / "downloads"
GV = "ctl00$Content$gv"
steps, kinds = [], []


def ev(js):
    steps.append({"action": "evaluate", "script": js})


def click(sel):
    steps.append({"action": "click", "selector": sel})


E = a.plan == "eval"


def pager(p):
    ev(f"__doPostBack('{GV}','Page${p}')") if E else click(f"a[href*=\"Page${p}'\"]")


def sort(col):
    ev(f"__doPostBack('{GV}','Sort${col}')") if E else click(f"a[href*=\"Sort${col}'\"]")


def search():
    ev("document.getElementById('ctl00_Content_btnSearch').click()") if E else click("#ctl00_Content_btnSearch")


def download(k):
    ev(f"__doPostBack('ctl00$Content$gv$ctl{k+2:02d}$lnkDownload','')") if E else click(f"#ctl00_Content_gv_ctl{k+2:02d}_lnkDownload")


def select(k):
    ev(f"__doPostBack('{GV}','Select${k}')") if E else click(f"a[href*=\"Select${k}'\"]")


def back():
    ev("document.getElementById('ctl00_Content_btnBack').click()") if E else click("#ctl00_Content_btnBack")


def content(kind="results"):
    steps.append({"action": "content"})
    kinds.append(kind)


if a.workflow in ("W2", "W3"):
    j, t = W.W2["j"], W.W2["t"]
    # the contract has no "select an option" action: the value is set from script (the engine's evaluator has no loops), then the autopostback is called
    ev(f"document.getElementById('ctl00_Content_ddlJurisdiction').value = '{j}'")
    ev("__doPostBack('ctl00$Content$ddlJurisdiction','')")
    ev(f"document.getElementById('ctl00_Content_ddlType').value = '{t}'")
    search()
    sort("Title"); sort("Title")
    ids = W.expected("W2")
    total = -(-len(ids) // 20)
    rows_att = [[k for k, rid in enumerate(ids[p * 20:(p + 1) * 20]) if A.RECS[int(rid[4:]) - 1]["att"]] for p in range(total)]
else:
    total = 260
    rows_att = []
for p in range(1, total + 1):
    if p > 1:
        pager(p)
    content()
    if a.workflow == "W3":
        for k in rows_att[p - 1]:
            download(k)
            kinds.append("download")
        if p == 1:
            for k in range(10):
                select(k)
                content("detail")
                back()
spec = ({"url": a.base + "/Search.aspx", "download_dir": str(dl_dir), "steps": steps} if E else
        {"url": a.base + "/Default.aspx", "download_dir": str(dl_dir), "steps": [{"action": "click", "selector": "a[href=\"Search.aspx\"]"}] + steps})
(out / "spec.json").write_text(json.dumps(spec))
r = subprocess.run([a.bin, "workflow", str(out / "spec.json")], capture_output=True, timeout=1200)
(out / "stderr.txt").write_text(r.stderr.decode("utf8", "replace")[-2000:])
try:
    d = json.loads(r.stdout)
    caps = d.get("captures", [])
except Exception:
    d, caps = {}, []
(out / "attachments").mkdir(exist_ok=True)
n_pages = 0
with open(out / "pages.jsonl", "w") as pf:
    ki = 0
    for c in caps:
        if "download" in c:
            pth = c["download"].get("path")
            if pth and Path(pth).exists():
                shutil.copy(pth, out / "attachments" / Path(pth).name)
            ki += 1  # a download consumes its kind slot
            continue
        kind = kinds[ki] if ki < len(kinds) else "results"
        ki += 1
        n_pages += 1
        pf.write(json.dumps({"kind": kind, "page": n_pages, "text": c.get("markdown", "")}) + "\n")
(out / "run.json").write_text(json.dumps({"requests": None, "restarts": 0, "rc": r.returncode, "captures": len(caps), "status": d.get("status"), "error": (r.stderr.decode("utf8", "replace")[-200:] if r.returncode else None)}))
