// Exercise real CLI and MCP binaries against an owned page with a delayed fetch.
import {spawn} from 'node:child_process'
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
  if(req.url==='/resume')return res.end(`<!doctype html><p id="out">EMPTY</p><script>if(localStorage.getItem('saved')==='Ada')document.getElementById('out').textContent='RESTORED'</script>`)
  res.end(`<!doctype html><style>#row{display:flex;justify-content:flex-end;width:400px}#go{width:100px;height:50px}</style>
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
async function client(mcp,dir,resume){
  const proc=spawn(mcp?process.env.WEBFOLD_MCP:process.env.WEBFOLD_BIN,mcp?[]:['headless','session'],
    {env:{...process.env,WEBFOLD_ALLOW_LOOPBACK:'1',WEBFOLD_PROFILE_DIR:dir},stdio:['pipe','pipe','inherit']})
  const lines=createInterface({input:proc.stdout})[Symbol.asyncIterator]()
  let id=0
  async function call(op){
    const msg=mcp?{jsonrpc:'2.0',id:++id,method:'tools/call',params:{name:'webfold_browser',arguments:op}}:op
    proc.stdin.write(JSON.stringify(msg)+'\n')
    const reply=JSON.parse((await lines.next()).value)
    if(reply.error)throw Error(op.action+' '+JSON.stringify(reply.error))
    return mcp?JSON.parse(reply.result.content[1].text):reply
  }
  const timer=setTimeout(()=>proc.kill('SIGKILL'),35000)
  try{
    if(resume){
      const persisted=await call({action:'open',url:url+'/resume'})
      assert.match(persisted.markdown,/RESTORED/)
      return
    }
    const opened=await call({action:'open',url,selector:'#ready',timeout_ms:4500})
    assert.match(opened.markdown,/Dinner menu/)
    await assert.rejects(call({action:'wait',selector:'#absent',timeout_ms:80}),/timed out/)
    await call({action:'fill',selector:'#name',value:'Ada'})
    await call({action:'select',selector:'#size',value:'large'})
    const after=await call({action:'click_element',selector:'#go'})
    assert.match(after.markdown,/Ada Soup large AUD 12.50 available/)
    assert.match((await call({action:'screenshot'})).data,/^iVBORw0KGgo/)
    await call({action:'close'})
  }finally{
    clearTimeout(timer)
    proc.stdin.end()
    if(proc.exitCode===null&&!proc.signalCode)await once(proc,'exit')
  }
}
try{
  for(const mcp of [false,true]){
    const dir=await mkdtemp(join(tmpdir(),'wf-session-'))
    try{
      await client(mcp,dir,false)
      await client(mcp,dir,true)
      console.log(JSON.stringify({client:mcp?'mcp':'cli',passed:true}))
    }finally{await rm(dir,{recursive:true,force:true})}
  }
}finally{server.close()}
