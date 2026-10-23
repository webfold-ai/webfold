import json, sys, numpy as np, collections, os, re
from pathlib import Path
from blocks import GT, to_text, tok, ev
from sklearn.ensemble import HistGradientBoostingClassifier
from sklearn.model_selection import KFold
FEAT=Path('/home/user/wcxb-run')/(sys.argv[1] if len(sys.argv)>1 else 'feat-dev')
ids=sorted(GT.keys()); pages={}
for fid in ids:
    d=json.load(open(FEAT/f'{fid}.json')); blocks=d['blocks']; X=np.array(d['features'],dtype=np.float32).reshape(len(blocks),296)
    txt=[to_text(b) for b in blocks]; refc=collections.Counter(tok(GT[fid]['main_content'])); y=[]
    for t in txt:
        ts=tok(t)
        if not ts: y.append(0); continue
        hit=0
        for w in ts:
            if refc[w]>0: refc[w]-=1; hit+=1
        y.append(1 if hit/len(ts)>=0.5 else 0)
    pages[fid]=(txt,X,np.array(y))
def cv(params,k=5):
    oof={}; kf=KFold(k,shuffle=True,random_state=0)
    for tr,te in kf.split(np.arange(len(ids))):
        Xtr=np.vstack([pages[ids[i]][1] for i in tr if len(pages[ids[i]][2])]); ytr=np.concatenate([pages[ids[i]][2] for i in tr if len(pages[ids[i]][2])])
        m=HistGradientBoostingClassifier(random_state=0,**params).fit(Xtr,ytr)
        for i in te:
            X=pages[ids[i]][1]; oof[ids[i]]=m.predict_proba(X)[:,1] if len(X) else np.array([])
    return oof
def score(oof,th):
    P=[];R=[];F=[];T=collections.defaultdict(list)
    for fid in ids:
        txt=pages[fid][0]; p=oof[fid]
        out='\n'.join(t for t,pp in zip(txt,p) if pp>=th)
        a,b,c=ev.word_f1(out,GT[fid]['main_content']);P.append(a);R.append(b);F.append(c);T[GT[fid]['page_type']].append(c)
    n=len(F);return sum(F)/n,sum(P)/n,sum(R)/n,{k:round(sum(v)/len(v),3) for k,v in sorted(T.items())}
if __name__=='__main__':
    for params in ({'max_depth':6,'max_iter':200,'learning_rate':0.1},):
        oof=cv(params)
        for th in (0.25,0.3,0.35,0.4,0.5):
            r=score(oof,th); print(params,'th',th,'F1 %.4f P %.4f R %.4f'%r[:3],r[3])
