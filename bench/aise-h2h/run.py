#!/usr/bin/env python3
"""Subprocess-only session-search comparison. No real transcripts or integration installs."""
import argparse, hashlib, json, os, pathlib, random, re, statistics, subprocess, time
from helpers import aise_ids, webfold_ids, metrics

P = argparse.ArgumentParser()
P.add_argument('--source', type=pathlib.Path, required=True)
P.add_argument('--scratch', type=pathlib.Path, required=True)
P.add_argument('--aise', required=True)
P.add_argument('--webfold', required=True)
P.add_argument('--queries', type=int, default=40)
P.add_argument('--repeats', type=int, default=3)
a = P.parse_args()
s = a.scratch.resolve(); s.mkdir(parents=True, exist_ok=True)
corpus = s / 'sessions'; corpus.mkdir(exist_ok=True)
home = s / 'home'; home.mkdir(exist_ok=True)
rng = random.Random(117)
lines = []
for f in sorted(a.source.rglob('*')):
    if f.suffix not in ('.md', '.rs') or '.git' in f.parts: continue
    for line in f.read_text(errors='replace').splitlines():
        line = line.strip()
        if 60 <= len(line) <= 240 and len(re.findall(r'[a-zA-Z]{3,}', line)) >= 9:
            lines.append(line)
lines = sorted(set(lines)); rng.shuffle(lines); lines = lines[:2000]
assert len(lines) == 2000
texts = {}; records = []
for i in range(200):
    sid = f'11111111-2222-4333-8444-{i:012d}'
    rows = []
    texts[sid] = lines[i*10:i*10+10]
    for j, text in enumerate(texts[sid]):
        rows.append({'type': 'user' if j % 2 == 0 else 'assistant', 'sessionId': sid,
            'uuid': f'{sid}-{j}', 'timestamp': f'2026-10-01T10:{i%60:02d}:{j:02d}Z',
            'cwd': str(s/'project'), 'isSidechain': False,
            'message': {'role': 'user' if j%2==0 else 'assistant', 'content': [{'type':'text','text':text}]}})
    (corpus/f'{sid}.jsonl').write_text(''.join(json.dumps(r)+'\n' for r in rows))
config = s/'aise.toml'
config.write_text('[integrations]\nrefresh_after_upgrade = false\n[providers.claude]\npaths = ['+json.dumps(str(corpus))+']\n'+''.join(f'[providers.{p}]\nenabled = false\n' for p in ['claude-desktop','codex','cursor','antigravity','pi','prime-agent','aistudio','gemini-cli']))
env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(home/'config'),
    XDG_DATA_HOME=str(home/'data'), XDG_CACHE_HOME=str(home/'cache'),
    AI_SESSION_SEARCH_CONFIG=str(config), AI_SESSION_SEARCH_DATABASE=str(s/'aise.db'),
    AI_SESSION_SEARCH_CACHE_DIR=str(s/'aise-cache'), AI_SESSION_SEARCH_HARNESS_HOME=str(home),
    AI_SESSION_SEARCH_SKIP_RELEASE_NOTIFICATION='1', WEBFOLD_CACHE_DIR=str(s/'wf-cache'))
def run(cmd):
    t = time.perf_counter()
    r = subprocess.run(cmd, env=env, text=True, capture_output=True, timeout=60)
    elapsed = (time.perf_counter()-t)*1000
    if r.returncode: raise RuntimeError(f'{cmd}: exit {r.returncode}: {r.stderr[:2000]}')
    return r.stdout, elapsed

out, index_ms = run([a.aise,'reindex','--full'])
(s/'aise-index.txt').write_text(out)
out, wf_index_ms = run([a.webfold,'folder-search',str(corpus),'warmup','-n','5'])
(s/'wf-sample.txt').write_text(out)
queries = []
for sid, docs in rng.sample(list(texts.items()), a.queries):
    text = docs[rng.randrange(10)]
    words = re.findall(r'[a-zA-Z]{3,}',text)
    # Phrase uses an unmodified contiguous span; keywords are selected independently.
    start = rng.randrange(len(words)-3)
    m = list(re.finditer(r'[a-zA-Z]{3,}',text))
    phrase = text[m[start].start():m[start+3].end()]
    keywords = ' '.join(rng.sample(words,3))
    for style,q in [('phrase',phrase),('keywords',keywords)]:
        def matches(t):
            return q.lower() in t.lower() if style=='phrase' else all(w.lower() in t.lower() for w in q.split())
        gold = [k for k, ds in texts.items() if any(matches(t) for t in ds)]
        queries.append({'q':q,'style':style,'gold':gold})
(s/'queries.json').write_text(json.dumps(queries,indent=2))

def wf(q):
    out, ms = run([a.webfold,'folder-search',str(corpus),q,'-n','10'])
    ids = webfold_ids(out)
    return ids,ms

def aise(q):
    out,ms = run([a.aise,'search',q,'--limit','10','--format','json','--index-refresh','existing-only'])
    obj = json.loads(out)
    (s/'aise-sample.json').write_text(json.dumps(obj,indent=2))
    return aise_ids(obj),ms

results=[]
for rep in range(a.repeats):
    order=list(enumerate(queries)); rng.shuffle(order)
    for qi,q in order:
        arms = [('webfold-cli',wf),('aise-cli',aise)]; rng.shuffle(arms)
        for name,fn in arms:
            ids,ms=fn(q['q'])
            assert all(sid in texts for sid in ids), (name, ids)
            results.append({'arm':name,'rep':rep,'query':qi,'style':q['style'],'ms':ms,
                **metrics(ids, q['gold']), 'ids':ids})
negative={}
for name,fn in [('webfold-cli',wf),('aise-cli',aise)]:
    ids,ms=fn('zzqvnonexistentcanary9827461')
    negative[name]={'hits':len(ids),'ms':ms}
    assert not ids, (name,ids)
summary={}
for name in ['webfold-cli','aise-cli']:
    summary[name]={}
    for style in ['all','phrase','keywords']:
        rows=[r for r in results if r['arm']==name and (style=='all' or r['style']==style)]
        times=sorted(r['ms'] for r in rows)
        summary[name][style]={k:statistics.mean(r[k] for r in rows) for k in ['hit1','hit5','rr']}
        summary[name][style].update(p50_ms=statistics.median(times),p95_ms=times[int(.95*(len(times)-1))])
report={'task':'benchmark-webfold-vs-ai-hXIWWLN9e8HUTAGSaHT4j','sessions':200,'messages':2000,
    'corpus_bytes':sum(f.stat().st_size for f in corpus.iterdir()),'queries':len(queries),'repeats':a.repeats,
    'seed':117,'source_text_sha256':hashlib.sha256(json.dumps(texts,sort_keys=True).encode()).hexdigest(),
    'source_commit':subprocess.check_output(['git','-C',str(a.source),'rev-parse','HEAD'],text=True).strip(),
    'aise_index_ms':index_ms,'webfold_first_query_and_index_ms':wf_index_ms,
    'loadavg':os.getloadavg(),'negative_control':negative,'summary':summary,'rows':results,
    'binaries':{n:{'path':p,'sha256':hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()} for n,p in [('aise',a.aise),('webfold',a.webfold)]}}
(s/'results.json').write_text(json.dumps(report,indent=2)); print(json.dumps({k:v for k,v in report.items() if k!='rows'},indent=2))
