// Independent mutation controls for the Rust browser and evidence reader.
import {spawnSync} from 'node:child_process'
import {writeFileSync,mkdtempSync,rmSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {strict as assert} from 'node:assert'
const dir=mkdtempSync(join(tmpdir(),'menu-eval-'))
try{
  const receipt=join(dir,'menu.json')
  const command=(...args)=>spawnSync(process.env.WEBFOLD_BIN,['eval',...args],{encoding:'utf8'})
  const live=command('run','menu','--allow-loopback')
  assert.equal(live.status,0,live.stderr)
  const v=JSON.parse(live.stdout)
  assert.equal(v.claim.price_minor,1250)
  writeFileSync(receipt,live.stdout)
  const replay=command('cite',receipt)
  assert.equal(replay.status,0,replay.stderr)
  assert.equal(JSON.parse(replay.stdout).quote,'Soup | Large | AUD 12.50 | available')
  const faults=[
    t=>t.claim.price_minor=800,t=>t.claim.variant='Small',t=>t.row='#large-pie',
    t=>t.html='<p>Loading</p>',t=>t.revision++,t=>t.claim.available=false,
    t=>t.quote='Pie | Large | AUD 12.50 | sold out',t=>t.source+='stale'
  ]
  for(const mutate of faults){
    const bad=structuredClone(v)
    mutate(bad)
    writeFileSync(receipt,JSON.stringify(bad))
    assert.equal(command('replay',receipt).status,1)
  }
  console.log(JSON.stringify({cases:v.cases,claim:v.claim,mutations_rejected:faults.length}))
}finally{rmSync(dir,{recursive:true,force:true})}
