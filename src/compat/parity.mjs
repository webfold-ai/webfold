// Playwright -> webfold CDP parity harness.
// Drives an UNMODIFIED Playwright client against webfold's CDP server and
// reports PASS/FAIL per real automation operation (the client-side half of docs/CDP-CONFORMANCE.md).
// Ops are chosen to exercise each item of the CDP conformance work: lifecycle, DOM geometry
// and actionability, real input, network/cookies/routing, emulation, browser contexts.
import { chromium } from 'playwright-core';

const WS  = process.env.WS  || 'ws://127.0.0.1:9222';
const URL = process.env.URL || 'http://127.0.0.1:8099/test.html';
const R = [];
const msg = (e) => String((e && e.message) || e).split('\n')[0].slice(0, 150);
const rec = (n, s, d = '') => { R.push({ n, s, d }); console.error(`${s.padEnd(4)} ${n}${d ? '  — ' + d : ''}`); };
const need = (cond, what) => { if (!cond) throw new Error(what); };

let browser, page, context;
try { browser = await chromium.connectOverCDP(WS); rec('connectOverCDP', 'PASS'); }
catch (e) { rec('connectOverCDP', 'FAIL', msg(e)); console.log(JSON.stringify(R)); process.exit(0); }

const HARD = 4000; // hard cap so no single op (e.g. evaluate with no exec context) hangs the matrix
async function step(n, fn) {
  let to;
  const guard = new Promise((_, rej) => { to = setTimeout(() => rej(new Error(`hard-timeout ${HARD}ms (op never returned)`)), HARD); });
  try { const v = await Promise.race([fn(), guard]); rec(n, 'PASS', v === undefined ? '' : String(v).slice(0, 70)); }
  catch (e) { rec(n, 'FAIL', msg(e)); }
  finally { clearTimeout(to); }
}

