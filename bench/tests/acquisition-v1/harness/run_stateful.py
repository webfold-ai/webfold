#!/usr/bin/env python3
"""Track 1: stateful acquisition against the Web-Forms-style fixture. Each (driver, workflow, mode) runs on a FRESH server (fresh sessions, empty log).
Score = records found vs the fixture's known inventory (unique REC ids seen on results pages), duplicates, unexpected records, order (W2),
attachments retrieved with the CORRECT content token, detail pages opened, workflow completion; HTTP status alone is never a score.
The server's rejection log (reason codes) makes failures attributable. See METHOD.md section 1."""
import argparse, datetime, json, os, re, signal, sys, tempfile, time, urllib.request
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "fixtures"))
from common import Server, run, write_json, WEBFOLD, ROOT
import workflows as W

PY = sys.executable
TIMEOUT = 600


def driver_cmd(name, base, wf, out, a, extra=()):
    d = ROOT / "drivers"
    if name == "naive-requests":
        return [PY, "-I", str(d / "naive_requests.py"), "--base", base, "--workflow", wf, "--out", out]
    if name == "careful-requests":
        return [PY, "-I", str(d / "careful_requests.py"), "--base", base, "--workflow", wf, "--out", out, *(["--async"] if a.updatepanel else []), *extra]
    if name == "scrapy-formrequest":
        return [PY, "-I", str(d / "scrapy_form.py"), base, wf, out, *extra]
    if name == "playwright-chromium":
        return ["node", str(d / "playwright_pw.js"), base, wf, out, *extra]
    if name in ("webfold-workflow", "webfold-workflow-eval"):
        return [PY, "-I", str(d / "webfold_workflow.py"), "--bin", a.bin, "--base", base, "--workflow", wf, "--out", out, "--plan", "eval" if name.endswith("eval") else "click"]
    raise SystemExit(name)


def score(out, wf):
    exp = W.expected(wf)
    emitted, details = [], []
    pf = Path(out) / "pages.jsonl"
    if pf.exists():
        for line in pf.read_text().splitlines():
            try:
                d = json.loads(line)
            except Exception:
                continue
            if d["kind"] == "results":
                emitted += re.findall(r"(?<!DETAIL-)REC-\d{5}", d.get("text", ""))
            elif d["kind"] == "detail":
                details += re.findall(r"DETAIL-(REC-\d{5})", d.get("text", ""))
    uniq = list(dict.fromkeys(emitted))
    es = set(exp)
    got = [i for i in uniq if i in es]
    atts_exp = set(W.expected_attachments(wf)) if wf == "W3" else set()
    atts = set()
    for f in (Path(out) / "attachments").glob("*") if (Path(out) / "attachments").exists() else []:
        b = f.read_bytes()[:4000]
        m = re.search(rb"ATTACH-(REC-\d{5})", b)
        if m and b.startswith(b"%PDF"):
            atts.add(m.group(1).decode())
    det_exp = set(W.expected_details(wf))
    row = dict(expected=len(exp), found=len(got), found_pct=round(100 * len(got) / len(exp), 1), emitted=len(emitted), duplicates=len(emitted) - len(uniq),
               unexpected=len([i for i in uniq if i not in es]), missing=len(es - set(got)),
               order_ok=(got == [i for i in exp if i in set(got)] and len(got) == len(exp)) if wf != "W1" else None)
    if wf == "W3":
        row.update(attachments_expected=len(atts_exp), attachments_ok=len(atts & atts_exp), attachments_wrong=len(atts - atts_exp),
                   details_expected=len(det_exp), details_ok=len(set(details) & det_exp))
    row["complete"] = bool(row["found"] == row["expected"] and row["duplicates"] == 0 and row["unexpected"] == 0 and (row["order_ok"] in (True, None)) and
                           (wf != "W3" or (row["attachments_ok"] == row["attachments_expected"] and row["details_ok"] == row["details_expected"] and row["attachments_wrong"] == 0)))
    return row


