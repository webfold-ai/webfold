#!/usr/bin/env python3
"""Pinned rendered acquisition batch excluding the separately owned 39/295."""
from __future__ import annotations
import asyncio, base64, hashlib, json, os, signal, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
OUT = Path(__file__).resolve().parent
BINARY = Path('/tmp/webfold-recovery-render-v2')
CONTRACTS = ROOT / 'benchmarks/review/repairs/recovery-wave1/contracts.json'
PIN_FILE = ROOT / 'benchmarks/review/repairs/recovery-wave1/render-v2/build.json'
SKIP = {'39', '295'}
WAIT_TEXTS = {
 '155':['8 July 2021','No Change-log'], '457':['Energizing Smoothie','Preparation','watermelon'],
 '622':['Locust III','Description','Benefits'], '977':['readTransport','RetrievedTransport','/transports/'],
 '107':['クラウドファウンディング','投資家'], '232':['SSL-Zertifikate','HTTP/3'],
 '341':['AI Decision Engine','API-first integration'], '644':['Usage Monitoring','page-based plans'],
 '698':['World-Class Web3 Education','NFTs & Digital Ownership'], '738':['BrainLink Pro','新闻资讯'],
 '742':['HUD Income Limits','FY 2026'], '897':['Prevarian','HEALTHCARE REAL ESTATE','New Development'],
 '916':['Seamless Battery Circularity','Pioneering the future'],
}

def digest(b): return hashlib.sha256(b).hexdigest()
def desc(p):
 b=p.read_bytes(); return {'path':p.relative_to(ROOT).as_posix(),'bytes':len(b),'sha256':digest(b)}
def bundle(s):
 docs=[]
 if isinstance(s.get('html'),str): docs.append((str(s.get('final_url') or ''),s['html']))
 for f in s.get('frames',[]) or []:
  if isinstance(f,dict) and isinstance(f.get('html'),str) and isinstance(f.get('url'),str): docs.append((f['url'],f['html']))
 return ''.join(f'=== document {i} url={u} ===\n{h}\n' for i,(u,h) in enumerate(docs))
async def run(c,pin,sem):
 cid=str(c['id']); d=OUT/'cases'/cid.zfill(4); d.mkdir(parents=True,exist_ok=True)
 cmd=[str(BINARY),'scrape',c['requested_url'],'--action-budget','3','--timeout','30','--render','--recovery-json','--screenshot']
 for term in WAIT_TEXTS.get(cid,[]): cmd += ['--wait-for',term]
 async with sem:
  start=time.monotonic(); proc=await asyncio.create_subprocess_exec(*cmd,stdout=asyncio.subprocess.PIPE,stderr=asyncio.subprocess.PIPE,start_new_session=True)
  try: stdout,stderr=await asyncio.wait_for(proc.communicate(),45); code=proc.returncode; tout=False
  except asyncio.TimeoutError:
   os.killpg(proc.pid,signal.SIGKILL); stdout,stderr=await proc.communicate(); code=124; tout=True
 elapsed=round(time.monotonic()-start,3)
 (d/'cli.json').write_bytes(stdout); (d/'stderr.txt').write_bytes(stderr)
 payload=None; err=None
 try:
  payload=json.loads(stdout.decode('utf-8'))
  if isinstance(payload,str):payload=json.loads(payload)
  if not isinstance(payload,dict):raise TypeError('JSON root is not an object')
 except Exception as e: err=f'{type(e).__name__}: {e}'
 s=payload.get('snapshot',{}) if payload else {}; md=payload.get('markdown','') if payload else ''
 if not isinstance(md,str):md='';err=err or 'markdown is not a string'
 b=bundle(s) if isinstance(s,dict) else ''
 (d/'markdown.md').write_text(md,encoding='utf-8'); (d/'rendered-source.txt').write_text(b,encoding='utf-8'); (d/'observed-dom.txt').write_text(b,encoding='utf-8')
 shot=None
 enc=s.get('screenshot_png_base64') if isinstance(s,dict) else None
 if enc:
  try:(d/'screenshot.png').write_bytes(base64.b64decode(enc,validate=True));shot=desc(d/'screenshot.png')
  except Exception as e:err=err or f'screenshot decode: {type(e).__name__}: {e}'
 row={'id':cid,'requested_url':c['requested_url'],'final_url':s.get('final_url') if isinstance(s,dict) else None,'command':cmd,'exit_code':code,'process_timeout':tout,'wall_seconds':elapsed,'binary_sha256':pin['binary']['sha256'],'source_set_sha256':pin['source']['source_set_sha256'],'source_archive_sha256':pin['source_archive_sha256'],'stdout_origin':'full_cli_json.markdown','full_cli_json':desc(d/'cli.json'),'stdout':desc(d/'markdown.md'),'stderr':desc(d/'stderr.txt'),'rendered_source':desc(d/'rendered-source.txt') if b else None,'observed_dom':desc(d/'observed-dom.txt') if b else None,'screenshot':shot,'snapshot_state':s.get('state') if isinstance(s,dict) else None,'snapshot_title':s.get('title') if isinstance(s,dict) else None,'http_status':s.get('http_status') if isinstance(s,dict) else None,'blockers':s.get('blockers',[]) if isinstance(s,dict) else [],'markdown_bytes':len(md.encode()),'frame_count':len(s.get('frames',[])) if isinstance(s,dict) else 0,'parse_error':err,'attempt_policy':'default rendered acquisition'}
 (d/'receipt.json').write_text(json.dumps(row,indent=2,ensure_ascii=False)+'\n',encoding='utf-8')
 print(json.dumps({'id':cid,'exit_code':code,'state':row['snapshot_state'],'url':row['final_url'],'markdown_bytes':row['markdown_bytes'],'wall':elapsed}),flush=True)
 return row
async def main():
 contracts=json.loads(CONTRACTS.read_text());pin=json.loads(PIN_FILE.read_text())
 raw=BINARY.read_bytes()
 if len(raw)!=pin['binary']['bytes'] or digest(raw)!=pin['binary']['sha256']:raise RuntimeError('pinned binary mismatch')
 cases=[c for c in contracts['cases'] if str(c['id']) not in SKIP]
 if len(cases)!=45:raise RuntimeError(f'expected 45, got {len(cases)}')
 sem=asyncio.Semaphore(2); rows=[]
 for task in asyncio.as_completed([asyncio.create_task(run(c,pin,sem)) for c in cases]):
  row=await task;rows.append(row)
  result={'schema':1,'scope':'remaining45 rendered acquisitions; 39 and 295 owned elsewhere; semantic closure pending core validator','count':45,'excluded':['39','295'],'action_budget':3,'timeout_seconds':30,'max_browser_processes':2,'pin':{'binary_sha256':pin['binary']['sha256'],'source_set_sha256':pin['source']['source_set_sha256'],'source_archive_sha256':pin['source_archive_sha256']},'cases':sorted(rows,key=lambda x:int(x['id']))}
  (OUT/'results.json').write_text(json.dumps(result,indent=2,ensure_ascii=False)+'\n',encoding='utf-8')
 print('BATCH DONE',len(rows),flush=True)
if __name__=='__main__':asyncio.run(main())
