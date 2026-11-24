#!/usr/bin/env python3
"""Two case-scoped retries against the immutable render-v2 binary."""
import asyncio,base64,hashlib,json,os,signal,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[5]; OUT=Path(__file__).resolve().parent
BIN=Path('/tmp/webfold-recovery-render-v2'); PIN=ROOT/'benchmarks/review/repairs/recovery-wave1/render-v2/build.json'
CASES={
 '865':('https://www.numomfg.com/materials/neoprene',['Neoprene','products'],['--include-aria-hidden','--include-form-text']),
 '107':('https://angels-inc.com/crowdfunding/',['Angels, Inc is a crowdfunding ecosystem','Entrepreneurs','Investors'],[]),
}
def sha(b):return hashlib.sha256(b).hexdigest()
def desc(p):
 b=p.read_bytes();return {'path':p.relative_to(ROOT).as_posix(),'bytes':len(b),'sha256':sha(b)}
def bundle(s):
 docs=[]
 if isinstance(s.get('html'),str):docs.append((str(s.get('final_url') or ''),s['html']))
 for f in s.get('frames',[]) or []:
  if isinstance(f,dict) and isinstance(f.get('html'),str) and isinstance(f.get('url'),str):docs.append((f['url'],f['html']))
 return ''.join(f'=== document {i} url={u} ===\n{h}\n' for i,(u,h) in enumerate(docs))
async def go(cid,sem,pin):
 url,waits,flags=CASES[cid];d=OUT/'cases'/cid;d.mkdir(parents=True,exist_ok=True)
 cmd=[str(BIN),'scrape',url,'--action-budget','3','--timeout','30','--render','--recovery-json','--screenshot']
 for w in waits:cmd += ['--wait-for',w]
 cmd += flags
 async with sem:
  t=time.monotonic();p=await asyncio.create_subprocess_exec(*cmd,stdout=asyncio.subprocess.PIPE,stderr=asyncio.subprocess.PIPE,start_new_session=True)
  try:out,err=await asyncio.wait_for(p.communicate(),45);code=p.returncode;timed=False
  except asyncio.TimeoutError:os.killpg(p.pid,signal.SIGKILL);out,err=await p.communicate();code=124;timed=True
 elapsed=round(time.monotonic()-t,3);(d/'cli.json').write_bytes(out);(d/'stderr.txt').write_bytes(err)
 data=None;parse=None
 try:
  data=json.loads(out.decode());
  if isinstance(data,str):data=json.loads(data)
 except Exception as e:parse=f'{type(e).__name__}: {e}'
 s=data.get('snapshot',{}) if isinstance(data,dict) else {};md=data.get('markdown','') if isinstance(data,dict) else ''
 if not isinstance(md,str):md='';parse=parse or 'markdown field not a string'
 b=bundle(s) if isinstance(s,dict) else ''
 (d/'markdown.md').write_text(md,encoding='utf-8');(d/'rendered-source.txt').write_text(b,encoding='utf-8');(d/'observed-dom.txt').write_text(b,encoding='utf-8')
 shot=None
 enc=s.get('screenshot_png_base64') if isinstance(s,dict) else None
 if enc:
  try:(d/'screenshot.png').write_bytes(base64.b64decode(enc,validate=True));shot=desc(d/'screenshot.png')
  except Exception as e:parse=parse or f'screenshot: {type(e).__name__}: {e}'
 receipt={'id':cid,'requested_url':url,'final_url':s.get('final_url') if isinstance(s,dict) else None,'command':cmd,'exit_code':code,'process_timeout':timed,'wall_seconds':elapsed,'binary_sha256':pin['binary']['sha256'],'source_set_sha256':pin['source']['source_set_sha256'],'source_archive_sha256':pin['source_archive_sha256'],'full_cli_json':desc(d/'cli.json'),'stdout':desc(d/'markdown.md'),'stderr':desc(d/'stderr.txt'),'rendered_source':desc(d/'rendered-source.txt') if b else None,'observed_dom':desc(d/'observed-dom.txt') if b else None,'screenshot':shot,'snapshot_state':s.get('state') if isinstance(s,dict) else None,'snapshot_title':s.get('title') if isinstance(s,dict) else None,'http_status':s.get('http_status') if isinstance(s,dict) else None,'blockers':s.get('blockers',[]) if isinstance(s,dict) else [],'frame_count':len(s.get('frames',[])) if isinstance(s,dict) else 0,'markdown_bytes':len(md.encode()),'parse_error':parse,'attempt_policy':'case-scoped retry; no interaction beyond specified wait/readiness and extractor policy flags'}
 (d/'receipt.json').write_text(json.dumps(receipt,indent=2,ensure_ascii=False)+'\n')
 print(json.dumps({'id':cid,'state':receipt['snapshot_state'],'url':receipt['final_url'],'bytes':receipt['markdown_bytes'],'exit':code,'wall':elapsed}),flush=True)
 return receipt
async def main():
 pin=json.loads(PIN.read_text()); raw=BIN.read_bytes()
 if len(raw)!=pin['binary']['bytes'] or sha(raw)!=pin['binary']['sha256']:raise RuntimeError('render-v2 executable pin mismatch')
 rows=await asyncio.gather(*(go(k,asyncio.Semaphore(2),pin) for k in CASES))
 # gather uses distinct semaphores; these tasks are exactly two, so max concurrency is two.
 result={'schema':1,'scope':'case-scoped rendered retries; not contract closure','binary_sha256':pin['binary']['sha256'],'source_set_sha256':pin['source']['source_set_sha256'],'source_archive_sha256':pin['source_archive_sha256'],'cases':rows}
 (OUT/'results.json').write_text(json.dumps(result,indent=2,ensure_ascii=False)+'\n')
 print('RETRIES DONE',flush=True)
if __name__=='__main__':asyncio.run(main())
