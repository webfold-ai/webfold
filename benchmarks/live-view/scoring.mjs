// Validate the offline scorer with independently labelled positive and mutated rows.
import {strict as assert} from 'node:assert'
import {spawnSync} from 'node:child_process'
import {writeFileSync, mkdtempSync, rmSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
const dir=mkdtempSync(join(tmpdir(),'wf-score-'))
const file=(name,data)=>{
  const path=join(dir,name)
  writeFileSync(path,typeof data==='string'?data:data.map(row=>JSON.stringify(row)).join('\n')+'\n')
  return path
}
const command=(...args)=>spawnSync(process.env.WEBFOLD_BIN,['eval',...args],{encoding:'utf8'})
const cases=[
  ['005','useful','shell'],
  ['020',['Introduction','Methods','Results'],['Methods','Introduction','Results']],
  ['021',['salt','salt'],['salt']],
  ['023',{item:'Soup',variant:'Large',price_minor:1250},{item:'Soup',variant:'Small',price_minor:1250}],
  ['024',[null,0],[0,0]],
  ['025',{currency:'AUD',source:'visible'},{currency:'USD',source:'metadata'}],
  ['027',[{text:'12.50',review:false},{text:null,review:true}],[{text:'12.50',review:false},{text:'125',review:false}]],
  ['031',{vegan:null,reason:'no evidence'},{vegan:true}]
]
const labels=cases.map(([id,expected])=>({id,case:'WF-'+id,expected}))
const valid=cases.map(([id,actual])=>({id,actual}))
const wrong=cases.map(([id,,actual])=>({id,actual}))
const chart={series:'Revenue',year:2026,unit:'AUD',value:10}
labels.push({id:'chart',case:'WF-026',...chart,absolute_tolerance:0.2})
valid.push({id:'chart',...chart,value:10.1})
wrong.push({id:'chart',...chart,series:'Expenses'})
for(const zoom of [0,1,2]){
  const id='doc'+zoom
  const fields={id,page:2,region:[0.2,0.4,0.6,0.5],row:'Soup',header:'Price',zoom}
  labels.push({...fields,case:zoom?'WF-032':'WF-028',aliases:['sopa','スープ']})
  valid.push({...fields,answer:'スープ'})
  wrong.push({...fields,answer:'スープ',region:[0.2,0.5,0.6,0.6]})
}
try{
  const gold=file('gold',labels)
  const score=(name,data)=>{
    const result=command('score',gold,file(name,data))
    assert.equal(result.status,0,result.stderr)
    return result.stdout.trim().split('\n').map(v=>JSON.parse(v))
  }
  const good=score('valid',valid.reverse()),bad=score('wrong',wrong)
  assert.equal(good.length,labels.length)
  assert.ok(good.every(r=>r.pass))
  assert.ok(bad.every(r=>!r.pass))
  const diff=command('diff',file('a',good),file('b',bad))
  assert.equal(diff.status,0,diff.stderr)
  assert.equal(diff.stdout.trim().split('\n').filter(v=>JSON.parse(v).regression).length,labels.length)
  assert.equal(score('missing',valid.slice(1)).filter(r=>r.status==='missing').length,1)
  assert.equal(command('score',gold,file('duplicates',[...valid,...valid])).status,1)
  assert.equal(command('diff',file('a',good),file('c',bad.map(r=>({...r,labels:'other'})))).status,1)
  console.log(JSON.stringify({positive:good.length,mutations_rejected:bad.length}))
}finally{rmSync(dir,{recursive:true,force:true})}
