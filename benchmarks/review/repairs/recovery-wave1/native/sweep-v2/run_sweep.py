#!/usr/bin/env python3
import asyncio, hashlib, json, pathlib, shutil, sys, time
ROOT = pathlib.Path('/home/socol/Workspace/webfold')
HERE = pathlib.Path(__file__).resolve().parent
BINARY = HERE / 'bin/webfold'
FROZEN = ROOT / 'benchmarks/review/repairs/acquisition-pilot/cut/original58.json'
OUT = HERE / 'cases'
CONCURRENCY = 3
ACTION_BUDGET = 3
TIMEOUT_SECONDS = 20
PROCESS_DEADLINE_SECONDS = 45

def sha(data): return hashlib.sha256(data).hexdigest()
def desc(path, data): return {'path': str(path.relative_to(ROOT)), 'bytes': len(data), 'sha256': sha(data)}

async def one(row, sem):
    ident = str(row['id'])
    case = OUT / ident.zfill(4)
    case.mkdir(parents=True, exist_ok=True)
    url = row['url']
    command = [str(BINARY), 'scrape', url, '--action-budget', str(ACTION_BUDGET), '--timeout', str(TIMEOUT_SECONDS)]
    started = time.monotonic()
    timed_out = False
    async with sem:
        proc = await asyncio.create_subprocess_exec(*command, cwd=ROOT, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE)
        try:
            stdout, stderr = await asyncio.wait_for(proc.communicate(), timeout=PROCESS_DEADLINE_SECONDS)
            exit_code = proc.returncode
        except asyncio.TimeoutError:
            timed_out = True
            proc.kill()
            stdout, stderr = await proc.communicate()
            exit_code = proc.returncode
    wall = time.monotonic() - started
    (case / 'stdout.bin').write_bytes(stdout)
    (case / 'stderr.bin').write_bytes(stderr)
    body = stdout.decode('utf-8', errors='replace')
    title = next((line[3:].strip() for line in body.splitlines() if line.startswith('# ')), None)
    if not stdout.strip():
        assessment = {'class':'empty_output', 'counts_as_fresh_acquisition':False, 'basis':'no stdout body'}
    elif any(s in body.lower() for s in ('http error ', 'bad request', 'access denied', 'captcha', 'challenge', 'error 403', 'error 404', 'error 5')):
        assessment = {'class':'error_or_challenge_text', 'counts_as_fresh_acquisition':False, 'basis':'finite output contains an explicit error/challenge indicator'}
    else:
        assessment = {'class':'nonempty_unverified', 'counts_as_fresh_acquisition':False, 'basis':'nonempty output is not accepted without a requested-body contract check'}
    receipt = {
      'schema':1, 'id':ident, 'requested_url':url, 'command':command,
      'action_budget':ACTION_BUDGET, 'timeout_seconds':TIMEOUT_SECONDS,
      'process_deadline_seconds':PROCESS_DEADLINE_SECONDS, 'exit_code':exit_code,
      'process_timeout':timed_out, 'wall_seconds':round(wall,3),
      'stdout':desc(case/'stdout.bin',stdout), 'stderr':desc(case/'stderr.bin',stderr),
      'output_signal':{'nonempty':bool(stdout.strip()), 'bytes':len(stdout), 'title_like':title},
      'requested_content_assessment':assessment, 'final_url':None,
      'frozen_input':row.get('input'), 'previously_empty':row.get('previously_empty'),
      'source_review':row.get('source_review'), 'quality_grade':row.get('quality_grade')
    }
    (case/'receipt.json').write_text(json.dumps(receipt,indent=2)+'\n')
    print(json.dumps({'id':ident,'exit_code':exit_code,'bytes':len(stdout),'wall':round(wall,3),'class':assessment['class']}), flush=True)
    return receipt

async def main():
    frozen = json.loads(FROZEN.read_text())
    wanted = set(str(x) for x in frozen['remaining_empty_ids'])
    rows = [r for r in frozen['rows'] if str(r['id']) in wanted]
    assert len(rows)==len(wanted)==47, (len(rows),len(wanted))
    assert {str(r['id']) for r in rows}==wanted
    OUT.mkdir(parents=True,exist_ok=True)
    binary_start=sha(BINARY.read_bytes())
    sem=asyncio.Semaphore(CONCURRENCY)
    receipts=await asyncio.gather(*(one(r,sem) for r in rows))
    receipts.sort(key=lambda r:int(r['id']))
    frozen_after=json.loads(FROZEN.read_text())
    assert frozen_after['remaining_empty_ids']==frozen['remaining_empty_ids']
    source_before=json.loads((HERE/'source-before-build/source-identity.json').read_text())
    source_after=json.loads((HERE/'source-after-build/source-identity.json').read_text())
    binary_end=sha(BINARY.read_bytes())
    # The immutable copy must remain at the same identity used for every process.
    summary={
      'schema':1,'sweep':'default-native-frozen47-v2','concurrency':CONCURRENCY,
      'source_counters':{'original_frozen_total':frozen['original_count'],'original_frozen_empty_ids':len(wanted),'frozen_counter_changed':False,'new_fresh_attempts':len(receipts),'new_fresh_substantive_requested_body_cases':0,'fresh_attempts_do_not_close_original_frozen_counter':True},
      'counts':{'cases_expected':len(wanted),'cases_attempted':len(receipts),'exit_0':sum(r['exit_code']==0 for r in receipts),'exit_nonzero':sum(r['exit_code']!=0 for r in receipts),'process_timeouts':sum(r['process_timeout'] for r in receipts),'empty_stdout':sum(not r['output_signal']['nonempty'] for r in receipts),'nonempty_stdout':sum(r['output_signal']['nonempty'] for r in receipts),'substantive_requested_body':0,'final_url_emitted':0},
      'binary':{'path':str(BINARY.relative_to(ROOT)),'sha256_before_batch':binary_start,'sha256_after_batch':binary_end,'unchanged':binary_start==binary_end},
      'source':{'source_set_sha256_before_build':source_before['source_set_sha256'],'source_set_sha256_after_build':source_after['source_set_sha256'],'source_unchanged_across_build':source_before['source_set_sha256']==source_after['source_set_sha256'],'source_file_count':source_after['files'],'source_archive_before':source_before['archive'],'source_archive_after':source_after['archive']},
      'execution':{'command_shape':[str(BINARY.relative_to(ROOT)),'scrape','<exact frozen URL>','--action-budget','3','--timeout','20'],'receipt_count':len(receipts)},
      'receipts':receipts
    }
    (HERE/'summary.json').write_text(json.dumps(summary,indent=2)+'\n')

if __name__=='__main__': asyncio.run(main())
