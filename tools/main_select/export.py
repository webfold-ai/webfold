import sys, json, numpy as np
from stack import *
P={'max_depth':5,'max_leaf_nodes':15,'max_iter':100,'learning_rate':0.15}
base={f:pages[f][1] for f in ids}
# stage 1: OOF for stacking features, final model on everything
p1=oof_stage(base,P)
ok=[f for f in ids if len(pages[f][2])]
m1=fit([base[f] for f in ok],[pages[f][2] for f in ok],P)
s2=stack_feats(base,p1)
m2=fit([s2[f] for f in ok],[pages[f][2] for f in ok],P)
def dump(m):
    base_pred=float(np.ravel(m._baseline_prediction)[0]); trees=[]
    for it in m._predictors:
        nodes=it[0].nodes
        trees.append([(int(n['feature_idx']) if not n['is_leaf'] else -1, float(n['num_threshold']), int(n['left']), int(n['right']), float(n['value']), bool(n['missing_go_to_left'])) for n in nodes])
    return {'base':base_pred,'trees':trees}
out={'stage1':dump(m1),'stage2':dump(m2),'params':P}
json.dump(out,open('model.json','w'))
gold={}
for f in ids[:80]:
    X=base[f]
    if not len(X): continue
    q1=m1.predict_proba(X)[:,1]; S=stack_one(X,q1); q2=m2.predict_proba(S)[:,1]
    gold[f]={'p1':q1.tolist(),'p2':q2.tolist()}
json.dump(gold,open('gold.json','w'))
print('nodes',sum(len(t) for t in out['stage1']['trees']),sum(len(t) for t in out['stage2']['trees']),'stage2 nfeat',s2[ok[0]].shape[1])
