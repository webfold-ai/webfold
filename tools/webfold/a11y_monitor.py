#!/usr/bin/env python3
"""Bounded native accessibility monitoring. Scheduling is provided by the fleet or Telos.
No external scanner, write-capable browser action, or private target is used."""
import argparse
import datetime as dt
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import time
import uuid
import urllib.request
import urllib.error
from urllib.parse import urlsplit, quote

PROFILE = "native-accessibility-v1"
CATALOGUE = pathlib.Path(__file__).resolve().parents[2] / "crates/webfold-seo/src/lighthouse/axe/rule_ids.json"
MAX = 32 * 1024 * 1024
STATES = ("passed", "failed", "incomplete", "inapplicable")
HOST = re.compile(r"(?=.{1,253}$)(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$")
def now(): return dt.datetime.now(dt.timezone.utc)
def ts(d): return d.isoformat(timespec="milliseconds").replace("+00:00","Z")
def digest(b): return hashlib.sha256(b).hexdigest()
def encode(v): return (json.dumps(v,sort_keys=True,separators=(",",":"))+"\n").encode()

def native_projection(report, host, device, ids, began):
    if report.get("runtimeError") or not str(report.get("lighthouseVersion","")).endswith("-webfold"):
        raise ValueError("not native successful report")
    if report.get("requestedUrl") != f"https://{host}/" or report.get("configSettings",{}).get("formFactor") != device:
        raise ValueError("target/profile mismatch")
    final=urlsplit(report.get("finalDisplayedUrl",""))
    if final.scheme!="https" or final.netloc!=host or final.username or final.password:
        raise ValueError("cross-origin result")
    when=dt.datetime.fromisoformat(report["fetchTime"].replace("Z","+00:00"))
    if not began-dt.timedelta(seconds=5)<=when<=now()+dt.timedelta(seconds=5):
        raise ValueError("stale or future report")
    a=report["webfoldAccessibility"]
    if a.get("schema")!="webfold-accessibility-v1" or a.get("state")!="complete" or a.get("catalogue")!="axe-core-4.14.0" or a.get("expectedRules")!=len(ids):
        raise ValueError("incomplete native evidence")
    rules=a["rules"]
    if len(rules)!=len(ids) or {r["id"] for r in rules}!=ids or any(r["state"] not in STATES for r in rules):
        raise ValueError("invalid rule denominator")
    score=report["categories"]["accessibility"]["score"]
    if type(score) not in (float,int) or not 0<=score<=1:
        raise ValueError("unscored")
    # No snippets, selectors, raw messages, private URL paths or contact data leave the private run.
    return {"state":"complete","score_bps":round(score*10000),"rule_counts":{s:sum(r["state"]==s for r in rules) for s in STATES},
            "failed_rule_ids":sorted(r["id"] for r in rules if r["state"]=="failed"),
            "incomplete_rule_ids":sorted(r["id"] for r in rules if r["state"]=="incomplete"),
            "engine":report["lighthouseVersion"],"webfold_version":str(report.get("webfoldVersion","unknown"))[:80],
            "observed_at":ts(when),"manual_wcag":"not_assessed"}

def collect(binary,host,device,ids,dir,run=subprocess.run):
    began=now(); tick=time.monotonic()
    step={"device":device,"state":"not_measured","started_at":ts(began)}
    try:
        p=run([binary,"lighthouse",f"https://{host}/","--form-factor",device,"--only-categories","accessibility","--output","json","--quiet"],
              capture_output=True,timeout=90,check=False,env={k:v for k,v in os.environ.items() if k in ("PATH","HOME","LANG","LC_ALL","TZ","SSL_CERT_FILE","SSL_CERT_DIR","XDG_CACHE_HOME","FONTCONFIG_PATH")})
        if p.returncode or len(p.stdout)>MAX:
            raise ValueError("native command failed")
        raw=p.stdout; path=dir/f"{device}.json"; path.write_bytes(raw); path.chmod(0o600)
        step.update(native_projection(json.loads(raw),host,device,ids,began))
        step["report_sha256"]=digest(raw)
        step["report_bytes"]=len(raw)
    except FileNotFoundError: step["reason"]="runner_missing"
    except subprocess.TimeoutExpired: step["state"]="timeout";step["reason"]="timeout"
    except (ValueError,KeyError,TypeError,OverflowError,OSError,AttributeError): step["state"]="failed";step["reason"]="invalid_or_failed_report"
    step["elapsed_ms"]=round((time.monotonic()-tick)*1000)
    step["finished_at"]=ts(now())
    return step

