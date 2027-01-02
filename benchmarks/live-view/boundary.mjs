// Owned fixture. The observer never executes arbitrary JS in the target.
import {spawn} from 'node:child_process'
import {createServer} from 'node:http'
import {once} from 'node:events'
import {createInterface} from 'node:readline'
import {strict as assert} from 'node:assert'
const server=createServer((req,res)=>{
  const delay=Number(req.url.slice(1))||0
  res.setHeader('Content-Type','text/html')
  res.end(`<!doctype html><style>
    body{margin:0} #go{width:110px;height:48px}
    #cover{position:fixed;top:0;left:0;width:260px;height:112px;background:white;z-index:42}
    #dismiss{margin-left:165px;width:80px;height:44px}
    </style><button id="go">Buy</button><p id="count">Zero</p>
    <div id="cover"><button id="dismiss">Dismiss</button></div>
    <script>
    var n=0;
    document.getElementById('go').addEventListener('click',function(){
      document.getElementById('ready').textContent='Effects '+(++n)
    });
    document.getElementById('dismiss').addEventListener('click',function(){
      document.getElementById('cover').style.display='none'
    });
    setTimeout(function(){document.getElementById('count').id='ready'},${delay});
    </script>`)
})
server.listen(0,'127.0.0.1')
await once(server,'listening')
const proc=spawn(process.env.WEBFOLD_BIN,['headless','session'],{env:{...process.env,WEBFOLD_ALLOW_LOOPBACK:'1',WEBFOLD_PROFILE_DIR:undefined},stdio:['pipe','pipe','inherit']})
const lines=createInterface({input:proc.stdout})[Symbol.asyncIterator]()
const timer=setTimeout(()=>proc.kill(),60000)
async function call(op){
  proc.stdin.write(JSON.stringify(op)+'\n')
  const r=JSON.parse((await lines.next()).value)
  if(r.error)throw Error(r.error)
  return r
}
try{
  for(const delay of [0,100,500,2000]){
    const url='http://127.0.0.1:'+server.address().port+'/'+delay
    await call({action:'open',url,selector:'#ready',timeout_ms:5000})
    await assert.rejects(call({action:'click_element',selector:'#go'}),/obscured/)
    assert.match((await call({action:'observe'})).markdown,/Zero/)
    await call({action:'click_element',selector:'#dismiss'})
    assert.match((await call({action:'click_element',selector:'#go'})).markdown,/Effects 1/)
    console.log(JSON.stringify({delay,blocked:true,effects:1}))
  }
}finally{clearTimeout(timer);proc.stdin.end();server.close()}
