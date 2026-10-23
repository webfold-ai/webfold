import sys, os, re, json, subprocess, importlib.util, tempfile, shutil
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
REPO=Path('/home/user/wcxb-data/repo'); BATCH='/home/user/webfold/target/release/examples/wcxb_batch'
spec=importlib.util.spec_from_file_location("ev",REPO/"evaluate.py"); ev=importlib.util.module_from_spec(spec); spec.loader.exec_module(ev)
os.chdir(REPO); GT=ev.load_ground_truth('dev')
def to_text(md):
    md=re.sub(r'!\[[^\]]*\]\([^)]*\)',' ',md); md=re.sub(r'\[([^\]]*)\]\([^)]*\)',r'\1',md)
    md=re.sub(r'^[ \t]*(#{1,6}|>|[-*+]|\d+\.)[ \t]+','',md,flags=re.M)
    md=re.sub(r'^[ \t]*\|?[ \t]*:?-{3,}.*$',' ',md,flags=re.M); md=md.replace('|',' ')
    return re.sub(r'[*_`~]+','',md)
def run(off):
    d=tempfile.mkdtemp(prefix='ab-',dir='/home/user/wcxb-run/tmp')
    env=dict(os.environ); env['WF_CHROME_OFF']=','.join(off)
    subprocess.run([BATCH,'/home/user/wcxb-run/html-dev',d],env=env,check=True,capture_output=True)
    P=[];R=[];F=[];types={}
    for fid,g in GT.items():
        f=Path(d)/f'{fid}.md'; t=to_text(f.read_text()) if f.exists() else ''
        p,r,f1=ev.word_f1(t,g['main_content']); P.append(p);R.append(r);F.append(f1); types.setdefault(g['page_type'],[]).append(f1)
    shutil.rmtree(d)
    n=len(F); return sum(F)/n,sum(P)/n,sum(R)/n,{k:sum(v)/len(v) for k,v in types.items()}
if __name__=='__main__':
    toks=sys.argv[1:]
    cfgs=[[]]+[[t] for t in toks]
    with ThreadPoolExecutor(4) as ex: res=list(ex.map(run,cfgs))
    base=res[0]; print("ALL ON  F1 %.4f P %.4f R %.4f"%base[:3])
    out=[]
    for t,r in zip(toks,res[1:]): out.append((r[0]-base[0],t,r))
    for d,t,r in sorted(out,reverse=True): print(f"off {t:22s} dF1 {d:+.4f}  F1 {r[0]:.4f} P {r[1]:.4f} R {r[2]:.4f}")
