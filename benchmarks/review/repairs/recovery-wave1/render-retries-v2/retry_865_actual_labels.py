#!/usr/bin/env python3
import asyncio,base64,hashlib,json,os,signal,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[5];OUT=Path(__file__).resolve().parent/'cases/865/attempts/actual-label-readiness'
BIN=Path('/tmp/webfold-recovery-render-v2');PIN=ROOT/'benchmarks/review/repairs/recovery-wave1/render-v2/build.json'
URL='https://www.numomfg.com/materials/neoprene'
CMD=[str(BIN),'scrape',URL,'--action-budget','3','--timeout','30','--render','--recovery-json','--screenshot','--wait-for','Neoprene','--wait-for','KOLDER KADDY 4CP NEOPRENE','--wait-for','$2.15','--include-aria-hidden','--include-form-text']
def sha(b):return hashlib.sha256(b).hexdigest()
def desc(p):
 b=p.read_bytes();return {'path':p.relative_to(ROOT).as_posix(),'bytes':len(b),'sha256':sha(b)}
def bundle(s):
 ds=[]
 if isinstance(s.get('html'),str):ds.append((str(s.get('final_url') or ''),s['html']))
 for f in s.get('frames',[]) or []:
  if isinstance(f,dict) and isinstance(f.get('html'),str) and isinstance(f.get('url'),str):ds.append((f['url'],f['html']))
 return ''.join(f'=== document {i} url={u} ===\n{h}\n' for i,(u,h) in enumerate(ds))
async def main():
 pin=json.loads(PIN.read_text()); b=BIN.read_bytes()
 if len(b)!=pin['binary']['bytes'] or sha(b)!=pin['binary']['sha256']:raise RuntimeError('pinned executable mismatch')
 OUT.mkdir(parents=True,exist_ok=True);start=time.monotonic()
 p=await asyncio.create_subprocess_exec(*CMD,stdout=asyncio.subprocess.PIPE,stderr=asyncio.subprocess.PIPE,start_new_session=True)
 try:raw,err=await asyncio.wait_for(p.communicate(),45);code=p.returncode;timed=False
 except asyncio.TimeoutError:os.killpg(p.pid,signal.SIGKILL);raw,err=await p.communicate();code=124;timed=True
 (OUT/'cli.json').write_bytes(raw);(OUT/'stderr.txt').write_bytes(err)
 data=None;parse=None
 try:data=json.loads(raw.decode());data=json.loads(data) if isinstance(data,str) else data
 except Exception as e:parse=f'{type(e).__name__}: {e}'
 s=data.get('snapshot',{}) if isinstance(data,dict) else {};md=data.get('markdown','') if isinstance(data,dict) else ''
 if not isinstance(md,str):md='';parse=parse or 'markdown field is not a string'
 bun=bundle(s) if isinstance(s,dict) else ''
 (OUT/'markdown.md').write_text(md,encoding='utf8');(OUT/'rendered-source.txt').write_text(bun,encoding='utf8');(OUT/'observed-dom.txt').write_text(bun,encoding='utf8')
 shot=None;enc=s.get('screenshot_png_base64') if isinstance(s,dict) else None
 if enc:
  try:(OUT/'screenshot.png').write_bytes(base64.b64decode(enc,validate=True));shot=desc(OUT/'screenshot.png')
  except Exception as e:parse=parse or f'screenshot decode: {type(e).__name__}: {e}'
 row={'id':'865','requested_url':URL,'final_url':s.get('final_url') if isinstance(s,dict) else None,'command':CMD,'exit_code':code,'process_timeout':timed,'wall_seconds':round(time.monotonic()-start,3),'binary_sha256':pin['binary']['sha256'],'source_set_sha256':pin['source']['source_set_sha256'],'source_archive_sha256':pin['source_archive_sha256'],'full_cli_json':desc(OUT/'cli.json'),'stdout':desc(OUT/'markdown.md'),'stderr':desc(OUT/'stderr.txt'),'rendered_source':desc(OUT/'rendered-source.txt') if bun else None,'observed_dom':desc(OUT/'observed-dom.txt') if bun else None,'screenshot':shot,'snapshot_state':s.get('state') if isinstance(s,dict) else None,'snapshot_title':s.get('title') if isinstance(s,dict) else None,'http_status':s.get('http_status') if isinstance(s,dict) else None,'blockers':s.get('blockers',[]) if isinstance(s,dict) else [],'frame_count':len(s.get('frames',[])) if isinstance(s,dict) else 0,'markdown_bytes':len(md.encode()),'snapshot_text_bytes':len(s.get('text','').encode()) if isinstance(s,dict) and isinstance(s.get('text'),str) else 0,'parse_error':parse,'attempt_policy':'exact current-page wait labels; ARIA-hidden/form-text extraction opt-ins; no interaction or consent dismissal'}
 (OUT/'receipt.json').write_text(json.dumps(row,indent=2,ensure_ascii=False)+'\n')
 print(json.dumps({'state':row['snapshot_state'],'exit':code,'wall':row['wall_seconds'],'markdown_bytes':row['markdown_bytes'],'snapshot_text_bytes':row['snapshot_text_bytes'],'url':row['final_url']}))
asyncio.run(main())
