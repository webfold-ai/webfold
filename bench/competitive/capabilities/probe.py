#!/usr/bin/env python3
"""Functional capability evidence only. These checks do not produce speed claims."""
import datetime, hashlib, http.server, importlib.util, json, os, pathlib
import socket, subprocess, sys, threading, time
import websocket

ROOT=pathlib.Path(__file__).resolve().parent
PROJECTS=pathlib.Path(os.environ.get('PTYKTOS_PROJECTS','/home/ctown/projects'))
WEB=pathlib.Path(os.environ.get('WEBFOLD_BIN',str(PROJECTS/'.agent-work/cargo-target/release/webfold')))
MCP=pathlib.Path(os.environ.get('WEBFOLD_MCP_BIN',str(PROJECTS/'.agent-work/cargo-target/release/webfold-mcp')))
helper=PROJECTS/'bench/webfold/scripts/mcp-smoke.py'
spec=importlib.util.spec_from_file_location('smoke',helper);mod=importlib.util.module_from_spec(spec);spec.loader.exec_module(mod)
stamp=datetime.datetime.now(datetime.timezone.utc).strftime('%Y%m%dT%H%M%SZ')
folder=ROOT/'results'/stamp;folder.mkdir(parents=True,exist_ok=True)
checks=[]
client=mod.Mcp(str(MCP),15)
try:
    client.request('initialize',{'protocolVersion':'2025-03-26','capabilities':{},'clientInfo':{'name':'competitive-conformance','version':'1'}})
    client.notify('notifications/initialized')
    tools=client.request('tools/list')['tools'];names={t['name'] for t in tools}
    (folder/'tools.json').write_text(json.dumps(tools,indent=2)+'\n')
    for name in ['webfold_fetch_json','webfold_headless','webfold_search_json','webfold_social_search','webfold_pdf','extract_structured','sitemap_map','crawl_start']:
        checks.append({'case':'mcp:'+name,'status':'EXPOSED' if name in names else 'NOT_EXPOSED','boundary':'Tool presence only; correctness and service readiness require separate checks.'})
finally:client.close()

with socket.socket() as sock:sock.bind(('127.0.0.1',0));port=sock.getsockname()[1]
log=(folder/'cdp.log').open('w')
proc=subprocess.Popen([str(WEB),'headless','serve',str(port)],stdin=subprocess.DEVNULL,stdout=log,stderr=subprocess.STDOUT)
ws=None
try:
    deadline=time.monotonic()+10
    while time.monotonic()<deadline:
        if proc.poll() is not None:raise RuntimeError('CDP process exited; see cdp.log')
        try:
            with socket.create_connection(('127.0.0.1',port),timeout=.2):break
        except OSError:time.sleep(.1)
    ws=websocket.create_connection(f'ws://127.0.0.1:{port}',timeout=5,http_proxy_host=None)
    for i,method in enumerate(['Browser.getVersion','Page.printToPDF','Page.captureScreenshot'],1):
        ws.send(json.dumps({'id':i,'method':method,'params':{}}))
        while True:
            response=json.loads(ws.recv())
            if response.get('id')==i:break
        (folder/(method+'.json')).write_text(json.dumps(response,indent=2)+'\n')
        checks.append({'case':'cdp:'+method,'status':'UNSUPPORTED' if response.get('error',{}).get('code')==-32601 else 'ERROR' if 'error' in response else 'RESPONDED','response':response,'boundary':'Functional protocol result; no rendering-quality or speed claim.'})
except Exception as e:checks.append({'case':'cdp:connection','status':'BLOCKED','reason':str(e)})
finally:
    if ws:ws.close()
    proc.terminate()
    try:proc.wait(timeout=3)
    except subprocess.TimeoutExpired:proc.kill();proc.wait()
    log.close()

summary={'track':'T8','kind':'WEBFOLD_CAPABILITY_BASELINE','utc':stamp,'source_label':'existing dirty Fold build; standalone dependency build remains blocked','binary_sha256':{str(p):hashlib.sha256(p.read_bytes()).hexdigest() for p in [WEB,MCP]},'checks':checks,'performance':'UNMEASURED','monetary_cost':'UNMEASURED'}
(folder/'summary.json').write_text(json.dumps(summary,indent=2)+'\n')
(ROOT/'summary.json').write_text(json.dumps(summary,indent=2)+'\n')
for r in checks:print(r['case'],r['status'])
print('Evidence:',folder)
