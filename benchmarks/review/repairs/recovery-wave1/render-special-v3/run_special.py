#!/usr/bin/env python3
"""Pinned rendered scroll/disclosure runs for cases 341 and 350."""
import asyncio,base64,hashlib,json,os,signal,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[5]; OUT=Path(__file__).resolve().parent
BIN=Path('/tmp/webfold-recovery-render-v3')
PIN=ROOT/'benchmarks/review/repairs/recovery-wave1/render-v3/build.json'
CONTRACTS=ROOT/'benchmarks/review/repairs/recovery-wave1/contracts.json'
FAQ_SELECTOR='.list-accordion .js-accordion__header[aria-controls][aria-expanded="false"]'
FAQ_FACTS=[
 'family-owned business since 1948',
 'Store Managers were promoted from within',
 'variety of flexible shifts and are willing to work around personal commitments including school schedules',
 'benefits packages for both full-time and part-time Associates',
 'private parties weddings picnics',
 'promoting from within and that training is our future',
 'application will be kept active for 60 days',
 'stores is responsible for making their own hiring decisions',
 'provide a reasonable accommodation',
 'visit our stores to ask a member of management about opportunities available',
]
def sha(b):return hashlib.sha256(b).hexdigest()
def desc(p):
 b=p.read_bytes();return {'path':p.relative_to(ROOT).as_posix(),'bytes':len(b),'sha256':sha(b)}
def parse(raw):
 try:
  x=json.loads(raw.decode('utf-8'))
  if isinstance(x,str):x=json.loads(x)
  return x,None
 except Exception as e:return None,f'{type(e).__name__}: {e}'
def bundle(s):
 chunks=[f'=== main document url={s.get("final_url","")} ===\n{s.get("html","")}\n']
 for i,f in enumerate(s.get('frames',[]) or []):
  chunks.append(f'=== frame {i} url={f.get("url","")} ===\n{f.get("html","")}\n')
 for i,d in enumerate(s.get('disclosures',[]) or []):
  chunks.append(f'=== disclosure {i} url={d.get("url","")} header_id={d.get("header_id","")} panel_id={d.get("panel_id","")} heading={d.get("heading","")} (html field contains ordered header then open-panel fragments) ===\n{d.get("html","")}\n')
 return ''.join(chunks)
