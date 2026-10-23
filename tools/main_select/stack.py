from train import *
W=lambda n:1+np.sqrt(n)
P1={'max_depth':6,'max_iter':200,'learning_rate':0.1}
def fit(Xs,ys,params):
    X=np.vstack(Xs); y=np.concatenate(ys); return HistGradientBoostingClassifier(random_state=0,**params).fit(X,y,sample_weight=W(X[:,0]))
def oof_stage(feats, params, k=5, seed=0):
    oof={}; kf=KFold(k,shuffle=True,random_state=seed)
    for tr,te in kf.split(np.arange(len(ids))):
        ok=[i for i in tr if len(pages[ids[i]][2])]
        m=fit([feats[ids[i]] for i in ok],[pages[ids[i]][2] for i in ok],params)
        for i in te:
            X=feats[ids[i]]; oof[ids[i]]=m.predict_proba(X)[:,1] if len(X) else np.array([])
    return oof
def stack_one(X,p,K=(1,2,3,5)):
    n=len(p)
    if n==0: return np.zeros((0,X.shape[1]+2*len(K)+7),np.float32)
    cols=[X,p[:,None]]
    for k in K:
        prev=np.r_[np.full(k,-1.0),p[:-k]] if n>k else np.full(n,-1.0)
        nxt=np.r_[p[k:],np.full(k,-1.0)] if n>k else np.full(n,-1.0)
        cols+= [prev[:,None],nxt[:,None]]
    w=X[:,0].astype(np.float64)+1; cs=np.cumsum(p*w); tot=cs[-1]; cw=np.cumsum(w)
    cols+=[(cs/ max(tot,1e-9))[:,None],(cw/cw[-1])[:,None], np.full((n,1),(p*w).sum()/w.sum()), np.full((n,1),p.max()), np.full((n,1),(p>0.5).mean()),
           np.array([p[max(0,i-3):i+4].mean() for i in range(n)])[:,None]]
    return np.hstack(cols).astype(np.float32)
def stack_feats(base,p1,K=(1,2,3,5)):
    return {fid:stack_one(base[fid],p1[fid],K) for fid in ids}
if __name__=='__main__':
    base={f:pages[f][1] for f in ids}
    p1=oof_stage(base,P1)
    for th in (0.3,0.4,0.5): r=score(p1,th); print('stage1 th',th,'F1 %.4f P %.4f R %.4f'%r[:3])
    s2=stack_feats(base,p1)
    p2=oof_stage(s2,P1,seed=1)
    for th in (0.3,0.4,0.5,0.6):
        r=score(p2,th); print('stage2 th',th,'F1 %.4f P %.4f R %.4f'%r[:3],r[3])
