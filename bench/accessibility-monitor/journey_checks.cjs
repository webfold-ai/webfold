const {chromium}=require('playwright');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const fixture='<!doctype html><html lang="en"><head><title>Accessibility journey</title><style>button:focus,input:focus{outline:2px solid blue}dialog[open]{display:block}</style></head><body><a id="skip" href="#main">Skip to content</a><main id="main" tabindex="-1"><h1>Settings</h1><button id="open">Open settings</button><dialog id="modal" aria-labelledby="heading"><h2 id="heading">Preferences</h2><label>Name<input id="name" required></label><button id="close">Close</button></dialog><p id="status" role="status" aria-live="polite"></p></main><script>const modal=document.getElementById("modal"),openBtn=document.getElementById("open"),closeBtn=document.getElementById("close"),nameInput=document.getElementById("name");openBtn.addEventListener("click",()=>{modal.showModal();nameInput.focus()});closeBtn.addEventListener("click",()=>modal.close());modal.addEventListener("close",()=>{openBtn.focus();document.getElementById("status").textContent="Closed"});</script></body></html>';
(async()=>{
 const endpoint=process.env.WEBFOLD_CDP, out=process.argv[2];if(!out)throw Error('output required');
 const b=endpoint?await chromium.connectOverCDP(endpoint):await chromium.launch({headless:true,...(process.env.CHROMIUM_PATH?{executablePath:process.env.CHROMIUM_PATH}:{}),args:['--no-sandbox']});
 const records=[];
 try{
  for(const width of [320,1350]){
   const p=await b.newPage({viewport:{width,height:800}});p.setDefaultTimeout(4000);
   const check=async(id,f)=>{try{await f();records.push({id,width,state:'passed'})}catch{records.push({id,width,state:'failed'})}};
   try{
    await p.setContent(fixture);
    await check('keyboard-reaches-skip',async()=>{await p.keyboard.press('Tab');assert.equal(await p.evaluate(()=>document.activeElement.id),'skip')});
    await check('keyboard-reaches-opener',async()=>{await p.locator('#skip').focus();await p.keyboard.press('Tab');assert.equal(await p.evaluate(()=>document.activeElement.id),'open')});
    await check('keyboard-opens-dialog-and-focuses-input',async()=>{await p.locator('#open').focus();await p.keyboard.press('Enter');assert.equal(await p.evaluate(()=>document.activeElement.id),'name');assert.equal(await p.locator('#modal').evaluate(e=>e.open),true)});
    await check('escape-restores-focus-and-announces',async()=>{await p.keyboard.press('Escape');await p.waitForFunction(()=>!document.getElementById('modal').open&&document.getElementById('status').textContent==='Closed');assert.equal(await p.locator('#modal').evaluate(e=>e.open),false);assert.equal(await p.evaluate(()=>document.activeElement.id),'open');assert.equal(await p.locator('#status').textContent(),'Closed')});
    await check('no-horizontal-overflow',async()=>assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)));
   }finally{await p.close()}
  }
  fs.writeFileSync(out,JSON.stringify({backend:endpoint?'webfold-cdp':'chromium-reference',browser_version:b.version(),fixture:'synthetic local keyboard/dialog/reflow',results:records,passed:records.filter(x=>x.state==='passed').length,total:records.length,wcag_conformance:'not_assessed'},null,2)+'\n',{flag:'wx'});
 }finally{await b.close()}
})().catch(e=>{console.error(e.message);process.exitCode=1});
