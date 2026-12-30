#!/usr/bin/env python3
"""Cloudflare Browser Run /crawl H2H arm; only a bounded, owned public fixture.
No network calls on import. Run separately for static and rendered modes.
"""
import argparse
import hashlib
import json
import os
import re
import time
from pathlib import Path
from urllib.parse import urlencode, urlsplit
from urllib.request import Request, build_opener, HTTPRedirectHandler

class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None

def origin(url):
    u = urlsplit(url)
    if u.scheme != "https" or not u.hostname or u.username or u.password or u.query or u.fragment:
        raise ValueError("fixture must be a plain public HTTPS URL")
    return u.netloc

def validate_manifest(m):
    seed=m["seed"]
    pages=m["pages"]
    host=origin(seed)
    if not isinstance(pages,dict) or not 1 <= len(pages) <= 50:
        raise ValueError("1..50 fixture pages required")
    if seed not in pages or not urlsplit(seed).path.endswith("/"):
        raise ValueError("seed must be a page and a trailing-slash fixture directory")
    if any(origin(url)!=host or not urlsplit(url).path.startswith(urlsplit(seed).path)
           or not isinstance(marker,str) or not marker for url,marker in pages.items()):
        raise ValueError("pages must be under the exact seed directory with nonempty markers")
    return seed,pages

def score(records,pages):
    returned={}
    for r in records:
        returned.setdefault(r.get("url"),[]).append(r)
    correct=0
    failures={}
    for url,marker in pages.items():
        rs=returned.get(url,[])
        if len(rs)==1 and rs[0].get("status")=="completed" and rs[0].get("outcome")=="success" and marker in (rs[0].get("markdown") or ""):
            correct+=1
        else: failures[url]=[r.get("status") for r in rs] or ["missing"]
    unexpected=sorted(str(u) for u in returned if u not in pages)
    return {"expected":len(pages),"correct":correct,"failures":failures,"unexpected":unexpected}

def run(a):
    raw=Path(a.manifest).read_bytes()
    seed,pages=validate_manifest(json.loads(raw))
    if not a.confirm_owned_fixture:
        raise ValueError("explicit owned fixture and usage approval required")
    account=os.environ["CF_ACCOUNT_ID"]
    token=os.environ["CF_BROWSER_RUN_TOKEN"]
    if not re.fullmatch(r"[a-fA-F0-9]{32}",account) or not token:
        raise ValueError("invalid credentials configuration")
    base=f"https://api.cloudflare.com/client/v4/accounts/{account}/browser-run/crawl"
    opener=build_opener(NoRedirect())
    start=time.monotonic()
    deadline=start+a.deadline
    receipt={"source":"Cloudflare Browser Run /crawl","render":a.render=="true",
             "manifest_sha256":hashlib.sha256(raw).hexdigest(),"expected":len(pages),
             "status":"submission_unknown","browser_seconds":None,"job_id":None}
    out=Path(a.out)
    def save():
        temp=out/"receipt.tmp"; temp.write_text(json.dumps(receipt,indent=2)); temp.replace(out/"receipt.json")
    def call(suffix="", body=None):
        remaining=deadline-time.monotonic()
        if remaining<=0: raise TimeoutError("deadline")
        req=Request(base+suffix, data=None if body is None else json.dumps(body).encode(),
                    headers={"Authorization":"Bearer "+token,"Content-Type":"application/json"})
        with opener.open(req,timeout=min(remaining,30)) as r: payload=json.load(r)
        if payload.get("success") is not True: raise RuntimeError("API refused request")
        return payload["result"]
    out.mkdir()
    save()
    try:
        job=call(body={"url":seed,"limit":len(pages),"depth":a.depth,"render":a.render=="true",
                       "formats":["markdown"],"source":"links","maxAge":0,
                       "options":{"includeExternalLinks":False,"includeSubdomains":False,
                                  "includePatterns":[seed+"*"]}})
        if not isinstance(job,str) or not re.fullmatch(r"[A-Za-z0-9-]+",job):
            raise RuntimeError("invalid returned job identity")
        receipt.update(job_id=job,status="running"); save()
        while True:
            state=call("/"+job+"?limit=1")
            receipt["status"]=state["status"]; save()
            if state["status"]!="running": break
            time.sleep(min(2,max(0,deadline-time.monotonic())))
        records=[]; cursors=set(); cursor=None
        while True:
            state=call("/"+job+("?" + urlencode({"cursor":cursor}) if cursor is not None else ""))
            records.extend(state.get("records",[]))
            receipt["browser_seconds"]=state.get("browserSecondsUsed")
            cursor=state.get("cursor")
            if cursor is None: break
            if str(cursor) in cursors or len(cursors)>=50: raise RuntimeError("pagination did not terminate")
            cursors.add(str(cursor))
        receipt.update(score(records,pages))
        receipt["wall_s"]=time.monotonic()-start
        receipt["success"]=receipt["status"]=="completed" and receipt["correct"]==len(pages) and not receipt["unexpected"]
        save()
        return 0 if receipt["success"] else 1
    except Exception as exc:
        # No automatic resubmission: remote work may still exist; reconcile via job ID.
        receipt.update(error_type=type(exc).__name__,wall_s=time.monotonic()-start,success=False)
        save()
        return 1

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--manifest",required=True); p.add_argument("--out",required=True)
    p.add_argument("--render",required=True,choices=["true","false"])
    p.add_argument("--depth",type=int,default=2,choices=range(1,4))
    p.add_argument("--deadline",type=int,default=300,choices=range(1,901))
    p.add_argument("--confirm-owned-fixture",action="store_true")
    raise SystemExit(run(p.parse_args()))