async def run(case,sem,pin):
 cid=str(case['id']); d=OUT/'cases'/cid; d.mkdir(parents=True,exist_ok=True)
 if cid=='341':
  cmd=[str(BIN),'scrape',case['requested_url'],'--action-budget','17','--timeout','30','--render','--recovery-json','--screenshot','--scroll-document',
       '--wait-for','API-first integration','--wait-for','Audit ledger','--wait-for','How Datrics Fits Your Stack']
 elif cid=='350':
  cmd=[str(BIN),'scrape',case['requested_url'],'--action-budget','11','--timeout','30','--render','--recovery-json','--screenshot','--expand-disclosures',FAQ_SELECTOR]
  for fact in FAQ_FACTS:cmd.extend(['--wait-for',fact])
 else:raise ValueError(cid)
 async with sem:
  t=time.monotonic();proc=await asyncio.create_subprocess_exec(*cmd,stdout=asyncio.subprocess.PIPE,stderr=asyncio.subprocess.PIPE,start_new_session=True)
  try:raw,err=await asyncio.wait_for(proc.communicate(),45);code=proc.returncode;timed=False
  except asyncio.TimeoutError:os.killpg(proc.pid,signal.SIGKILL);raw,err=await proc.communicate();code=124;timed=True
 elapsed=round(time.monotonic()-t,3);(d/'cli.json').write_bytes(raw);(d/'stderr.txt').write_bytes(err)
 data,parse_error=parse(raw);snapshot=data.get('snapshot',{}) if isinstance(data,dict) else {};md=data.get('markdown','') if isinstance(data,dict) else ''
 if not isinstance(md,str):md='';parse_error=parse_error or 'markdown field is not a string'
 (d/'markdown.md').write_text(md,encoding='utf-8')
 body=bundle(snapshot) if isinstance(snapshot,dict) else ''
 (d/'rendered-source.txt').write_text(body,encoding='utf-8');(d/'observed-dom.txt').write_text(body,encoding='utf-8')
 disclosures=snapshot.get('disclosures',[]) if isinstance(snapshot,dict) else []
 (d/'disclosures.json').write_text(json.dumps(disclosures,ensure_ascii=False,indent=2)+'\n',encoding='utf-8')
 for i,item in enumerate(disclosures):
  (d/f'disclosure-{i:02}.html').write_text(item.get('html',''),encoding='utf-8')
 screenshot=None;encoded=snapshot.get('screenshot_png_base64') if isinstance(snapshot,dict) else None
 if encoded:
  try:(d/'screenshot.png').write_bytes(base64.b64decode(encoded,validate=True));screenshot=desc(d/'screenshot.png')
  except Exception as e:parse_error=parse_error or f'screenshot decode: {type(e).__name__}: {e}'
 row={'id':cid,'requested_url':case['requested_url'],'final_url':snapshot.get('final_url') if isinstance(snapshot,dict) else None,'command':cmd,'exit_code':code,'process_timeout':timed,'wall_seconds':elapsed,'binary_sha256':pin['binary']['sha256'],'binary_bytes':pin['binary']['bytes'],'source_set_sha256':pin['source']['source_set_sha256'],'source_archive_sha256':pin['source_archive_sha256'],'full_cli_json':desc(d/'cli.json'),'stdout_origin':'full_cli_json.markdown','stdout':desc(d/'markdown.md'),'stderr':desc(d/'stderr.txt'),'rendered_source':desc(d/'rendered-source.txt') if body else None,'observed_dom':desc(d/'observed-dom.txt') if body else None,'disclosures_json':desc(d/'disclosures.json'),'disclosure_html':[desc(d/f'disclosure-{i:02}.html') for i in range(len(disclosures))],'screenshot':screenshot,'snapshot_state':snapshot.get('state') if isinstance(snapshot,dict) else None,'snapshot_title':snapshot.get('title') if isinstance(snapshot,dict) else None,'http_status':snapshot.get('http_status') if isinstance(snapshot,dict) else None,'blockers':snapshot.get('blockers',[]) if isinstance(snapshot,dict) else [],'scroll_steps':snapshot.get('scroll_steps') if isinstance(snapshot,dict) else None,'disclosures_clicked':snapshot.get('disclosures_clicked') if isinstance(snapshot,dict) else None,'disclosure_count':len(disclosures),'disclosure_order':[{'index':i,'header_id':x.get('header_id'),'panel_id':x.get('panel_id'),'heading':x.get('heading'),'url':x.get('url'),'text_bytes':len(x.get('text','').encode()),'html_bytes':len(x.get('html','').encode())} for i,x in enumerate(disclosures)],'markdown_bytes':len(md.encode()),'parse_error':parse_error,'attempt_policy':'specified non-consent scroll / bounded disclosure expansion only'}
 (d/'receipt.json').write_text(json.dumps(row,ensure_ascii=False,indent=2)+'\n',encoding='utf-8')
 print(json.dumps({'id':cid,'state':row['snapshot_state'],'exit':code,'url':row['final_url'],'markdown_bytes':row['markdown_bytes'],'scroll_steps':row['scroll_steps'],'disclosures_clicked':row['disclosures_clicked'],'disclosure_count':row['disclosure_count'],'actions_remaining':data.get('actions_remaining') if isinstance(data,dict) else None,'wall':elapsed}),flush=True)
 return row
async def main():
 pin=json.loads(PIN.read_text());raw=BIN.read_bytes()
 if len(raw)!=pin['binary']['bytes'] or sha(raw)!=pin['binary']['sha256']:raise RuntimeError('pinned render-v3 binary mismatch')
 contracts=json.loads(CONTRACTS.read_text());cases={str(c['id']):c for c in contracts['cases']}
 if not {'341','350'}.issubset(cases):raise RuntimeError('expected contracts missing')
 tasks=[asyncio.create_task(run(cases[k],asyncio.Semaphore(2),pin)) for k in ('341','350')]
 rows=await asyncio.gather(*tasks)
 summary={'schema':1,'scope':'two specified new public render-v3 acquisitions; no semantic contract closure','max_browser_processes':2,'binary_sha256':pin['binary']['sha256'],'binary_bytes':pin['binary']['bytes'],'source_set_sha256':pin['source']['source_set_sha256'],'source_archive_sha256':pin['source_archive_sha256'],'cases':rows}
 (OUT/'results.json').write_text(json.dumps(summary,ensure_ascii=False,indent=2)+'\n')
 print('RUNS DONE',flush=True)
asyncio.run(main())
