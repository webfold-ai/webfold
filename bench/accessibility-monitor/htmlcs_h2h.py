#!/usr/bin/env python3
"""Compare exact technique observations on the shared local fixture corpus.
Reference results are not gold truth; report both independently against planted expectations."""
import argparse, json, pathlib, subprocess, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
ROOT=pathlib.Path(__file__).parent
CASES=json.loads((ROOT/"htmlcs-fixtures.json").read_text())
def html(row):
    return ('<!doctype html><html lang="en"><head><title>Accessibility technique fixture</title></head><body><main><h1>Fixture</h1>'+row["body"]+'</main></body></html>').encode()
def compare(binary,reference):
    by_id={r["id"]: r for r in reference["results"]}
    class Server(BaseHTTPRequestHandler):
        def do_GET(self):
            case=next((c for c in CASES if "/"+c["id"]==self.path),None)
            if case is None:self.send_error(404);return
            body=html(case);self.send_response(200);self.send_header("Content-Type","text/html");self.send_header("Content-Length",str(len(body)));self.end_headers();self.wfile.write(body)
        def log_message(self,*args):pass
    svr=ThreadingHTTPServer(("127.0.0.1",0),Server)
    thread=threading.Thread(target=svr.serve_forever,daemon=True);thread.start()
    result=[]
    try:
        for c in CASES:
            ref=by_id[c["id"]]
            if ref["expected"]!=c["expected"] or ref["technique"]!=c["code"]:raise ValueError("fixture mismatch")
            url=f"http://127.0.0.1:{svr.server_port}/{c['id']}"
            start=time.monotonic();native=None;status="not_measured"
            if binary:
                try:
                    p=subprocess.run([binary,url,"--desktop"],capture_output=True,timeout=90,check=True)
                    a=json.loads(p.stdout)
                    if a.get("url")!=url or a.get("technique_state")!="observed" or c["code"] not in a.get("technique_catalogue",[]):raise ValueError("missing native evidence")
                    native=any(x["id"]==c["code"] for x in a["technique_observations"]);status="measured"
                except (OSError,ValueError,subprocess.SubprocessError,KeyError):status="error"
            result.append({"id":c["id"],"expected":c["expected"],"reference":ref["observed"] if ref["stable"] else None,"native":native,"native_state":status,"native_cold_wall_ms":round((time.monotonic()-start)*1000,2) if binary else None})
    finally:svr.shutdown();svr.server_close();thread.join()
    return {"fixtures":len(result),"reference_matched":sum(x["reference"]==x["expected"] for x in result),"native_measured":sum(x["native_state"]=="measured" for x in result),"native_matched":sum(x["native"]==x["expected"] for x in result),"results":result,"timing_notice":"Reference in-page audit times and native cold-process times are not equivalent; no speedup inferred."}
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--binary",help="new native axe_dump benchmark build");p.add_argument("--reference",required=True,type=pathlib.Path);p.add_argument("--output",type=pathlib.Path,required=True);a=p.parse_args()
    r=compare(a.binary,json.loads(a.reference.read_text()))
    with a.output.open("x") as f:json.dump(r,f,indent=2);f.write("\n")
    print(json.dumps({k:v for k,v in r.items() if k!="results"},indent=2))
