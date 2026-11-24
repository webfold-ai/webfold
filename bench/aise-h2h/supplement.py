#!/usr/bin/env python3
"""Resource samples and isolated Orca live-terminal control. No private session reads."""
import argparse,json,os,pathlib,statistics,subprocess,time
from helpers import aise_ids
p=argparse.ArgumentParser();p.add_argument('--scratch',type=pathlib.Path,required=True);p.add_argument('--aise',required=True);p.add_argument('--webfold',required=True);p.add_argument('--orca-terminal',required=True);a=p.parse_args()
s=a.scratch.resolve();h=s/'home'
env=dict(os.environ,HOME=str(h),XDG_CONFIG_HOME=str(h/'config'),XDG_DATA_HOME=str(h/'data'),XDG_CACHE_HOME=str(h/'cache'),AI_SESSION_SEARCH_CONFIG=str(s/'aise.toml'),AI_SESSION_SEARCH_DATABASE=str(s/'aise.db'),AI_SESSION_SEARCH_CACHE_DIR=str(s/'aise-cache'),AI_SESSION_SEARCH_HARNESS_HOME=str(h),AI_SESSION_SEARCH_SKIP_RELEASE_NOTIFICATION='1',WEBFOLD_CACHE_DIR=str(s/'wf-cache'))
qs=json.loads((s/'queries.json').read_text());out={}
for name,cmd in [('webfold-cli',[a.webfold,'folder-search',str(s/'sessions')]),('aise-cli',[a.aise,'search'])]:
    rss=[]
    for q in qs[:10]:
        extra=['-n','10'] if name=='webfold-cli' else ['--limit','10','--format','json','--index-refresh','existing-only']
        r=subprocess.run(['/usr/bin/time','-f','H2H_MAXRSS_KB=%M',*cmd,q['q'],*extra],env=env,capture_output=True,text=True,check=True,timeout=30)
        rss.append(int(r.stderr.rsplit('H2H_MAXRSS_KB=',1)[-1].strip()))
    out[name]={'query_peak_rss_kib_median':statistics.median(rss),'samples':rss}
out['index_file_bytes']={'webfold':sum(f.stat().st_size for f in (s/'wf-cache').rglob('*') if f.is_file()),'aise_sqlite':(s/'aise.db').stat().st_size,'aise_wal':(s/'aise.db-wal').stat().st_size if (s/'aise.db-wal').exists() else 0}
sid='11111111-2222-4333-8444-000000000000'
cap={}
for name,cmd in [('list',[a.aise,'list','--format','json','--limit','0','--index-refresh','existing-only']),('user_messages',[a.aise,'messages','search','','--session-id','claude:'+sid,'--role','user','--all-results','--format','json','--index-refresh','existing-only'])]:
    r=subprocess.run(cmd,env=env,text=True,capture_output=True,timeout=30)
    obj=json.loads(r.stdout) if r.returncode==0 else None
    # Record schemas/counts only, never source text.
    cap[name]={'exit':r.returncode,'json_type':type(obj).__name__,'count':len(obj) if isinstance(obj,list) else len(obj.get('results', [])) if isinstance(obj,dict) else None,'keys':list(obj) if isinstance(obj,dict) else None}
    if name=='list': assert len(aise_ids(obj))==200
    if name=='user_messages': assert len(obj['results'])==5, cap[name]
out['aise_workflow_checks']=cap
# Orca uses its actual app identity, NOT the isolated aise HOME. Own synthetic terminal only.
rows=[]
for _ in range(7):
    t=time.perf_counter();r=subprocess.run(['orca-ide','terminal','read','--terminal',a.orca_terminal,'--limit','30','--json'],capture_output=True,text=True,check=True,timeout=20)
    ms=(time.perf_counter()-t)*1000
    obj=json.loads(r.stdout);lines=obj['result']['terminal']['tail']
    assert any('ORCA_AISE_SYNTHETIC_CANARY_117' in line for line in lines)
    assert not any('NONEXISTENT_ORCA_CANARY_9827461' in line for line in lines)
    rows.append(ms)
out['orca_live_read']={'p50_ms':statistics.median(rows),'samples_ms':rows,'positive_canary':True,'absent_canary':True,'not_comparable_to_ranked_search':True}
(s/'supplement.json').write_text(json.dumps(out,indent=2));print(json.dumps(out,indent=2))
