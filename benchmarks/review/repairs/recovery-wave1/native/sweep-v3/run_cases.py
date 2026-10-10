#!/usr/bin/env python3
import asyncio, hashlib, json, pathlib, time
ROOT=pathlib.Path('/home/socol/Workspace/webfold')
OUT=ROOT/'benchmarks/review/repairs/recovery-wave1/native/sweep-v3'
BIN=pathlib.Path('/tmp/webfold-recovery-render-v2')
BUILD=ROOT/'benchmarks/review/repairs/recovery-wave1/render-v2/build.json'
TRACK=ROOT/'benchmarks/review/repairs/acquisition-pilot/cut/original58.json'
IDS=['738','742','938','977']
BUDGET=3
TIMEOUT=20
DEADLINE=45

def sha(b): return hashlib.sha256(b).hexdigest()
def desc(path,data): return {'path':str(path.relative_to(ROOT)),'bytes':len(data),'sha256':sha(data)}
async def run(row,sem):
    ident=str(row['id']); dest=OUT/'cases'/ident.zfill(4); dest.mkdir(parents=True,exist_ok=True)
    command=[str(BIN),'scrape',row['url'],'--action-budget',str(BUDGET),'--timeout',str(TIMEOUT)]
    start=time.monotonic(); timeout=False
    async with sem:
        proc=await asyncio.create_subprocess_exec(*command,cwd=ROOT,stdout=asyncio.subprocess.PIPE,stderr=asyncio.subprocess.PIPE)
        try:
            stdout,stderr=await asyncio.wait_for(proc.communicate(),DEADLINE); code=proc.returncode
        except asyncio.TimeoutError:
            timeout=True; proc.kill(); stdout,stderr=await proc.communicate(); code=proc.returncode
    wall=time.monotonic()-start
    (dest/'stdout.bin').write_bytes(stdout); (dest/'stderr.bin').write_bytes(stderr)
    body=stdout.decode('utf-8',errors='replace')
    low=body.lower()
    if not stdout.strip(): assessment={'class':'empty_output','counts_as_fresh_acquisition':False,'basis':'no stdout body'}
    elif any(t in low for t in ['http error ','bad request','access denied','captcha','challenge','error 403','error 404','error 5','acquisition action budget exhausted']):
        assessment={'class':'error_or_challenge_text','counts_as_fresh_acquisition':False,'basis':'finite output contains explicit error/challenge indicator'}
    elif ident=='977' and all(t in body for t in ['GET /transports/{uid}/','readTransport','lookup_field','RetrievedTransport','TransportMessage']):
        assessment={'class':'operation_markdown_without_source_body_receipts','counts_as_fresh_acquisition':False,'basis':'operation Markdown terms are present, but established http_native contract also requires the fetched page HTML and selected OpenAPI JSON source artifacts; default CLI exposes neither'}
    else:
        assessment={'class':'nonempty_unverified','counts_as_fresh_acquisition':False,'basis':'nonempty output lacks independently checked requested-body contract'}
    rec={'schema':1,'id':ident,'requested_url':row['url'],'final_url':None,'command':command,'action_budget':BUDGET,'timeout_seconds':TIMEOUT,'process_deadline_seconds':DEADLINE,'exit_code':code,'process_timeout':timeout,'wall_seconds':round(wall,3),'stdout':desc(dest/'stdout.bin',stdout),'stderr':desc(dest/'stderr.bin',stderr),'requested_content_assessment':assessment,'output_signal':{'nonempty':bool(stdout.strip()),'bytes':len(stdout),'title_like':next((l[2:].strip() for l in body.splitlines() if l.startswith('# ')),None)},'frozen_input':row.get('input'),'previously_empty':row.get('previously_empty'),'source_review':row.get('source_review')}
    (dest/'receipt.json').write_text(json.dumps(rec,indent=2)+'\n')
    print(json.dumps({'id':ident,'exit_code':code,'bytes':len(stdout),'class':assessment['class'],'wall_seconds':round(wall,3)}),flush=True)
    return rec
async def main():
    build=json.loads(BUILD.read_text()); binary_hash=sha(BIN.read_bytes())
    assert binary_hash==build['binary']['sha256']=='84989d8b4caa2b4ee77e66a944f11f68e2d3f5b62ab7a6bab1f085d8b75b7891'
    srczip=ROOT/'benchmarks/review/repairs/recovery-wave1/render-v2/sources.zip'
    assert sha(srczip.read_bytes())==build['source_archive_sha256']
    frozen=json.loads(TRACK.read_text()); wanted=set(IDS)
    rows=[r for r in frozen['rows'] if str(r['id']) in wanted]
    assert len(rows)==4 and {str(r['id']) for r in rows}==wanted
    sem=asyncio.Semaphore(3)
    receipts=await asyncio.gather(*(run(r,sem) for r in rows))
    receipts.sort(key=lambda r:int(r['id']))
    frozen_after=json.loads(TRACK.read_text()); assert frozen_after['remaining_empty_ids']==frozen['remaining_empty_ids']
    binary_hash_after=sha(BIN.read_bytes()); assert binary_hash_after==binary_hash
    body_counts=sum(r['requested_content_assessment']['counts_as_fresh_acquisition'] for r in receipts)
    summary={'schema':1,'sweep':'render-v2-default-native-four-case-followthrough','max_concurrency':3,'binary':{'path':str(BIN),'sha256_before':binary_hash,'sha256_after':binary_hash_after,'unchanged':binary_hash==binary_hash_after},'build_receipt':{'path':str(BUILD.relative_to(ROOT)),'binary_sha256':build['binary']['sha256'],'source_set_sha256':build['source']['source_set_sha256'],'source_archive_sha256':build['source_archive_sha256'],'source_git_revision':build['source']['git_revision']},'frozen_counter':{'original_count':frozen['original_count'],'remaining_empty_before':frozen['remaining_empty_count'],'remaining_empty_ids':len(frozen['remaining_empty_ids']),'unchanged':frozen_after['remaining_empty_ids']==frozen['remaining_empty_ids'],'new_attempts':4,'new_verified_requested_bodies':body_counts},'counts':{'attempted':len(receipts),'exit_0':sum(r['exit_code']==0 for r in receipts),'exit_nonzero':sum(r['exit_code']!=0 for r in receipts),'timeouts':sum(r['process_timeout'] for r in receipts),'nonempty':sum(r['output_signal']['nonempty'] for r in receipts),'verified_requested_bodies':body_counts},'receipts':receipts}
    (OUT/'summary.json').write_text(json.dumps(summary,indent=2)+'\n')
if __name__=='__main__': asyncio.run(main())
