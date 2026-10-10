#!/usr/bin/env python3
"""Render retained paired evidence; never render source HTML or remote Markdown assets."""
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2] / 'benchmarks/review/live-pages'

def read_artifact(folder, value):
    path = (folder / value['path']).resolve()
    assert path.is_relative_to(folder.resolve()) and path.is_file()
    data = path.read_bytes()
    assert len(data) == value['bytes'] and hashlib.sha256(data).hexdigest() == value['sha256']
    return data.decode('utf8')

cases = []
for directory, captures in [('analysis', 'visual-v4'), ('analysis-harsh', 'visual-harsh')]:
    analysis = ROOT / directory
    document = json.loads((analysis / 'analysis.json').read_text())
    for record in document['records']:
        if record['track'] != 'rendered-dom':
            continue
        identity = str(record['id']).zfill(4)
        receipt_path = ROOT / captures / identity / 'receipt.json'
        assert hashlib.sha256(receipt_path.read_bytes()).hexdigest() == record['receipt_sha256']
        receipt = json.loads(receipt_path.read_text())
        item = {'id': int(record['id']), 'title': receipt['title'], 'url': receipt['final_url'],
                'exploratory': directory == 'analysis-harsh', 'captured': receipt['captured_at'],
                'alignment': record['screenshot_alignment'],
                'image': f'{captures}/{identity}/viewport.jpg',
                'fullImage': f'{captures}/{identity}/page.jpg', 'stages': {}}
        if item['id'] == 208:
            item['title'] = 'Research profile'
        for side, arms in record['outputs'].items():
            item['stages'][side] = {}
            for arm in ['webfold', 'html-extractor']:
                result = arms[arm]
                item['stages'][side][arm] = {
                    'text': read_artifact(analysis, result['output']),
                    'bytes': result['output']['bytes'], 'status': result['status'],
                    'sha256': result['input']['sha256'],
                    'path': directory + '/' + result['output']['path']}
        cases.append(item)