def receipt(binary, host, ids, root, run=subprocess.run):
    if not HOST.fullmatch(host): raise ValueError("invalid host")
    began=now(); day=began.date().isoformat(); rid=str(uuid.uuid4())
    directory=root/rid;directory.mkdir(mode=0o700)
    executable=shutil.which(binary)
    binary_sha=None
    if executable:
        with open(executable,"rb") as f:binary_sha=hashlib.file_digest(f,"sha256").hexdigest()
    steps=[collect(executable or binary,host,d,ids,directory,run) for d in ("mobile","desktop")]
    status="complete" if all(s["state"]=="complete" for s in steps) else ("partial" if any(s["state"]=="complete" for s in steps) else "unmeasured")
    row={"schema":PROFILE,"host":host,"slot":day,"run_id":rid,"profile":PROFILE,
         "started_at":ts(began),"finished_at":ts(now()),"state":status,"steps":steps,"binary_sha256":binary_sha,"wcag_conformance":"not_assessed"}
    data=encode(row);p=directory/"receipt.json";p.write_bytes(data);p.chmod(0o600)
    return row,directory

def cli(args, timeout=30):
    # Never echo stderr: provider errors may contain identifiers or credentials.
    p=subprocess.run(args,capture_output=True,timeout=timeout,check=False)
    return p

class S3:
    def __init__(self,bucket,endpoint):
        if not re.fullmatch(r"[a-z0-9][a-z0-9-]{1,61}[a-z0-9]",bucket): raise ValueError("invalid bucket")
        u=urlsplit(endpoint)
        if u.scheme!="https" or not re.fullmatch(r"[a-f0-9]{32}\.r2\.cloudflarestorage\.com",u.netloc) or u.path not in ("","/") or u.query or u.fragment: raise ValueError("invalid R2 endpoint")
        self.bucket,self.prefix=bucket,["aws","--endpoint-url",endpoint,"s3api"]
    def get(self,key,path):
        r=cli(self.prefix+["get-object","--bucket",self.bucket,"--key",key,str(path)])
        if r.returncode:
            if b"NoSuchKey" in r.stderr or b"(404)" in r.stderr: return None
            raise RuntimeError("R2 read failed")
        if path.stat().st_size>MAX: raise RuntimeError("R2 object too large")
        return path.read_bytes()
    def put_once(self,key,path):
        p=cli(self.prefix+["put-object","--bucket",self.bucket,"--key",key,"--body",str(path),"--if-none-match","*","--content-type","application/json"])
        if p.returncode and b"PreconditionFailed" not in p.stderr and b"(412)" not in p.stderr:
            raise RuntimeError("R2 write failed")
        copy=path.parent/("verify-"+uuid.uuid4().hex)
        try:
            if self.get(key,copy)!=path.read_bytes(): raise RuntimeError("R2 conflict or readback mismatch")
        finally:
            copy.unlink(missing_ok=True)

class Iota:
    """Existing authenticated iotaDB S3 face. Require a durable lake on the server.
    Content-addressed keys are immutable by convention; never store secrets in the payload."""
    def __init__(self,base,token):
        u=urlsplit(base)
        if u.scheme!="https" and not (u.scheme=="http" and u.hostname in ("127.0.0.1","localhost")): raise ValueError("use trusted HTTPS or loopback")
        if u.username or u.password or u.path not in ("","/") or u.query or u.fragment or not token: raise ValueError("invalid Iota binding")
        self.base,self.token=base.rstrip("/"),token
    def request(self,method,key,data=None):
        url=self.base+"/s3/webfold-accessibility/"+quote(key,safe="/")
        req=urllib.request.Request(url,data=data,method=method,headers={"Authorization":"Bearer "+self.token,"Content-Type":"application/json"})
        # urllib's default redirect handler is not used for credentialed requests.
        class NoRedirect(urllib.request.HTTPRedirectHandler):
            def redirect_request(self,*args,**kwargs): return None
        try:
            with urllib.request.build_opener(NoRedirect()).open(req,timeout=20) as r:
                b=r.read(MAX+1)
                if len(b)>MAX: raise RuntimeError("Iota response too large")
                return b
        except urllib.error.HTTPError as e:
            if method=="GET" and e.code==404:return None
            raise RuntimeError("Iota request failed") from None
    def persist(self,row):
        data=encode(row);key=digest(data)+".json"
        b=self.request("GET",key)
        if b is None:self.request("PUT",key,data)
        elif b!=data:raise RuntimeError("Iota digest conflict")
        if self.request("GET",key)!=data:raise RuntimeError("Iota readback mismatch")
        return key

