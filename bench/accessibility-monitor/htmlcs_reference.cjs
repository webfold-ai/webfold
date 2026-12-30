// Reference-only runner. Production uses Webfold; no browser code is vendored.
const {chromium}=require('playwright');
const {readFileSync,writeFileSync}=require('node:fs');
const {createHash}=require('node:crypto');
const {performance}=require('node:perf_hooks');
const cases=JSON.parse(readFileSync(require('node:path').join(__dirname,'htmlcs-fixtures.json'),'utf8'));
const pageHTML=x=>'<!doctype html><html lang="en"><head><title>Accessibility technique fixture</title></head><body><main><h1>Fixture</h1>'+x.body+'</main></body></html>';
(async()=>{
 const [source,out]=process.argv.slice(2);
 if(!source||!out)throw Error('usage: node htmlcs_reference.cjs HTMLCS.js OUTPUT.json');
 const hash=createHash('sha256').update(readFileSync(source)).digest('hex');
 const b=await chromium.launch({...(process.env.CHROMIUM_PATH?{executablePath:process.env.CHROMIUM_PATH}:{}),headless:true,args:['--no-sandbox']});
 const results=[];
 try{
  const ctx=await b.newContext({viewport:{width:1350,height:940},serviceWorkers:'block'});
  await ctx.route('**/*',r=>r.abort());
  for(const fixture of cases){
   const ms=[];let observed=null,matching=[],stable=true;
   for(let i=0;i<3;i++){
    const page=await ctx.newPage();
    try{
     await page.setContent(pageHTML(fixture));
     await page.addScriptTag({path:source});
     const t=performance.now();
     const messages=await page.evaluate(()=>new Promise((resolve,reject)=>{
       const timer=setTimeout(()=>reject(Error('HTMLCS timeout')),12000);
       HTMLCS.process('WCAG2AA',document,()=>{clearTimeout(timer);resolve(HTMLCS.getMessages().map(x=>({code:x.code,type:x.type})))});
     }));
     ms.push(performance.now()-t);
     const match=messages.filter(x=>x.code.endsWith('.'+fixture.code));
     const hit=match.length>0;
     if(observed!==null&&observed!==hit)stable=false;
     observed=hit; matching=match;
    }finally{await page.close()}
   }
   results.push({id:fixture.id,technique:fixture.code,expected:fixture.expected,observed,stable,matching,median_audit_ms:ms.sort((a,b)=>a-b)[1]});
  }
  writeFileSync(out,JSON.stringify({reference:'html_codesniffer@2.5.1',source_sha256:hash,browser:b.version(),fixture_count:cases.length,repeats:3,scope:'in-page reference audit only; excludes browser launch and fixture setup',results,native:{state:'not_measured'},matches:results.filter(r=>r.stable&&r.observed===r.expected).length},null,2)+'\n',{flag:'wx'});
 }finally{await b.close()}
})().catch(e=>{console.error(e.message);process.exitCode=1});
