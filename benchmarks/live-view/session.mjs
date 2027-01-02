// Exercise native CLI, loopback API and stdio MCP with a fresh synthetic account per profile.
import {spawn,spawnSync} from 'node:child_process'
import {randomUUID} from 'node:crypto'
import {createServer} from 'node:http'
import {once} from 'node:events'
import {createInterface} from 'node:readline'
import {strict as assert} from 'node:assert'
import {mkdtemp,rm} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
const server=createServer((req,res)=>{
  res.setHeader('Cache-Control','no-store')
  if(req.url==='/menu'){
    res.setHeader('Content-Type','text/plain')
    setTimeout(()=>res.end('Dinner menu'),160)
    return
  }
  res.setHeader('Content-Type','text/html')
  if(req.url==='/login')return res.end(`<!doctype html><form method="post" action="/signin"><label>User<input name="username" autocomplete="username"></label><label>Password<input name="password" type="password"></label><button type="submit">Sign in</button></form>`)
  if(req.url==='/signin'){
    let data=''
    req.on('data',chunk=>data+=chunk)
    req.on('end',()=>{
      const f=new URLSearchParams(data)
      if(req.method!=='POST'||f.get('username')!=='ada'||f.get('password')!==password){res.writeHead(403);return res.end('Rejected')}
      res.writeHead(303,{'Set-Cookie':'fixture='+ticket+'; Path=/; HttpOnly; Max-Age=300',Location:'/account'})
      res.end()
    })
    return
  }
  if(req.url==='/logout'){res.setHeader('Set-Cookie','fixture=; Max-Age=0; Path=/');return res.end('<p>Signed out</p>')}
  if(req.url==='/account'){
    if(!req.headers.cookie?.includes('fixture='+ticket)){res.writeHead(302,{Location:'/login'});return res.end()}
    return res.end('<h1>Fixture account</h1>')
  }
  if(req.url==='/resume')return res.end(`<!doctype html><p id="out">EMPTY</p><script>if(localStorage.getItem('saved')==='Ada')document.getElementById('out').textContent='RESTORED'</script>`)
  res.end(`<!doctype html><style>#row{display:flex;justify-content:flex-end;width:340px}#go{width:100px;height:50px}#mobile{display:none}@media(max-width:600px){#mobile{display:block}#desktop{display:none}}</style>
    <p id="mobile">Mobile</p><p id="desktop">Desktop</p>
    <h1 id="title">Loading</h1><label for="name">Name</label><input id="name">
    <select id="size"><option value="small">Small</option><option value="large">Large</option></select>
    <div id="row"><button id="go">Show menu</button></div><p id="out">Waiting</p>
    <script>
    setTimeout(function(){fetch('/menu').then(function(r){return r.text()}).then(function(t){
      document.getElementById('title').textContent=t;
      document.getElementById('title').id='ready'
    })},420);
    document.getElementById('go').addEventListener('click',function(){
      var name=document.getElementById('name').value;
      var size=document.getElementById('size').value;
      localStorage.setItem('saved',name);
      document.getElementById('out').textContent=name+' Soup '+size+' AUD 12.50 available'
    })
    </script>`)
})
server.listen(0,'127.0.0.1')
await once(server,'listening')
const url='http://127.0.0.1:'+server.address().port
const password=randomUUID(),ticket=randomUUID()
async function client(mode,env,resume){
  const mcp=mode==='mcp',api=mode==='api'
  const port=18863
  const endpoint='http://127.0.0.1:'+port

  const proc=spawn(mcp?process.env.WEBFOLD_MCP:process.env.WEBFOLD_BIN,mcp?[]:api?['headless','api',String(port)]:['headless','session'],
    {env,stdio:['pipe','pipe','inherit']})
  const lines=createInterface({input:proc.stdout})[Symbol.asyncIterator]()
  let id=0
  async function post(path,body,token=env.WEBFOLD_BROWSER_TOKEN){
    return fetch(endpoint+path,{method:'POST',headers:{Authorization:'Bearer '+token,'Content-Type':'application/json'},body:JSON.stringify(body),signal:AbortSignal.timeout(15000)})
  }
  async function call(op){
    if(api){
      const result=await (await post('/v1/browser',op)).json()
      if(result.error)throw Error(result.error)
      return result
    }
    const msg=mcp?{jsonrpc:'2.0',id:++id,method:'tools/call',params:{name:'webfold_browser',arguments:op}}:op
    proc.stdin.write(JSON.stringify(msg)+'\n')
    const reply=JSON.parse((await lines.next()).value)
    if(reply.error)throw Error(op.action+' '+JSON.stringify(reply.error))
    return mcp?JSON.parse(reply.result.content[1].text):reply
  }
  const timer=setTimeout(()=>proc.kill('SIGKILL'),35000)
  try{
    if(api){
      let ready=false
      for(let i=0;i<80&&!ready;i++){
        try{ready=(await post('/v1/browser',{action:'observe'},'wrong')).status===401}catch{}
        if(!ready)await new Promise(resolve=>setTimeout(resolve,75))
      }
      assert.ok(ready,'expected authenticated loopback API')
      assert.equal((await (await post('/v1/eval',{operation:'show',query:'WF-004'})).json())[0].id,'WF-004')
    }
    if(resume){
      const persisted=await call({action:'open',url:url+'/resume'})
      assert.match(persisted.markdown,/RESTORED/)
      assert.match((await call({action:'navigate',url:url+'/account'})).markdown,/Fixture account/)
      await call({action:'navigate',url:url+'/logout'})
      assert.doesNotMatch((await call({action:'navigate',url:url+'/account'})).markdown,/Fixture account/)
      return
    }
    const opened=await call({action:'open',url,selector:'#ready',timeout_ms:4500})
    assert.match(opened.markdown,/Dinner menu/)
    await assert.rejects(call({action:'wait',selector:'#absent',timeout_ms:80}),/timed out/)
    for(const [width,visible,hidden] of [[390,'#mobile','#desktop'],[1440,'#desktop','#mobile']]){
      await call({action:'viewport',width,height:844})
      await call({action:'wait',selector:visible,timeout_ms:1500})
      await assert.rejects(call({action:'wait',selector:hidden,timeout_ms:120}),/timed out/)
    }
    await call({action:'fill',selector:'#name',value:'Ada'})
    await call({action:'select',selector:'#size',value:'large'})
    const after=await call({action:'click_element',selector:'#go'})
    assert.match(after.markdown,/Ada Soup large AUD 12.50 available/)
    assert.match((await call({action:'screenshot'})).data,/^iVBORw0KGgo/)
    await call({action:'navigate',url:url+'/login'})
    const auth=await call({action:'login',credential:'fixture'})
    assert.equal(auth.state,'authenticated')
    assert.equal(auth.evidence.check,'passed')
    assert.match((await call({action:'observe'})).markdown,/Fixture account/)
    await call({action:'close'})
  }finally{
    clearTimeout(timer)
    proc.stdin.end()
    if(api)proc.kill()
    if(proc.exitCode===null&&!proc.signalCode)await once(proc,'exit')
  }
}
try{
  for(const [mode,reopen] of [['cli','cli'],['mcp','mcp'],['api','api'],['cli','api'],['api','mcp'],['mcp','cli']]){
    const dir=await mkdtemp(join(tmpdir(),'wf-session-'))
    try{
      const env={...process.env,WEBFOLD_ALLOW_LOOPBACK:'1',WEBFOLD_PROFILE_DIR:join(dir,'profile'),WEBFOLD_KLEIS_DIR:join(dir,'kleis'),WEBFOLD_KLEIS_SEED:randomUUID(),WEBFOLD_PROFILE_SEED:randomUUID(),WEBFOLD_BROWSER_TOKEN:randomUUID()}
      const stored=spawnSync(process.env.WEBFOLD_BIN,['login-put','fixture'],{env,input:JSON.stringify({url:url+'/login',username:'ada',password,check_url:url+'/account'})})
      assert.equal(stored.status,0,'fixture credential setup failed')
      await client(mode,env,false)
      await client(reopen,env,true)
      console.log(JSON.stringify({client:mode,reopen,passed:true}))
    }finally{await rm(dir,{recursive:true,force:true})}
  }
}finally{server.close()}