const T = 2500; // per-op timeout, keeps the matrix fast and non-hanging
await step('newPage', async () => { page = await browser.newPage(); page.setDefaultTimeout(T); context = page.context(); });
if (page) {
  // item 2: lifecycle
  await step("goto(waitUntil:'load')", async () => { const r = await page.goto(URL, { timeout: T, waitUntil: 'load' }); return r && r.status(); });
  await step("goto(waitUntil:'domcontentloaded')", async () => { await page.goto(URL, { timeout: T, waitUntil: 'domcontentloaded' }); });
  await step("waitForLoadState('load')", async () => { await page.waitForLoadState('load', { timeout: T }); });
  await step('addInitScript runs before page', async () => {
    await page.addInitScript('window.__wf_init = "ran-first"');
    await page.goto(URL, { timeout: T, waitUntil: 'load' });
    const v = await page.evaluate('window.__wf_init'); need(v === 'ran-first', 'got ' + v); return v;
  });
  await step('exposeFunction (Runtime.addBinding)', async () => {
    // The exposed function must be function-typed in the page, and a call from the page must
    // reach the client's callback (Runtime.bindingCalled -> PageBinding dispatch on the client).
    const calls = [];
    await page.exposeFunction('wfAdd', (...args) => { calls.push(args); return args.length; });
    const r = await page.evaluate('typeof window.wfAdd'); need(r === 'function', 'typeof ' + r);
    await page.evaluate('window.wfAdd("x", "y")');
    for (let i = 0; i < 40 && calls.length === 0; i++) await new Promise((res) => setTimeout(res, 50));
    need(calls.length === 1 && calls[0][0] === 'x' && calls[0][1] === 'y', 'client calls ' + JSON.stringify(calls));
    return 'function; client got ' + JSON.stringify(calls[0]);
  });
  await step('page.on(console)', async () => {
    const seen = []; page.on('console', (m) => seen.push(m.text()));
    await page.evaluate('console.log("hello-from-page")'); await page.waitForTimeout(100);
    need(seen.includes('hello-from-page'), 'console events ' + JSON.stringify(seen)); return seen.length;
  });
  await step('setContent', async () => { await page.setContent('<p id="sc">set</p>'); const t = await page.textContent('#sc'); need(t === 'set', 'got ' + t); });
  await page.goto(URL, { timeout: T, waitUntil: 'load' }).catch(() => {});
  // evaluate / DOM reads
  await step('evaluate(1+2)', async () => await page.evaluate('1+2'));
  await step('evaluate(document.title)', async () => await page.evaluate('document.title'));
  await step('title()', async () => await page.title());
  await step('evaluate(h1 text)', async () => await page.evaluate("document.getElementById('title').textContent"));
  await step('locator #title textContent', async () => await page.locator('#title').textContent({ timeout: T }));
  await step('locator a count', async () => await page.locator('a').count());
  await step('locator .row count', async () => await page.locator('.row').count());
  await step('locator li:nth-child(2) text', async () => await page.locator('li:nth-child(2)').textContent({ timeout: T }));
  // item 3: geometry / actionability
  await step('locator.boundingBox', async () => { const b = await page.locator('#btn').boundingBox({ timeout: T }); need(b && b.width > 0 && b.height > 0, 'box ' + JSON.stringify(b)); return JSON.stringify(b); });
  await step('locator.isVisible (visible)', async () => { need(await page.locator('#title').isVisible(), 'false'); });
  await step('locator.isVisible (display:none)', async () => { need(!(await page.locator('#hidden').isVisible()), 'true'); });
  await step('locator.hover', async () => { await page.locator('#btn').hover({ timeout: T }); });
  await step('click #btn', async () => { await page.click('#btn', { timeout: T }); });
  await step('out after click', async () => { const t = await page.evaluate("document.getElementById('out').textContent"); need(t === 'clicked', 'got ' + t); return t; });
  // item 4: input
  await step('fill #inp', async () => { await page.fill('#inp', 'hi', { timeout: T }); const v = await page.inputValue('#inp'); need(v === 'hi', 'value ' + v); return v; });
  await step('input event fired by fill', async () => { const t = await page.evaluate("document.getElementById('ev').textContent"); need(t === 'input-fired', 'got ' + t); return t; });
  await step('type #inp', async () => { await page.fill('#inp', ''); await page.type('#inp', 'abc', { timeout: T }); const v = await page.inputValue('#inp'); need(v === 'abc', 'value ' + v); return v; });
  await step('press Backspace', async () => { await page.press('#inp', 'Backspace', { timeout: T }); const v = await page.inputValue('#inp'); need(v === 'ab', 'value ' + v); return v; });
  await step('check checkbox', async () => { await page.check('#chk', { timeout: T }); need(await page.isChecked('#chk'), 'not checked'); });
  await step('selectOption', async () => { await page.selectOption('#sel', 'b', { timeout: T }); const v = await page.inputValue('#sel'); need(v === 'b', 'value ' + v); return v; });
  await step('Tab moves focus', async () => { await page.focus('#inp'); await page.keyboard.press('Tab'); const id = await page.evaluate('document.activeElement.id'); need(id && id !== 'inp', 'activeElement ' + id); return id; });
  // item 5: network / cookies / routing
  await step('context.addCookies + cookies()', async () => { await context.addCookies([{ name: 'wf', value: '1', url: URL }]); const c = await context.cookies(); need(c.some((x) => x.name === 'wf'), 'cookies ' + JSON.stringify(c)); return c.length; });
  await step('setExtraHTTPHeaders', async () => { await page.setExtraHTTPHeaders({ 'x-wf': '1' }); });
  await step('page.route fulfill', async () => {
    await page.route('**/routed.html', (r) => r.fulfill({ status: 200, contentType: 'text/html', body: '<p id="routed">from-route</p>' }));
    await page.goto(URL.replace('test.html', 'routed.html'), { timeout: T, waitUntil: 'load' });
    const t = await page.textContent('#routed'); need(t === 'from-route', 'got ' + t); return t;
  });
  await page.unroute('**/routed.html').catch(() => {});
  await page.goto(URL, { timeout: T, waitUntil: 'load' }).catch(() => {});
  // item 6: emulation
  await step('setViewportSize 800x600', async () => { await page.setViewportSize({ width: 800, height: 600 }); const w = await page.evaluate('window.innerWidth'); need(w === 800, 'innerWidth ' + w); return w; });
  await step('emulateMedia dark', async () => { await page.emulateMedia({ colorScheme: 'dark' }); const m = await page.evaluate('window.matchMedia("(prefers-color-scheme: dark)").matches'); need(m === true, 'matches ' + m); });
  await step('content() bytes', async () => { const c = await page.content(); return c.length + ' bytes'; });
  await step('screenshot bytes', async () => { const b = await page.screenshot({ timeout: T }); return b.length + ' bytes'; });
  // item 7: contexts
  await step('newContext isolates cookies', async () => {
    const c2 = await browser.newContext(); const p2 = await c2.newPage(); p2.setDefaultTimeout(T);
    await p2.goto(URL, { timeout: T, waitUntil: 'load' });
    const ck = await c2.cookies(); need(!ck.some((x) => x.name === 'wf'), 'leaked ' + JSON.stringify(ck)); await c2.close();
  });
  await step('page.close', async () => { await page.close(); });
}
await step('browser.close', async () => { await browser.close(); });

const pass = R.filter(r => r.s === 'PASS').length;
console.error(`\n=== ${pass}/${R.length} PASS ===`);
console.log(JSON.stringify(R));
