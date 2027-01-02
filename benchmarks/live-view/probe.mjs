// Local fixture only. Compare the same CDP operations against both engines.
import { spawn } from 'node:child_process'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createInterface } from 'node:readline'

const html = `<!doctype html><html><head><title>Interaction</title><style>body{margin:0}button{width:180px;height:80px}</style></head><body><button id="go">Press</button><p id="out">SHELL</p><script>document.getElementById("out").textContent="READY";document.getElementById("go").addEventListener("click",function(){document.getElementById("out").textContent="CLICKED";});</script></body></html>`
let requests = 0
const server = createServer((req,res)=>{
    if (req.url !== '/page') { res.writeHead(404);res.end();return }
    requests++
    res.writeHead(200,{'Content-Type':'text/html','Cache-Control':'no-store'})
    res.end(html)
})
server.listen(0,'127.0.0.1')
await once(server,'listening')
const url = 'http://127.0.0.1:'+server.address().port+'/page'
const profile = await mkdtemp(join(tmpdir(),'wf-view-'))
async function trial(name) {
    const native = name === 'Webfold'
    const proc = native ? spawn(process.env.VIEW_SERVER,[]) :
        spawn(process.env.CHROMIUM,[...process.argv.slice(2),'--headless','--disable-gpu','--disable-software-rasterizer','--disable-gpu-compositing','--disable-features=Vulkan','--renderer-process-limit=1','--disable-background-networking','--disable-dev-shm-usage','--no-first-run','--remote-debugging-port=0','--user-data-dir='+profile,'about:blank'])
    const timer = setTimeout(()=>proc.kill('SIGKILL'),150000)
    let socket
    try {
        let endpoint
        for await (const line of createInterface({input:native?proc.stdout:proc.stderr})) {
            if (native) endpoint = 'ws://'+line
            else endpoint = line.match(/DevTools listening on (ws:.*)/)?.[1]
            if (endpoint) {proc.stderr.resume();break}
            if (line.includes('sandbox')) console.error(line)
        }
        if (!endpoint) throw Error(name+' failed to start')
        socket = new WebSocket(endpoint)
        await once(socket,'open')
        let id = 0, sessionId
        function call(method,params={}) {
            return new Promise((resolve,reject)=>{
                const current = ++id
                const receive = e=>{
                    const m = JSON.parse(e.data)
                    if(m.id!==current)return
                    socket.removeEventListener('message',receive)
                    if(m.error)reject(Error(JSON.stringify(m.error)))
                    else resolve(m.result)
                }
                socket.addEventListener('message', receive)
                socket.send(JSON.stringify({method,params,id:current,sessionId}))
                AbortSignal.timeout(24000).onabort=()=>reject(Error('timeout '+method))
            })
        }
        const {targetId} = await call('Target.createTarget',{url:'about:blank'})
        if(!native) sessionId = (await call('Target.attachToTarget',{targetId,flatten:true})).sessionId
        async function expect(marker){
            const deadline=performance.now()+18000
            let last
            do {
                const {root}=await call('DOM.getDocument',{depth:0})
                let outerHTML
                try {
                    outerHTML=(await call('DOM.getOuterHTML',{nodeId:root.nodeId})).outerHTML
                } catch(e) {
                    // A navigation can replace the document between these reads.
                    if(String(e).includes('Could not find node with given id')) continue
                    throw e
                }
                if(outerHTML.includes('>'+marker+'</p>'))return
                last=outerHTML.slice(0,230)
                await new Promise(r=>setTimeout(r,10))
            } while(performance.now()<deadline)
            throw Error('missing '+marker+' '+last)
        }
        for(let i=0;i<6;i++){
            const initial=requests
            const start=performance.now()
            await call('Page.navigate',{url})
            await expect('READY')
            const ready=performance.now()
            for(const type of ['mousePressed','mouseReleased'])await call('Input.dispatchMouseEvent',{type,x:40,y:25,button:'left',clickCount:1,buttons:type==='mousePressed'?1:0})
            await expect('CLICKED')
            const end=performance.now()
            if(requests!==initial+1)throw Error('wrong navigation count')
            console.log(JSON.stringify({name,i,ready_ms:ready-start,click_ms:end-ready,total_ms:end-start}))
        }
    } finally {
        clearTimeout(timer)
        socket?.close()
        if(proc.exitCode===null && !proc.signalCode){proc.kill();await once(proc,'exit')}
    }
}
for(const name of ['Webfold','Chromium'])try{await trial(name)}catch(e){console.error(name,e);process.exitCode=1}
server.close()
await rm(profile,{recursive:true,force:true,maxRetries:3})
