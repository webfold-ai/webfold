// Validate a single real three-attempt run and exercise the negative gates.
import {spawnSync} from 'node:child_process'
import {readFileSync, writeFileSync, mkdtempSync, rmSync} from 'node:fs'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {strict as assert} from 'node:assert'
const run=process.argv[2]
const manifest=join(run,'run_manifest.json')
const results=join(run,'results.jsonl')
const dir=mkdtempSync(join(tmpdir(),'wf-lex-'))
const check=path=>spawnSync(process.env.WEBFOLD_BIN,['eval','lexbench',manifest,path],{encoding:'utf8',maxBuffer:4*1024*1024})
try{
  const actual=check(results)
  assert.equal(actual.status,0,actual.stderr)
  const summary=JSON.parse(actual.stdout.split('\n')[0])
  assert.equal(summary.incomplete,0)
  assert.deepEqual(Object.keys(summary.regressions),['WF-001','WF-002','WF-003'])
  const lines=readFileSync(results,'utf8').trim().split('\n')
  const file=join(dir,'mutation.jsonl')
  const first=JSON.parse(lines[0])
  function mutation(rows){
    writeFileSync(file,rows.join('\n')+'\n')
    return check(file)
  }
  assert.equal(mutation([...lines,lines[0]]).status,1)
  const mixed=JSON.parse(lines[0])
  mixed.engine_provenance.binary_sha256='f'.repeat(64)
  assert.equal(mutation([JSON.stringify(mixed),...lines.slice(1)]).status,1)
  const removed=mutation(lines.slice(1))
  assert.equal(removed.status,0)
  assert.equal(JSON.parse(removed.stdout.split('\n')[0]).incomplete,1)
  first.fallback_used=true
  assert.equal(mutation([JSON.stringify(first),...lines.slice(1)]).status,1)
  process.stdout.write(actual.stdout)
  if(!summary.gate)process.exitCode=1
}finally{rmSync(dir,{recursive:true,force:true})}
