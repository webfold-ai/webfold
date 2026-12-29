// Private relay only. Operator config fixes origin; the caller cannot choose where credentials go.
const PATH='/v1/web/scrape',AUDIT_PATH='/v1/web/audit',PROFILE='homepage-native-read-v1',ENC=new TextEncoder();
const headers={'content-type':'application/json','cache-control':'no-store','x-content-type-options':'nosniff'};
const response=(status,obj)=>new Response(JSON.stringify(obj),{status,headers});
const fail=(status,error)=>response(status,{status:'error',error});
const object=x=>x!==null&&typeof x==='object'&&!Array.isArray(x);
const exact=(x,keys)=>object(x)&&Object.keys(x).length===keys.length&&keys.every(k=>Object.hasOwn(x,k));
const asciiSecret=x=>typeof x==='string'&&x.length>=32&&x.length<=256&&/^[\x21-\x7e]+$/.test(x);
const integer=(x,min,max)=>Number.isSafeInteger(x)&&x>=min&&x<=max;
export function canonicalHomepage(s){
 if(typeof s!=='string'||s.length>253||!s.startsWith('https://')||/[^\x21-\x7e]|[@?#\\%]/.test(s))throw Error('invalid_url');
 const authority=s.slice(8).replace(/\/$/,'');if(!authority||authority.includes('/')||authority.includes(':')||authority.endsWith('.'))throw Error('invalid_url');
 const u=new URL(s),labels=u.hostname.split('.'),tld=labels.at(-1);
 if(u.protocol!=='https:'||u.pathname!=='/'||u.port||u.username||u.password||labels.length<2||labels.some(l=>l.length>63||!/^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/.test(l))||!/^[a-z]{2,63}$/.test(tld)||['local','localhost','internal','test','invalid','example','home','lan','arpa','onion'].includes(tld))throw Error('invalid_url');
 return u.href;
}
async function bearer(req,secret){const a=req.headers.get('authorization');if(!a||a.length>263||['cookie','proxy-authorization','x-api-key'].some(x=>req.headers.has(x)))return false;
 const [x,y]=await Promise.all([crypto.subtle.digest('SHA-256',ENC.encode(a)),crypto.subtle.digest('SHA-256',ENC.encode('Bearer '+secret))]);let d=0;const p=new Uint8Array(x),q=new Uint8Array(y);for(let i=0;i<32;i++)d|=p[i]^q[i];return d===0;}
async function json(message,limit){if(!/^application\/json(?:\s*;|$)/i.test(message.headers.get('content-type')??'')||!message.body||Number(message.headers.get('content-length'))>limit)throw Error('invalid_json');const r=message.body.getReader();let n=0,parts=[];try{for(;;){const x=await r.read();if(x.done)break;if((n+=x.value.length)>limit)throw Error('too_large');parts.push(x.value)}const b=new Uint8Array(n);let at=0;for(const c of parts){b.set(c,at);at+=c.length}return JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(b));}catch(e){await r.cancel().catch(()=>{});throw e}finally{r.releaseLock()}}
const keys=['status','profile','url','source','http_status','media_type','source_bytes','source_sha256','markdown','markdown_bytes','blocks','request_attempts','redirects_followed','streamed','content_observed','browser_render','full_audit','billing_status'];
const auditKeys=['profile','seo_signals','rendered_word_count','rendered_heading_count','rendered_internal_links','rendered_external_links','detected_json_ld_blocks','canonical_declared','robots_meta_declared','accessibility_markup','not_executed'];
const concepts=['image_alt','button_name','link_name','form_label','heading_order','empty_heading','main_landmark','table_headers','html_lang','frame_title','duplicate_id','aria_id_reference'];
const omitted=['browser_render','javascript','computed_style','layout_contrast','keyboard_focus_interaction','screen_reader','wcag_conformance','lighthouse','core_web_vitals','robots_txt_sitemap','linked_page_status','search_index_rank','ai_answer_citation_rank','active_security_scan'];
function validAudit(a){return exact(a,auditKeys)&&a.profile==='homepage-passive-seo-markup-v1'&&Array.isArray(a.seo_signals)&&a.seo_signals.length<=64&&a.seo_signals.every(s=>exact(s,['code','severity'])&&typeof s.code==='string'&&/^[A-Z0-9_]{1,64}$/.test(s.code)&&['pass','warn','fail'].includes(s.severity))&&['rendered_word_count','rendered_heading_count','rendered_internal_links','rendered_external_links','detected_json_ld_blocks'].every(k=>integer(a[k],0,524288))&&typeof a.canonical_declared==='boolean'&&typeof a.robots_meta_declared==='boolean'&&Array.isArray(a.accessibility_markup)&&a.accessibility_markup.length===concepts.length&&a.accessibility_markup.every((c,i)=>exact(c,['concept','observed_issue_count'])&&c.concept===concepts[i]&&integer(c.observed_issue_count,0,524288))&&Array.isArray(a.not_executed)&&a.not_executed.length===omitted.length&&a.not_executed.every((v,i)=>v===omitted[i]);}
export function receipt(x,url,audit=false){if(!exact(x,audit?[...keys,'static_audit']:keys)||(audit&&!validAudit(x.static_audit))||x.status!=='complete'||x.profile!==PROFILE||x.url!==url||x.source!=='webfold-core'||!integer(x.http_status,200,299)||x.media_type!=='text/html'||!integer(x.source_bytes,1,524288)||!(/^[0-9a-f]{64}$/.test(x.source_sha256))||typeof x.source_sha256!=='string'||typeof x.markdown!=='string'||!integer(x.markdown_bytes,0,262144)||ENC.encode(x.markdown).length!==x.markdown_bytes||!integer(x.blocks,0,524288)||x.request_attempts!==1||x.redirects_followed!==0||x.streamed!==true||x.content_observed!==(x.markdown.trim().length>0)||x.browser_render!=='not_executed'||x.full_audit!=='not_executed'||x.billing_status!=='not_committed')throw Error('invalid_receipt');return x;}
export default {async fetch(req,env){const u=new URL(req.url);if(![PATH,AUDIT_PATH].includes(u.pathname)||u.search||req.method!=='POST')return fail(404,'not_found');
 if(env.WEBFOLD_READ_RELAY_MODE!=='operator-selfhost-v1'||!asciiSecret(env.READ_CALLER_TOKEN)||!asciiSecret(env.READ_ORIGIN_TOKEN)||env.READ_CALLER_TOKEN===env.READ_ORIGIN_TOKEN)return fail(503,'relay_unavailable');
 if(!await bearer(req,env.READ_CALLER_TOKEN))return fail(401,'unauthorized');
 let input,target;try{input=await json(req,2048);if(!exact(input,['url']))throw Error();target=canonicalHomepage(input.url)}catch(e){return fail(e.message==='too_large'?413:400,'invalid_request')}
 let origin;try{if(env.NATIVE_READ_SERVICE&&env.READ_NATIVE_ORIGIN)throw Error();if(env.NATIVE_READ_SERVICE){origin='https://webfold-read-api.internal'}else{const v=new URL(canonicalHomepage(env.READ_NATIVE_ORIGIN));origin=v.origin}}catch{return fail(503,'relay_unavailable')}
 try{const options={method:'POST',redirect:'manual',signal:AbortSignal.timeout(20000),headers:{authorization:'Bearer '+env.READ_ORIGIN_TOKEN,'content-type':'application/json',accept:'application/json'},body:JSON.stringify({url:target})};const r=env.NATIVE_READ_SERVICE?await env.NATIVE_READ_SERVICE.fetch(new Request(origin+u.pathname,options)):await fetch(origin+u.pathname,options);
  if(r.status!==200){await r.body?.cancel().catch(()=>{});if([400,403,413,429,503].includes(r.status))return fail(r.status,'native_request_refused');return fail(502,'native_unavailable')}
  const out=receipt(await json(r,524288),target,u.pathname===AUDIT_PATH);return response(200,out);
 }catch{return fail(502,'native_unavailable')}
}};
