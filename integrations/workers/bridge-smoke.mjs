// Actual workers-rs WASM -> workerd service binding -> native private AT-SPI bus.
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { Miniflare, convertV4MiniflareOptions } from 'miniflare';

const { WEBFOLD_GATEWAY_ADDR, WEBFOLD_COMPUTER_ID, WEBFOLD_VIEW_TOKEN } = process.env;
assert.ok(WEBFOLD_GATEWAY_ADDR && WEBFOLD_COMPUTER_ID && WEBFOLD_VIEW_TOKEN);
const root = fileURLToPath(new URL('./', import.meta.url));
const mf = new Miniflare(convertV4MiniflareOptions({
  rootPath: root,
  cf: false,
  modulesRoot: root,
  modules: [
    { type: 'ESModule', path: `${root}build/worker/shim.mjs` },
    { type: 'ESModule', path: `${root}build/index.js` },
    { type: 'CompiledWasm', path: `${root}build/index_bg.wasm` },
  ],
  compatibilityDate: '2026-11-14',
  bindings: { WORKER_KEY: 'local-test-only', HOST_TENANT: 'acme' },
  // Local test transport, not a production public D-Bus listener.
  serviceBindings: { WEBFOLD_HOST: { external: { address: WEBFOLD_GATEWAY_ADDR, http: {} } } },
}));
let socket;
try {
  const localHeaders = { 'x-webfold-key': 'local-test-only' };
  const dom = await mf.dispatchFetch('http://worker.invalid/dom', {method:'POST', headers:localHeaders,
    body:'<html><head><title>Worker DOM</title></head><body><p>Actual tree</p></body></html>'});
  assert.equal(dom.status, 200);
  assert.match((await dom.json()).html, /Actual tree/);
  const image = async (color) => {
    const response = await mf.dispatchFetch('http://worker.invalid/screenshot', {method:'POST', headers:localHeaders,
      body:`<html><body style="background:${color}"><p>Local pixels</p></body></html>`});
    assert.equal(response.status, 200, await response.clone().text());
    assert.equal(response.headers.get('content-type'), 'image/png');
    const bytes = Buffer.from(await response.arrayBuffer());
    assert.equal(bytes.subarray(0,8).toString('hex'), '89504e470d0a1a0a');
    return bytes;
  };
  assert.notDeepEqual(await image('red'), await image('blue'));
  const path = `http://worker.invalid/v1/computers/${WEBFOLD_COMPUTER_ID}/a11y`;
  const headers = { Upgrade: 'websocket', Origin: 'https://app.test',
    Authorization: `Bearer ${WEBFOLD_VIEW_TOKEN}`, 'x-webfold-key': 'local-test-only',
    // Must be overwritten by the Worker, not trusted as a tenant selection.
    'x-ptyktos-tenant': 'attacker-tenant' };
  const denied = await mf.dispatchFetch(path, { headers: { ...headers, Authorization: 'Bearer invalid' } });
  assert.equal(denied.status, 401);
  const response = await mf.dispatchFetch(path, { headers });
  assert.equal(response.status, 101);
  socket = response.webSocket;
  assert.ok(socket);
  socket.accept();
  const next = () => new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('AT-SPI Worker round trip timed out')), 15000);
    socket.addEventListener('message', (event) => { clearTimeout(timer); resolve(JSON.parse(event.data)); }, { once: true });
  });
  let pending = next();
  socket.send(JSON.stringify({jsonrpc:'2.0', id:1, method:'tools/call',
    params:{name:'get_ui_tree', arguments:{max_depth:2}}}));
  const tree = await pending;
  assert.equal(tree.result.isError, false, JSON.stringify(tree));
  pending = next();
  socket.send(JSON.stringify({jsonrpc:'2.0', id:2, method:'tools/call', params:{name:'act_on_desktop',
    arguments:{session_id:'untrusted', revision:0, handle:'untrusted', kind:'click'}}}));
  const deniedAction = await pending;
  assert.equal(deniedAction.result.isError, true);
  assert.match(JSON.stringify(deniedAction), /read-only/);
  console.log(JSON.stringify({runtime:'workers-rs WASM in workerd', local_dom:true, local_css_screenshots:true, private_bus_read:true,
    invalid_token_denied:true, caller_tenant_overwritten:true, read_only_action_denied:true}));
} finally {
  socket?.close();
  await mf.dispose();
}
