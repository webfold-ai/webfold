from pathlib import Path
import subprocess,json,hashlib,statistics,socket,time
rows=[]
for profile in ['debug','release']:
    for round in range(5):
        order=['baseline','candidate'] if round%2==0 else ['candidate','baseline']
        for arm in order:
            exe=f'/tmp/webfold-frame-measure-{profile}' if arm=='baseline' else f'/tmp/webfold-frame-measure-final-{profile}'
            before=Path('/proc/loadavg').read_text().strip()
            begin=time.time(); out=subprocess.run(['taskset','-c','8',exe],capture_output=True,text=True,check=True,timeout=30)
            samples=[]
            for line in out.stdout.splitlines():
                samples.append({k:int(v) for k,v in (x.split('=') for x in line.split())})
            assert all(s['five_bytes']==5000054 and s['blocks']==1 and s['output_bytes']==2037085 for s in samples)
            rows.append(dict(profile=profile,round=round,arm=arm,command=['taskset','-c','8',exe],binary_sha256=hashlib.sha256(Path(exe).read_bytes()).hexdigest(),start_unix=begin,elapsed=time.time()-begin,load_before=before,load_after=Path('/proc/loadavg').read_text().strip(),samples=samples,stdout=out.stdout))
summary={}
for profile in ['debug','release']:
    summary[profile]={}
    for arm in ['baseline','candidate']:
        rs=[r for r in rows if r['profile']==profile and r['arm']==arm]
        meds=[statistics.median(s['retry_us'] for s in r['samples']) for r in rs]
        summary[profile][arm]={'five_round_retry_medians_us':meds,'median_us':statistics.median(meds)}
receipt={'host':socket.gethostname(),'cpu':'Intel Core i9-14900KF','cpu_affinity':8,'workload':'same repetitive 1 MB and 5 MB table rows as focused stress test; conversion only','runs':rows,'summary':summary,'limits':'CPU affinity is not exclusive; observed load retained; no overall parser speed claim','runner_sha256':hashlib.sha256(Path('/tmp/webfold-frame-measure.rs').read_bytes()).hexdigest()}
Path('/tmp/webfold-frame-matched.json').write_text(json.dumps(receipt,indent=2)+'\n')
print(json.dumps(summary,indent=2))
