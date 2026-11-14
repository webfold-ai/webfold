// Real Workers timers and recording stream, with no native browser or host binding.
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { Miniflare, convertV4MiniflareOptions } from 'miniflare';
const root = fileURLToPath(new URL('./', import.meta.url));
const mf = new Miniflare(convertV4MiniflareOptions({
  rootPath:root, cf:false, modulesRoot:root,
  modules:[{type:'ESModule',path:`${root}build/worker/shim.mjs`},
    {type:'ESModule',path:`${root}build/index.js`}, {type:'CompiledWasm',path:`${root}build/index_bg.wasm`}],
  compatibilityDate:'2026-11-14', bindings:{WORKER_KEY:'local-test-only'},
  kvNamespaces:['STORE'],
}));
const delay = (ms) => new Promise(resolve => setTimeout(resolve,ms));
const clients = [];
async function client() {
  const response = await mf.dispatchFetch('http://worker.invalid/session',
    {headers:{Upgrade:'websocket','x-webfold-key':'local-test-only'}});
  assert.equal(response.status,101);
  const socket = response.webSocket;
  const received = [];
  socket.addEventListener('message', event => received.push(JSON.parse(event.data)));
  let closed = false;
  let closing = false;
  socket.addEventListener('close', () => { closed = true; });
  socket.accept();
  let id = 0;
  async function wait(predicate, timeout=2000) {
    const end = Date.now()+timeout;
    while (Date.now()<end) {
      const value = received.find(predicate);
      if (value) return value;
      await delay(5);
    }
    throw new Error(`session timeout: ${JSON.stringify(received)}`);
  }
  const c = {socket,received,wait,
    get closed() { return closed || closing; },
    close() { if (!closed && !closing) { closing = true; socket.close(); } },
    async call(command) {
      const next = ++id;
      socket.send(JSON.stringify({id:next,command}));
      return wait(value => value.id === next);
    },
    records() { return received.filter(value => value.event === 'dom.snapshot'); },
    async raw(message) {
      const next = ++id;
      socket.send(JSON.stringify({id:next, ...message}));
      return wait(value => value.id === next);
    },
  };
  clients.push(c);
  await wait(value => value.event==='session.open');
  return c;
}
try {
  const a = await client();
  const b = await client();
  assert.notEqual(a.received[0].session,b.received[0].session);
  const html = '<html><body><p id="target">before</p></body></html>';
  assert.equal((await a.call({op:'load',html,recording:true})).result.epoch,1);
  await b.call({op:'load',html,recording:true});
  await a.wait(value => value.sequence===1);
  const scheduled = await a.call({op:'schedule',epoch:1,node:2,text:'timed',delay_ms:25});
  assert.ok(scheduled.result.timer);
  const fired = await a.wait(value => value.event==='dom.snapshot' && value.cause==='timer');
  assert.match(fired.html,/timed/);
  assert.equal(fired.sequence,2);
  await delay(50);
  assert.equal(a.records().filter(value=>value.cause==='timer').length,1);
  assert.match((await b.call({op:'snapshot'})).result.html,/before/);
  const cancel = await a.call({op:'schedule',epoch:1,node:2,text:'cancelled',delay_ms:100});
  await a.call({op:'cancel',epoch:1,timer:cancel.result.timer});
  await delay(150);
  assert.doesNotMatch((await a.call({op:'snapshot'})).result.html,/cancelled/);
  await a.call({op:'schedule',epoch:1,node:2,text:'stale timer',delay_ms:100});
  await a.call({op:'load',html:'<html><body><p>new document</p></body></html>',recording:true});
  await delay(150);
  assert.match((await a.call({op:'snapshot'})).result.html,/new document/);
  assert.match((await a.call({op:'set_text',epoch:1,node:2,text:'stale command'})).error,/stale/);
  await a.call({op:'recording',epoch:2,enabled:false});
  const count = a.records().length;
  await a.call({op:'set_text',epoch:2,node:2,text:'paused recording'});
  assert.equal(a.records().length,count);
  // Arbitrary lifted page scripts: arithmetic, DOM writes, persistent globals.
  const js = await a.call({op:'eval_js',epoch:2,
    script:'document.body.textContent = "js-body"; var counter = 41; counter + 1'});
  assert.equal(js.result.value_debug,'Num(42)');
  assert.match((await a.call({op:'snapshot'})).result.html,/js-body/);
  const again = await a.call({op:'eval_js',epoch:2,script:'counter + 1'});
  assert.equal(again.result.value_debug,'Num(42)');
  const refused = await a.call({op:'eval_js',epoch:2,script:'document.cookie'});
  assert.match(refused.error,/unsupported DOM/);
  await a.call({op:'recording',epoch:2,enabled:true});
  await a.wait(value=>value.event==='dom.snapshot' && value.cause==='recording_started');
  const jsTimer = await a.call({op:'schedule_js',epoch:2,
    script:'document.body.textContent = "js-timer-fired"',delay_ms:25});
  await a.wait(value=>value.event==='dom.snapshot' && value.cause==='timer' &&
    /js-timer-fired/.test(value.html??''));
  await delay(50);
  assert.equal(a.records().filter(value=>value.cause==='timer' &&
    /js-timer-fired/.test(value.html??'')).length,1);
  // Durability: checkpoint to KV, mutate, restore, verify the checkpointed DOM is back
  // and the epoch advanced (outstanding commands/timers stay stale).
  const before = (await a.call({op:'snapshot'})).result;
  await a.raw({op:'checkpoint',epoch:2,key:'snap-1'});
  await a.call({op:'set_text',epoch:2,node:2,text:'after checkpoint'});
  const restored = await a.raw({op:'restore',key:'snap-1'});
  assert.equal(restored.result.epoch,before.epoch+1);
  assert.match((await a.call({op:'snapshot'})).result.html,/js-timer-fired/);
  assert.doesNotMatch((await a.call({op:'snapshot'})).result.html,/after checkpoint/);
  assert.match((await a.call({op:'set_text',epoch:2,node:2,text:'stale after restore'})).error,/stale/);
  const missing = await a.raw({op:'restore',key:'no-such-checkpoint'});
  assert.match(missing.error,/no such checkpoint/);
  const snapshot = (await a.call({op:'snapshot'})).result;
  // Full-snapshot recording replay: every sequence is present, and the last record
  // reconstructs exactly the live serialized DOM, without a parallel server-side history.
  const records = a.records();
  assert.deepEqual(records.map(value=>value.sequence),records.map((_,index)=>index+1));
  assert.ok(records.every(value=>value.session === a.received[0].session));
  assert.equal(records.at(-1).html,snapshot.html);
  assert.match(records.at(-1).html,/js-timer-fired/);
  // After restore the old epoch is stale: scheduling against it refuses.
  assert.match((await a.call({op:'schedule',epoch:2,node:2,text:'stale',delay_ms:100})).error,/stale/);
  await a.call({op:'schedule',epoch:3,node:2,text:'after close',delay_ms:100});
  await a.call({op:'close'});
  await delay(150);
  assert.ok(a.closed);
  assert.equal(a.records().length,records.length);
  assert.match((await b.call({op:'snapshot'})).result.html,/before/);
  b.close();
  const idle = await client();
  await idle.wait(value=>value.event==='session.closed' && value.reason==='deadline',17000);
  await delay(20);
  assert.ok(idle.closed);
  console.log(JSON.stringify({runtime:'workers-rs WASM/workerd',timer_fires_once:true,
    cancellation:true,navigation_invalidates_timers:true,stale_epoch_denied:true,
    session_isolation:true,recording_pause_resume:true,recording_replay_matches_live_dom:true,
    close_cancels_callbacks:true,idle_expiry:true,arbitrary_page_script:true,
    persistent_script_world:true,unsupported_dom_named_refusal:true,js_timers:true,
    kv_checkpoint_restore:true,host_binding_used:false}));
} finally {
  for (const client of clients) client.close();
  await mf.dispose();
}
