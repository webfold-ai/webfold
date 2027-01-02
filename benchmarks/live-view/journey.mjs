// Run only on an isolated test host. Uses an owned loopback page, no external accounts.
import { spawn } from 'node:child_process'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
const delay = ms => new Promise(resolve => setTimeout(resolve,ms))
const html = `<!doctype html><link rel="stylesheet" href="/style.css">
<div id="row"><button id="go">Go</button></div><p id="out">SHELL</p>
<script>localStorage.removeItem('state');setTimeout(function(){document.getElementById('out').textContent='READY'},520);
document.getElementById('go').addEventListener('click',function(){
localStorage.setItem('state','saved');document.getElementById('out').textContent='CLICKED'
})</script>`
const server=createServer((req,res)=>{
    res.setHeader('Cache-Control','no-store')
    if(req.url==='/style.css'){
        res.setHeader('Content-Type','text/css')
        res.end('body{margin:0}#row{display:flex;width:400px;justify-content:flex-end}button{width:100px;height:60px}')
    } else if(req.url==='/page'||req.url==='/next'){
        res.setHeader('Content-Type','text/html')
        res.end(req.url==='/page'?html:`<!doctype html><p id="out">EMPTY</p><script>if(localStorage.getItem('state')==='saved')document.getElementById('out').textContent='RESTORED'</script>`)
    } else {res.writeHead(404);res.end()}
})
server.listen(0,'127.0.0.1')
await once(server,'listening')
const url='http://127.0.0.1:'+server.address().port
const profile=await mkdtemp(join(tmpdir(),'wf-journey-'))
const engines={
    Webfold:[process.env.WEBFOLD_BIN,'headless','serve','19451'],
    Moli:[process.env.MOLI_BIN,'serve','--lazy','--resource','--port','19452'],
    Blood:[process.env.BLOOD_BIN,'serve','--cdp','--port','19453'],
    Chromium:[process.env.CHROMIUM,...process.argv.slice(2),'--headless','--disable-gpu','--disable-background-networking','--disable-dev-shm-usage','--remote-debugging-port=19454','--user-data-dir='+profile,'about:blank']
}
async function trial(name,[exe,...args],port){
    if(!exe)throw Error('binary unavailable')
    const proc=spawn(exe,args,{stdio:['ignore','ignore','inherit'],env:{...process.env,WEBFOLD_ALLOW_LOOPBACK:'1'}})
    await once(proc,'spawn')
    let socket
    try {
        let endpoint
        for(let i=0;i<120&&!endpoint;i++){
            if(proc.exitCode!==null||proc.signalCode)throw Error('exited before CDP')
            await delay(50)
            try{endpoint=(await (await fetch('http://127.0.0.1:'+port+'/json/version',{signal:AbortSignal.timeout(500)})).json()).webSocketDebuggerUrl}catch{}
        }
        if(!endpoint)throw Error('no CDP')
        socket=new WebSocket(endpoint)
        await once(socket,'open',{signal:AbortSignal.timeout(4000)})
        let id=0,sessionId
        function call(method,params={}){
            return new Promise((resolve,reject)=>{
                const current=++id
                const timer=setTimeout(()=>reject(Error('timeout '+method)),4500)
                socket.onmessage=e=>{
                    const msg=JSON.parse(e.data)
                    if(msg.id!==current)return
                    clearTimeout(timer)
                    if(msg.error)reject(Error(method+' '+msg.error.message))
                    else resolve(msg.result)
                }
                socket.send(JSON.stringify({method,params,id:current,sessionId}))
            })
        }
        const {targetId}=await call('Target.createTarget',{url:'about:blank'})
        sessionId=(await call('Target.attachToTarget',{targetId,flatten:true})).sessionId
        async function expect(marker){
            const end=performance.now()+2600
            do{
                const {root}=await call('DOM.getDocument',{depth:0})
                try{
                    if((await call('DOM.getOuterHTML',{nodeId:root.nodeId})).outerHTML.includes('>'+marker+'</p>'))return true
                }catch(e){if(!/node/i.test(String(e)))throw e}
                await delay(25)
            }while(performance.now()<end)
            return false
        }
        for(let i=0;i<3;i++){
            const start=performance.now()
            await call('Page.navigate',{url:url+'/page'})
            const ready=await expect('READY')
            const ready_ms=Math.round(performance.now()-start)
            for(const type of ['mousePressed','mouseReleased'])await call('Input.dispatchMouseEvent',{type,x:350,y:25,button:'left',clickCount:1,buttons:type==='mousePressed'?1:0})
            const clicked=await expect('CLICKED')
            await call('Page.navigate',{url:url+'/next'})
            const restored=await expect('RESTORED')
            console.log(JSON.stringify({name,i,ready,clicked,restored,ready_ms,total_ms:Math.round(performance.now()-start)}))
            if(!(ready&&clicked&&restored))process.exitCode=1
        }
    }finally{
        socket?.close()
        if(proc.exitCode===null&&!proc.signalCode){proc.kill();await Promise.race([once(proc,'exit'),delay(750)]);if(proc.exitCode===null&&!proc.signalCode)proc.kill('SIGKILL')}
    }
}
let port=19451
for(const [name,args] of Object.entries(engines)){
    try{await trial(name,args,port)}catch(e){console.log(JSON.stringify({name,error:String(e)}));process.exitCode=1}
    port++
}
server.close()
await rm(profile,{recursive:true,force:true,maxRetries:3})
