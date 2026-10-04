#!/usr/bin/env python3
"""Retry 350 with exact contiguous text fragments present in its captured panels."""
import asyncio,base64,hashlib,json,os,signal,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[5];OUT=Path(__file__).resolve().parent/'cases/350/attempts/visible-fact-waits'
BIN=Path('/tmp/webfold-recovery-render-v3');PIN=ROOT/'benchmarks/review/repairs/recovery-wave1/render-v3/build.json'
CONTRACTS=ROOT/'benchmarks/review/repairs/recovery-wave1/contracts.json';URL='https://www.in-n-out.com/employment/cookout/faqs'
SELECTOR='.list-accordion .js-accordion__header[aria-controls][aria-expanded="false"]'
FACTS=['family-owned business since 1948','all of our Store Managers were promoted from within','Our stores offer a variety of flexible shifts','benefits packages for both full-time and','private parties, weddings, picnics','promoting from within and that training is our future','kept active for 60 days','Each of our stores is responsible for making their own hiring decisions','provide a reasonable accommodation','visit our stores to ask a member of management about opportunities available']
def sha(b):return hashlib.sha256(b).hexdigest()
def desc(p):
 b=p.read_bytes();return {'path':p.relative_to(ROOT).as_posix(),'bytes':len(b),'sha256':sha(b)}
def bundle(s):
 out=[f'=== main document url={s.get("final_url","")} ===\n{s.get("html","")}\n']
 for i,f in enumerate(s.get('frames',[]) or []):out.append(f'=== frame {i} url={f.get("url","")} ===\n{f.get("html","")}\n')
 for i,x in enumerate(s.get('disclosures',[]) or []):out.append(f'=== disclosure {i} url={x.get("url","")} header_id={x.get("header_id","")} panel_id={x.get("panel_id","")} heading={x.get("heading","")} (html field is ordered header then open-panel fragments) ===\n{x.get("html","")}\n')
 return ''.join(out)
async def main():
 pin=json.loads(PIN.read_text());b=BIN.read_bytes()
 if len(b)!=pin['binary']['bytes'] or sha(b)!=pin['binary']['sha256']:raise RuntimeError('pinned binary mismatch')
 c=next(c for c in json.loads(CONTRACTS.read_text())['cases'] if c['id']=='350')
 cmd=[str(BIN),'scrape',URL,'--action-budget','11','--timeout','30','--render','--recovery-json','--screenshot','--expand-disclosures',SELECTOR]
 for fact in FACTS:cmd.extend(['--wait-for',fact])
 OUT.mkdir(parents=True,exist_ok=True);t=time.monotonic();p=await asyncio.create_subprocess_exec(*cmd,stdout=asyncio.subprocess.PIPE,stderr=asyncio.subprocess.PIPE,start_new_session=True)
 try:raw,err=await asyncio.wait_for(p.communicate(),45);code=p.returncode;timed=False
 except asyncio.TimeoutError:os.killpg(p.pid,signal.SIGKILL);raw,err=await p.communicate();code=124;timed=True
 (OUT/'cli.json').write_bytes(raw);(OUT/'stderr.txt').write_bytes(err);parse=None
 try:data=json.loads(raw.decode('utf-8'));data=json.loads(data) if isinstance(data,str) else data
 except Exception as e:data=None;parse=f'{type(e).__name__}: {e}'
 s=data.get('snapshot',{}) if isinstance(data,dict) else {};md=data.get('markdown','') if isinstance(data,dict) else ''
 if not isinstance(md,str):md='';parse=parse or 'markdown field is not a string'
 (OUT/'markdown.md').write_text(md,encoding='utf-8');body=bundle(s) if isinstance(s,dict) else ''
 (OUT/'rendered-source.txt').write_text(body,encoding='utf-8');(OUT/'observed-dom.txt').write_text(body,encoding='utf-8')
 dis=s.get('disclosures',[]) if isinstance(s,dict) else [];(OUT/'disclosures.json').write_text(json.dumps(dis,ensure_ascii=False,indent=2)+'\n')
 for i,d in enumerate(dis):(OUT/f'disclosure-{i:02}.html').write_text(d.get('html',''),encoding='utf-8')
 shot=None;enc=s.get('screenshot_png_base64') if isinstance(s,dict) else None
 if enc:
  try:(OUT/'screenshot.png').write_bytes(base64.b64decode(enc,validate=True));shot=desc(OUT/'screenshot.png')
  except Exception as e:parse=parse or f'screenshot decode: {type(e).__name__}: {e}'
 row={'id':'350','requested_url':URL,'final_url':s.get('final_url') if isinstance(s,dict) else None,'command':cmd,'exit_code':code,'process_timeout':timed,'wall_seconds':round(time.monotonic()-t,3),'binary_sha256':pin['binary']['sha256'],'binary_bytes':pin['binary']['bytes'],'source_set_sha256':pin['source']['source_set_sha256'],'source_archive_sha256':pin['source_archive_sha256'],'full_cli_json':desc(OUT/'cli.json'),'stdout':desc(OUT/'markdown.md'),'stderr':desc(OUT/'stderr.txt'),'rendered_source':desc(OUT/'rendered-source.txt') if body else None,'observed_dom':desc(OUT/'observed-dom.txt') if body else None,'disclosures_json':desc(OUT/'disclosures.json'),'disclosure_html':[desc(OUT/f'disclosure-{i:02}.html') for i in range(len(dis))],'screenshot':shot,'snapshot_state':s.get('state') if isinstance(s,dict) else None,'snapshot_title':s.get('title') if isinstance(s,dict) else None,'http_status':s.get('http_status') if isinstance(s,dict) else None,'blockers':s.get('blockers',[]) if isinstance(s,dict) else [],'scroll_steps':s.get('scroll_steps') if isinstance(s,dict) else None,'disclosures_clicked':s.get('disclosures_clicked') if isinstance(s,dict) else None,'disclosure_count':len(dis),'disclosure_order':[{'index':i,'header_id':x.get('header_id'),'panel_id':x.get('panel_id'),'heading':x.get('heading'),'url':x.get('url'),'text_bytes':len(x.get('text','').encode()),'html_bytes':len(x.get('html','').encode())} for i,x in enumerate(dis)],'actions_remaining':data.get('actions_remaining') if isinstance(data,dict) else None,'markdown_bytes':len(md.encode()),'parse_error':parse,'attempt_policy':'case-scoped FAQ disclosure expansion with contiguous wait phrases from captured visible panel text; no consent/navigation/arbitrary interactions'}
 (OUT/'receipt.json').write_text(json.dumps(row,ensure_ascii=False,indent=2)+'\n')
 print(json.dumps({'state':row['snapshot_state'],'exit':code,'wall':row['wall_seconds'],'markdown_bytes':row['markdown_bytes'],'disclosures':row['disclosure_count'],'clicked':row['disclosures_clicked'],'actions_remaining':row['actions_remaining']}))
asyncio.run(main())