def server_summary(base):
    log = json.loads(urllib.request.urlopen(base + "/__log").read())
    reasons = {}
    for e in log:
        reasons[e["reason"]] = reasons.get(e["reason"], 0) + 1
    return dict(server_requests=len(log), server_reasons=reasons)


def one(name, wf, a, extra_srv=(), resume=False):
    with Server("aspnet_site.py", *extra_srv) as srv, tempfile.TemporaryDirectory() as td:
        out = str(Path(td) / "o")
        Path(out).mkdir()
        t0 = time.time()
        if resume:
            # interrupt: kill the driver once the server has served `a.interrupt_at` successful requests, then run it again with resume
            import subprocess
            cmd = driver_cmd(name, srv.base, wf, out, a)
            p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, preexec_fn=os.setsid)
            while p.poll() is None:
                n = len([e for e in json.loads(urllib.request.urlopen(srv.base + "/__log").read()) if e["reason"].startswith("ok")])
                if n >= a.interrupt_at:
                    os.killpg(p.pid, signal.SIGKILL)
                    break
                time.sleep(0.05)
            p.wait()
            killed_at = len(open(Path(out) / "pages.jsonl").read().splitlines()) if (Path(out) / "pages.jsonl").exists() else 0
            r = run(driver_cmd(name, srv.base, wf, out, a, extra=("--resume",) if name == "careful-requests" else ("resume",)), timeout=TIMEOUT, max_mem_mb=0)
        else:
            r = run(driver_cmd(name, srv.base, wf, out, a), timeout=TIMEOUT, max_mem_mb=0)
            killed_at = None
        row = score(out, wf)
        row.update(server_summary(srv.base), secs=round(time.time() - t0, 1), rc=r["rc"], timed_out=r["timeout"], err=r["err"].strip()[-200:])
        if killed_at is not None:
            row["pages_before_kill"] = killed_at
        try:
            row.update({k: v for k, v in json.loads((Path(out) / "run.json").read_text()).items() if k in ("restarts", "requests")})
        except Exception:
            pass
        return row


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True); ap.add_argument("--bin", default=WEBFOLD); ap.add_argument("--label", default="")
    ap.add_argument("--drivers", default="naive-requests,careful-requests,scrapy-formrequest,playwright-chromium,webfold-workflow")
    ap.add_argument("--workflows", default="W1,W2,W3")
    ap.add_argument("--viewstate", default="strict"); ap.add_argument("--updatepanel", action="store_true")
    ap.add_argument("--expire-after", type=int, default=150)
    ap.add_argument("--resume", action="store_true", help="W1 interrupted mid-run then resumed")
    ap.add_argument("--interrupt-at", type=int, default=100)
    a = ap.parse_args()
    srv = ["--viewstate", a.viewstate, "--expire-after", str(a.expire_after)] + (["--updatepanel"] if a.updatepanel else [])
    res = {}
    for wf in a.workflows.split(","):
        for d in a.drivers.split(","):
            row = one(d, wf, a, srv, resume=a.resume)
            res.setdefault(wf, {})[d] = row
            print(f"{wf} {d:22} found {row['found']:>4}/{row['expected']:<4} dup {row['duplicates']:>4} unexp {row['unexpected']:>4}"
                  + (f" att {row['attachments_ok']}/{row['attachments_expected']} det {row['details_ok']}/{row['details_expected']}" if wf == 'W3' else "")
                  + f" complete={row['complete']} {row['secs']}s rejects={ {k: v for k, v in row['server_reasons'].items() if not k.startswith('ok')} }", flush=True)
    write_json(Path(a.out) / "stateful.json", dict(label=a.label, bin=a.bin, date=str(datetime.date.today()), viewstate=a.viewstate, updatepanel=a.updatepanel,
                                                   expire_after=a.expire_after, resume=a.resume, results=res))


if __name__ == "__main__":
    main()
