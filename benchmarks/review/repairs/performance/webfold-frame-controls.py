from pathlib import Path
import fcntl,subprocess,json,hashlib
root=Path('/home/socol/Workspace/webfold'); rows=[]
faults=[
 ('ascii-lowercase','src/html_extract.rs','push_byte(byte.to_ascii_lowercase(),','push_byte(byte,',['cargo','test','--locked','--lib','signature_review','--','--nocapture']),
 ('uppercase-base-prefix','src/html_extract/url.rs','["<ba", "<bA", "<Ba", "<BA"]','["<ba", "<bA", "<Ba"]',['cargo','test','--locked','--lib','base_prefix_review','--','--nocapture']),
 ('disabled-base-prefilter','src/html_extract/url.rs','    if !["<ba",','    if false && !["<ba",',['cargo','test','--locked','--test','real_world_stress','test_massive_document_throughput_and_scaling','--','--exact','--nocapture']),
]
def gate(label,cmd):
 p=subprocess.run(cmd,cwd=root,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True,timeout=180)
 log=Path(f'/tmp/webfold-frame-control-{label}.log');log.write_text(p.stdout)
 return {'label':label,'command':cmd,'exit':p.returncode,'log':str(log),'assertion_failure':'panicked at' in p.stdout and 'test result: FAILED' in p.stdout,'log_sha256':hashlib.sha256(log.read_bytes()).hexdigest()}
with open('/tmp/webfold-repair-cargo.lock','w') as lock:
 fcntl.flock(lock,fcntl.LOCK_EX)
 sources={str(root/p):(root/p).read_bytes() for p in ['src/html_extract.rs','src/html_extract/url.rs']}
 try:
  rows.append(gate('clean-before',['cargo','test','--locked','--lib','review','--','--nocapture']))
  assert rows[-1]['exit']==0
  for label,rel,old,new,cmd in faults:
   p=root/rel;b=sources[str(p)];s=b.decode();assert s.count(old)==1,(label,s.count(old));p.write_text(s.replace(old,new))
   try: rows.append(gate(label,cmd))
   finally:p.write_bytes(b)
  rows.append(gate('clean-restored',['cargo','test','--locked','--lib','review','--','--nocapture']))
  rows.append(gate('stress-restored',['cargo','test','--locked','--test','real_world_stress','test_massive_document_throughput_and_scaling','--','--exact','--nocapture']))
 finally:
  for p,b in sources.items():Path(p).write_bytes(b)
 receipt={'rows':rows,'source_hashes':{str(Path(p).relative_to(root)):hashlib.sha256(b).hexdigest() for p,b in sources.items()},'restored_byte_identical':all(Path(p).read_bytes()==b for p,b in sources.items()),'budget_seconds':180,'grade':'signature/base assertion controls plus workload-specific elapsed stress control'}
 Path('/tmp/webfold-frame-controls.json').write_text(json.dumps(receipt,indent=2)+'\n')
 print(json.dumps([{'label':r['label'],'exit':r['exit'],'assertion_failure':r['assertion_failure']} for r in rows],indent=2))
 assert all(r['exit']==101 and r['assertion_failure'] for r in rows[1:4])
 assert rows[-2]['exit']==0 and rows[-1]['exit']==0