assert len(cases) == 24 and len({c['id'] for c in cases}) == 24
static = json.loads((ROOT / 'static/manifest.json').read_text())
data = {'cases': cases, 'static': static['summary'], 'staticComplete': static['complete']}
encoded = json.dumps(data, ensure_ascii=False).replace('<', '\\u003c')
html = '''<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Webfold · Live page review</title><style>
*{box-sizing:border-box}body{margin:0;background:#f4f3ee;color:#172832;font:15px/1.5 system-ui,sans-serif}header{background:#172832;color:#fff;padding:24px 4vw}h1{font-size:28px;margin:0 0 8px}header p{max-width:950px;margin:8px 0;color:#d5e1e4}main{padding:20px 4vw}label{display:inline-block;margin-right:18px}select,input{padding:9px;border:1px solid #819094;border-radius:4px;background:white;font:inherit;max-width:100%}.toolbar{display:flex;gap:16px;align-items:end;flex-wrap:wrap}.meta{margin:18px 0;padding:16px;background:#fff;border-left:4px solid #cc7250}.meta h2{margin:0 0 5px;font-size:20px}.meta p{margin:5px 0;overflow-wrap:anywhere}.grid{display:grid;grid-template-columns:1fr 1fr 1fr;gap:16px}.panel{min-width:0;background:white;border:1px solid #d3d6d3;border-radius:6px}.panel h3{margin:0;padding:14px;border-bottom:1px solid #d3d6d3}.panel small{display:block;padding:0 14px 10px;color:#50616b}.panel img{width:100%;height:auto;max-height:650px;object-fit:contain;object-position:top;display:block;background:#e9ece8}.panel pre{white-space:pre-wrap;overflow-wrap:anywhere;margin:0;padding:16px;height:650px;overflow:auto;font:13px/1.55 ui-monospace,monospace}.empty{color:#aa3a24}.fine{font-size:13px;color:#53636a;margin-top:16px}a{color:#126e89}header a{color:#aee1ed}@media(max-width:950px){.grid{grid-template-columns:1fr}.panel pre{height:400px}}
</style><header><h1>Live pages, complete outputs</h1><p>24 page captures: 20 selected before reviewing converter outputs, plus four exploratory cases selected from early divergences. Both converters receive the same frozen rendered HTML.</p><p id="captureStatus"></p><p>These are diagnostic comparisons with AI review. Output length and disagreement are not accuracy scores. The comparison arm is Firecrawl’s Rust html-extractor, rather than its hosted scraping service.</p></header>
<main><div class="toolbar"><label>Find a case<br><input id="filter" placeholder="ID or page title"></label><label>Page<br><select id="case"></select></label><label>Frozen snapshot<br><select id="stage"><option value="before">Before screenshot</option><option value="after">After screenshot</option></select></label></div>
<section class="meta"><h2 id="title"></h2><p><a id="website" target="_blank" rel="noopener">Open current website</a> · <a id="full">Full captured screenshot</a></p><p id="context"></p><p id="hash" class="fine"></p></section>
<div class="grid"><section class="panel"><h3>Captured website</h3><small>Returned screenshot framing varies; full screenshot also retained.</small><img id="screenshot" alt="Actual captured page"></section><section class="panel"><h3>Webfold</h3><small id="webfoldInfo"></small><pre id="webfold"></pre></section><section class="panel"><h3>Firecrawl Rust html-extractor</h3><small id="comparatorInfo"></small><pre id="comparator"></pre></section></div>
<p class="fine">An empty output with a successful invocation still needs content review. Login, challenge and expired-page captures are acquisition outcomes. Source DOM can change around screenshots, even when both saved snapshots are complete. Body text includes offscreen or hidden UI and is not pixel visibility gold.</p><p><a href="README.md">Review and repair priorities</a> · <a href="static/manifest.json">All 1,000 acquisition outcomes</a> · <a href="analysis/analysis.json">Full rendered comparison receipt</a></p></main>
<script>const evidence=__DATA__;const byId=new Map(evidence.cases.map(c=>[String(c.id),c]));const caseSelect=document.querySelector('#case');const stageSelect=document.querySelector('#stage');
function options(filter=''){const selected=caseSelect.value;caseSelect.replaceChildren();for(const c of evidence.cases){if(!(`${c.id} ${c.title}`.toLowerCase().includes(filter.toLowerCase())))continue;const o=document.createElement('option');o.value=c.id;o.textContent=`${c.id}: ${c.title}${c.exploratory?' · exploratory':''}`;caseSelect.append(o);}if(byId.has(selected)&&Array.from(caseSelect.options).some(o=>o.value===selected))caseSelect.value=selected;render();}
function render(){const c=byId.get(caseSelect.value);if(!c){document.querySelector('#title').textContent='No matching case';for(const id of ['context','hash','webfold','comparator','webfoldInfo','comparatorInfo'])document.querySelector('#'+id).textContent='';document.querySelector('#screenshot').removeAttribute('src');for(const id of ['website','full'])document.querySelector('#'+id).removeAttribute('href');return;}document.querySelector('#title').textContent=`${c.id}: ${c.title}`;const website=document.querySelector('#website');if(['http:','https:'].includes(new URL(c.url).protocol))website.href=c.url;document.querySelector('#full').href=c.fullImage;document.querySelector('#screenshot').src=c.image;document.querySelector('#context').textContent=`Captured ${c.captured}. ${c.exploratory?'Post-hoc exploratory selection.':'Original 20-page selection.'} Screenshot alignment: ${c.alignment}.`;
const stage=c.stages[stageSelect.value];document.querySelector('#hash').textContent=`Frozen HTML SHA256: ${stage.webfold.sha256}`;for(const [arm,element,info] of [['webfold','webfold','webfoldInfo'],['html-extractor','comparator','comparatorInfo']]){const r=stage[arm];document.querySelector('#'+info).textContent=`${r.bytes.toLocaleString()} bytes · invocation ${r.status}`;const el=document.querySelector('#'+element);el.textContent=r.text||'Empty output';el.classList.toggle('empty',!r.text);}}
const count=evidence.static.denominator- (evidence.static.statuses.pending||0);document.querySelector('#captureStatus').textContent=`Static public-URL track: ${count} / ${evidence.static.denominator} outcomes retained. ${evidence.staticComplete?'Capture complete.':'Capture still in progress.'} Raw HTML acquisition and rendered-browser captures are separate tracks.`;
caseSelect.addEventListener('change',render);stageSelect.addEventListener('change',render);document.querySelector('#filter').addEventListener('input',e=>options(e.target.value));options();caseSelect.value='511';render();</script></html>'''
(ROOT / 'index.html').write_text(html.replace('__DATA__', encoded))
print(json.dumps({'visual_cases':len(cases),'static_complete':static['complete'],'viewer_bytes':(ROOT/'index.html').stat().st_size}))