def publish(row,directory,r2,iota):
    # Upload private raw artifacts first (never routed by Explorer). Validate before publishing summary.
    if any(s["state"]=="complete" for s in row["steps"]) and not re.fullmatch(r"[a-f0-9]{64}",row.get("binary_sha256") or ""):
        raise RuntimeError("measured receipt has no executable identity")
    if (directory/"receipt.json").read_bytes()!=encode(row):raise RuntimeError("receipt changed")

    for step in row["steps"]:
        if step["state"]=="complete":
            path=directory/(step["device"]+".json")
            if digest(path.read_bytes())!=step["report_sha256"]:raise RuntimeError("raw digest mismatch")
            r2.put_once("receipts/private/"+PROFILE+"/"+step["report_sha256"]+".json",path)
    iota.persist(row)
    r2.put_once(f"receipts/{PROFILE}/{row['host']}/{row['slot']}.json",directory/"receipt.json")

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--host",required=True,help="Explicitly approved public host, no path")
    parser.add_argument("--binary",default="webfold")
    parser.add_argument("--state-dir",type=pathlib.Path,required=True)
    parser.add_argument("--publish",action="store_true")
    parser.add_argument("--retry-run",help="Resume publication of local receipt without re-auditing")
    args=parser.parse_args()
    if not HOST.fullmatch(args.host):parser.error("invalid host")
    root=args.state_dir;root.mkdir(mode=0o700,parents=True,exist_ok=True)
    if root.stat().st_mode & 0o077:parser.error("state directory must be private (0700)")
    catalogue=json.loads(CATALOGUE.read_text());ids={x["id"] for x in catalogue["rules"]}
    if catalogue["count"]!=105 or len(ids)!=105:parser.error("incorrect rule catalogue")
    if args.publish:
        r2=S3(os.environ["WEBFOLD_AUDIT_R2_BUCKET"],os.environ["WEBFOLD_AUDIT_R2_ENDPOINT"])
        iota=Iota(os.environ["WEBFOLD_AUDIT_IOTA_URL"],os.environ["WEBFOLD_AUDIT_IOTA_TOKEN"])
    if args.retry_run:
        if not args.publish or not re.fullmatch(r"[a-f0-9-]{36}",args.retry_run):parser.error("invalid retry")
        directory=root/args.retry_run;row=json.loads((directory/"receipt.json").read_bytes())
        if row["host"]!=args.host or row["run_id"]!=args.retry_run or row["profile"]!=PROFILE:parser.error("retry identity mismatch")
    else:
        if args.publish:
            # A stable UTC day key prevents duplicate publication. An existing receipt skips execution.
            tmp=root/("check-"+uuid.uuid4().hex)
            try:
                old=r2.get(f"receipts/{PROFILE}/{args.host}/{now().date().isoformat()}.json",tmp)
                if old is not None:
                    row=json.loads(old)
                    if row.get("host")!=args.host or row.get("slot")!=now().date().isoformat() or row.get("profile")!=PROFILE:raise RuntimeError("stored receipt identity mismatch")
                    print(json.dumps({"state":"already_published","run_id":row["run_id"],"audit_state":row["state"]}))
                    return 0 if row["state"]=="complete" else 1
            finally:tmp.unlink(missing_ok=True)
        row,directory=receipt(args.binary,args.host,ids,root)
    if args.publish:publish(row,directory,r2,iota)
    print(json.dumps({"run_id":row["run_id"],"host":row["host"],"state":row["state"],"published":args.publish}))
    return 0 if row["state"]=="complete" else 1

if __name__=="__main__":raise SystemExit(main())
