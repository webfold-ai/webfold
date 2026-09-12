// Playwright → webfold CDP parity harness.
// Drives an UNMODIFIED Playwright client against webfold's CDP server and
// reports PASS/FAIL per real automation operation — the compatibility matrix.
import { chromium } from 'playwright-core';

const WS  = process.env.WS  || 'ws://127.0.0.1:9222';
const URL = process.env.URL || 'http://127.0.0.1:8099/test.html';
const R = [];
const msg = (e) => String((e && e.message) || e).split('\n')[0].slice(0, 150);
const rec = (n, s, d = '') => { R.push({ n, s, d }); console.error(`${s.padEnd(4)} ${n}${d ? '  — ' + d : ''}`); };

let browser, page;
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

const T = 3000; // per-op timeout — keep the matrix fast and non-hanging
await step('newPage', async () => { page = await browser.newPage(); page.setDefaultTimeout(T); });
if (page) {
  // 'commit' resolves on frameNavigated (which webfold emits) instead of the
  // lifecycle 'load' event (which it does not yet) — lets the rest of the
  // battery run and expose the deeper gaps instead of stalling on navigation.
  await step("goto(waitUntil:'load')", async () => { const r = await page.goto(URL, { timeout: T, waitUntil: 'load' }); return r && r.status(); });
  await step('evaluate(1+2)', async () => await page.evaluate('1+2'));
  await step('evaluate(document.title)', async () => await page.evaluate('document.title'));
  await step('title()', async () => await page.title());
  await step('evaluate(h1 text)', async () => await page.evaluate("document.getElementById('title').textContent"));
  await step('locator #title textContent', async () => await page.locator('#title').textContent({ timeout: T }));
  await step('locator a count', async () => await page.locator('a').count());
  await step('locator .row count', async () => await page.locator('.row').count());
  await step('click #btn', async () => { await page.click('#btn', { timeout: T }); });
  await step('out after click', async () => await page.evaluate("document.getElementById('out').textContent"));
  await step('fill #inp', async () => { await page.fill('#inp', 'hi', { timeout: T }); return await page.inputValue('#inp'); });
  await step('content() bytes', async () => { const c = await page.content(); return c.length + ' bytes'; });
  await step('screenshot bytes', async () => { const b = await page.screenshot({ timeout: T }); return b.length + ' bytes'; });
}
await step('browser.close', async () => { await browser.close(); });

const pass = R.filter(r => r.s === 'PASS').length;
console.error(`\n=== ${pass}/${R.length} PASS ===`);
console.log(JSON.stringify(R));
