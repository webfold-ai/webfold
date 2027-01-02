// Four independent SaaS adapter processes, each using an isolated test relay
// and the native View worker. No production endpoints or operator credentials.
import {createServer} from 'node:http'
import {randomUUID,randomBytes} from 'node:crypto'
import {spawn,spawnSync} from 'node:child_process'
import {once} from 'node:events'
import {strict as assert} from 'node:assert'
import {mkdtempSync,writeFileSync,readFileSync,rmSync,readdirSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join,isAbsolute} from 'node:path'
const {WEBFOLD_BIN,VIEW_CONTRACT_WORKER,CUBICLE_FIXTURE,SAAS_FIXTURE}=process.env
for(const p of [WEBFOLD_BIN,VIEW_CONTRACT_WORKER,CUBICLE_FIXTURE,SAAS_FIXTURE])assert.ok(isAbsolute(p))
const password=randomUUID(),cookie=randomUUID()
let posts=0
const server=createServer((req,res)=>{
  res.setHeader('Content-Type','text/html')
  res.setHeader('Cache-Control','no-store')
  if(req.method==='POST'&&req.url==='/signin'){
    let body=''
    req.on('data',b=>body+=b)
    req.on('end',()=>{
      posts++
      const fields=new URLSearchParams(body)
      if(fields.get('username')!=='ada'||fields.get('password')!==password){
        res.writeHead(403);res.end('Rejected');return
      }
      res.writeHead(303,{'Set-Cookie':'fixture='+cookie+'; Path=/; HttpOnly; Max-Age=3600',Location:'/account'})
      res.end()
    })
    return
  }
  if(req.headers.cookie?.includes('fixture='+cookie))return res.end('<h1>Member dashboard</h1>')
  res.end('<form method="post" action="/signin"><label>User<input name="username" autocomplete="username"></label><label>Password<input name="password" type="password"></label><button type="submit">Sign in</button></form>')
})
server.listen(0,'127.0.0.1')
await once(server,'listening')
const dir=mkdtempSync(join(tmpdir(),'view-recovery-'))
const port=server.address().port
const origin='http://127.0.0.1:'+port+'/'
try{
  const options={
    VIEW_CONTRACT_WORKER,VIEW_FIXTURE_PORT:String(port),WEBFOLD_KLEIS_DIR:join(dir,'store'),
    WEBFOLD_KLEIS_SEED_FILE:join(dir,'login.seed'),WEBFOLD_PROFILE_SEED_FILE:join(dir,'profile.seed'),
    WEBFOLD_PROFILE_DIR:join(dir,'profile')
  }
  for(const f of [options.WEBFOLD_KLEIS_SEED_FILE,options.WEBFOLD_PROFILE_SEED_FILE])writeFileSync(f,randomBytes(32),{mode:0o600})
  const launcher=join(dir,'launcher')
  const quote=s=>"'"+s.replaceAll("'","'\\''")+"'"
  writeFileSync(launcher,['#!/bin/sh','set -eu',...Object.entries(options).map(([k,v])=>'export '+k+'='+quote(v)),'exec '+quote(CUBICLE_FIXTURE)+' "$@"',''].join('\n'),{mode:0o700})
  const put=spawnSync(WEBFOLD_BIN,['login-put','fixture'],{env:options,input:JSON.stringify({url:origin,username:'ada',password,check_url:origin+'account'})})
  assert.equal(put.status,0,'fixture setup failed')
  for(const phase of ['first','resume','close','retired']){
    const child=spawn('cargo',['test','--offline','--locked','--test','recovery','--','--ignored'],{
      cwd:SAAS_FIXTURE,stdio:'inherit',env:{...process.env,WEBFOLD_CUBICLE_BROWSER:launcher,VIEW_PHASE:phase}
    })
    assert.equal((await once(child,'exit'))[0],0,phase)
    assert.equal(posts,1,'unexpected login replay')
    for(const f of readdirSync(options.WEBFOLD_PROFILE_DIR)){
      const bytes=readFileSync(join(options.WEBFOLD_PROFILE_DIR,f))
      assert.ok(!bytes.includes(cookie)&&!bytes.includes(password),'plaintext state')
    }
    console.log(JSON.stringify({phase,passed:true,posts}))
  }
}finally{server.close();rmSync(dir,{recursive:true,force:true})}
