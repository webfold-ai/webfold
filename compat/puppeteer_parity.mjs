// Puppeteer -> webfold CDP parity harness (unmodified puppeteer-core, connect over a WS endpoint).
import puppeteer from 'puppeteer-core';

const WS = process.env.WS || 'ws://127.0.0.1:9222';
const URL = process.env.URL || 'http://127.0.0.1:8099/test.html';
const R = [];
const msg = (e) => String((e && e.message) || e).split('\n')[0].slice(0, 150);
const rec = (n, s, d = '') => { R.push({ n, s, d }); console.error(`${s.padEnd(4)} ${n}${d ? '  — ' + d : ''}`); };
const HARD = 5000;
async function step(n, fn) {
  let to;
  const guard = new Promise((_, rej) => { to = setTimeout(() => rej(new Error(`hard-timeout ${HARD}ms (op never returned)`)), HARD); });
  try { const v = await Promise.race([fn(), guard]); rec(n, 'PASS', v === undefined ? '' : String(v).slice(0, 70)); }
  catch (e) { rec(n, 'FAIL', msg(e)); }
  finally { clearTimeout(to); }
}

let browser, page;
try { browser = await puppeteer.connect({ browserWSEndpoint: WS, protocolTimeout: 4000 }); rec('puppeteer.connect', 'PASS'); }
catch (e) { rec('puppeteer.connect', 'FAIL', msg(e)); console.log(JSON.stringify(R)); process.exit(0); }

await step('newPage', async () => { page = await browser.newPage(); page.setDefaultTimeout(3000); });
if (page) {
  await step("goto(waitUntil:'load')", async () => { const r = await page.goto(URL, { waitUntil: 'load', timeout: 3000 }); return r && r.status(); });
  await step('evaluate(1+2)', async () => await page.evaluate('1+2'));
  await step('title()', async () => { const t = await page.title(); if (typeof t !== 'string' || t !== 'Webfold Parity') throw new Error('title was ' + JSON.stringify(t)); return t; });
  await step('$eval #title textContent', async () => await page.$eval('#title', (e) => e.textContent));
  await step('$$ .row count', async () => (await page.$$('.row')).length);
  await step('boundingBox #btn', async () => { const h = await page.$('#btn'); const b = await h.boundingBox(); if (!b || !(b.width > 0)) throw new Error('no box ' + JSON.stringify(b)); return JSON.stringify(b); });
  await step('click #btn', async () => { await page.click('#btn'); });
  await step('out after click', async () => { const t = await page.$eval('#out', (e) => e.textContent); if (t !== 'clicked') throw new Error('got ' + t); return t; });
  await step('type #inp', async () => { await page.type('#inp', 'hi'); const v = await page.$eval('#inp', (e) => e.value); if (v !== 'hi') throw new Error('value ' + v); return v; });
  await step('keyboard.press Backspace', async () => { await page.focus('#inp'); await page.keyboard.press('Backspace'); const v = await page.$eval('#inp', (e) => e.value); if (v !== 'h') throw new Error('value ' + v); return v; });
  await step('setViewport 800x600', async () => { await page.setViewport({ width: 800, height: 600 }); const w = await page.evaluate('window.innerWidth'); if (w !== 800) throw new Error('innerWidth ' + w); return w; });
  await step('setCookie + cookies()', async () => { await page.setCookie({ name: 'a', value: '1', url: URL }); const c = await page.cookies(); if (!c.some((x) => x.name === 'a')) throw new Error('cookie missing'); return c.length; });
  await step('setRequestInterception', async () => { await page.setRequestInterception(true); page.on('request', (r) => r.continue()); await page.goto(URL, { waitUntil: 'load', timeout: 3000 }); });
  await step('content() bytes', async () => (await page.content()).length + ' bytes');
  await step('screenshot bytes', async () => (await page.screenshot()).length + ' bytes');
}
await step('browser.disconnect', async () => { await browser.disconnect(); });
const pass = R.filter((r) => r.s === 'PASS').length;
console.error(`\n=== ${pass}/${R.length} PASS ===`);
console.log(JSON.stringify(R));
