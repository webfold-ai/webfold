import json, re, os, importlib.util, collections
from pathlib import Path
REPO=Path('/home/user/wcxb-data/repo')
spec=importlib.util.spec_from_file_location("ev",REPO/"evaluate.py"); ev=importlib.util.module_from_spec(spec); spec.loader.exec_module(ev)
os.chdir(REPO); GT=ev.load_ground_truth('dev'); RAW=json.load(open('/home/user/wcxb-run/out-main/dev.raw.json'))
tok=ev.tokenize
def to_text(md):
    md=re.sub(r'!\[[^\]]*\]\([^)]*\)',' ',md); md=re.sub(r'\[([^\]]*)\]\([^)]*\)',r'\1',md)
    md=re.sub(r'^[ \t]*(#{1,6}|>|[-*+]|\d+\.)[ \t]+','',md,flags=re.M)
    md=re.sub(r'^[ \t]*\|?[ \t]*:?-{3,}.*$',' ',md,flags=re.M); md=md.replace('|',' ')
    return re.sub(r'[*_`~]+','',md)
def link_share(b):
    total=len(tok(to_text(b)))
    lt=sum(len(tok(m)) for m in re.findall(r'\[([^\]]*)\]\([^)]*\)',b))
    return lt/max(total,1)
def score(sel):
    P=[];R=[];F=[];T=collections.defaultdict(list)
    for fid,g in GT.items():
        t=sel(fid,RAW.get(fid,''))
        p,r,f=ev.word_f1(t,g['main_content']);P.append(p);R.append(r);F.append(f);T[g['page_type']].append(f)
    n=len(F);return sum(F)/n,sum(P)/n,sum(R)/n,{k:round(sum(v)/len(v),3) for k,v in T.items()}
def blocks_of(md): return [b for b in re.split(r'\n\s*\n',md) if b.strip()]
def ident(fid,md): return to_text(md)
def oracle(fid,md):   # ceiling for any block-level filter
    ref=set(tok(GT[fid]['main_content'])); out=[]
    for b in blocks_of(md):
        t=tok(to_text(b))
        if t and sum(w in ref for w in t)/len(t)>=0.5: out.append(to_text(b))
    return '\n'.join(out)
def span(minlen,maxls,slack=0):
    def f(fid,md):
        bs=blocks_of(md); feats=[(len(tok(to_text(b))),link_share(b)) for b in bs]
        dense=[i for i,(n,ls) in enumerate(feats) if n>=minlen and ls<maxls]
        if not dense: return to_text(md)
        lo=max(0,dense[0]-slack); hi=min(len(bs)-1,dense[-1]+slack)
        return '\n'.join(to_text(b) for b in bs[lo:hi+1])
    return f
if __name__=='__main__':
    print('baseline ',score(ident)[:3])
    print('oracle   ',score(oracle))
    for ml in (20,40,60):
        for sl in (0,2):
            print('span',ml,sl,score(span(ml,0.3,sl)))
