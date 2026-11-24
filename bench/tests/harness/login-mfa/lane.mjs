// login-mfa lane: sign in with a password, then pass a TOTP step whose code comes from webfold's own
// kleis-backed `webfold totp`, driving webfold's CDP server with unmodified puppeteer-core. Pass/fail per step.
//
//   WEBFOLD_BIN   webfold binary (default: webfold on PATH)
//   WS            CDP endpoint of `webfold headless serve` (default ws://127.0.0.1:9222)
//   BASE          fixture origin (default http://127.0.0.1:8341)
//   PUPPETEER     a node_modules containing puppeteer-core (default ../../../../webfold/compat/node_modules)
//   WEBFOLD_KLEIS_DIR / WEBFOLD_KLEIS_SEED[_FILE]   the store holding secret totp/login-mfa (run.sh sets these up)
import { createRequire } from 'node:module';
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(path.resolve(process.env.PUPPETEER || path.join(here, '../../../../webfold/compat/node_modules'), 'x.js'));
const puppeteer = require('puppeteer-core');
const BASE = process.env.BASE || 'http://127.0.0.1:8341';
const WS = process.env.WS || 'ws://127.0.0.1:9222';
const BIN = process.env.WEBFOLD_BIN || 'webfold';
const R = [];
const msg = (e) => String((e && e.message) || e).split('\n')[0].slice(0, 160);
async function step(n, fn) {
  let to;
  const guard = new Promise((_, rej) => { to = setTimeout(() => rej(new Error('hard-timeout 8000ms')), 8000); });
  try { const v = await Promise.race([fn(), guard]); R.push({ n, s: 'PASS', d: v === undefined ? '' : String(v) }); console.error(`PASS ${n}${v === undefined ? '' : '  — ' + v}`); }
  catch (e) { R.push({ n, s: 'FAIL', d: msg(e) }); console.error(`FAIL ${n}  — ${msg(e)}`); return false; }
  finally { clearTimeout(to); }
  return true;
}
const text = (page, sel) => page.$eval(sel, (e) => e.textContent);
const at = (page, want) => { const u = new URL(page.url()).pathname; if (u !== want) throw new Error(`url ${u}, wanted ${want}`); return u; };

let browser, page;
// PHASE=resume: a fresh webfold on the same profile must still be signed in (or, with EXPECT=anonymous,
// must not be). PHASE=login (default) is the full login.
const PHASE = process.env.PHASE || 'login';
const resume = PHASE === 'resume' && await step('connect', async () => { browser = await puppeteer.connect({ browserWSEndpoint: WS, protocolTimeout: 6000 }); })
  && await step('newPage', async () => { page = await browser.newPage(); page.setDefaultTimeout(5000); })
  && await step(process.env.EXPECT === 'anonymous' ? 'no profile: /account redirects to /login' : 'profile: /account is signed in without logging in', async () => {
    await page.goto(BASE + '/account', { waitUntil: 'load' });
    if (process.env.EXPECT === 'anonymous') return at(page, '/login');
    at(page, '/account'); const w = await text(page, '#who'); if (w !== 'signed in as alice') throw new Error(w); return w; });
const ok = PHASE === 'resume' ? resume : await step('connect', async () => { browser = await puppeteer.connect({ browserWSEndpoint: WS, protocolTimeout: 6000 }); })
  && await step('newPage', async () => { page = await browser.newPage(); page.setDefaultTimeout(5000); })
  && await step('unauthenticated /account redirects to /login', async () => {
    await page.goto(BASE + '/account', { waitUntil: 'load' }); return at(page, '/login'); })
  && await step('wrong password is rejected', async () => {
    await page.type('#user', 'alice'); await page.type('#pass', 'nope');
    await Promise.all([page.waitForNavigation({ waitUntil: 'load' }).catch(() => {}), page.click('#go')]);
    const e = await text(page, '#err'); if (e !== 'bad credentials') throw new Error(e); return e; })
  && await step('password step lands on /mfa', async () => {
    await page.goto(BASE + '/login', { waitUntil: 'load' });
    await page.type('#user', 'alice'); await page.type('#pass', 'correct horse');
    await Promise.all([page.waitForNavigation({ waitUntil: 'load' }), page.click('#go')]);
    return at(page, '/mfa'); })
  && await step('wrong code is rejected', async () => {
    await page.type('#code', '000000');
    await Promise.all([page.waitForNavigation({ waitUntil: 'load' }).catch(() => {}), page.click('#verify')]);
    const e = await text(page, '#err'); if (e !== 'bad code') throw new Error(e); return e; })
  && await step('TOTP from kleis lands on /account', async () => {
    await page.goto(BASE + '/mfa', { waitUntil: 'load' });
    const code = execFileSync(BIN, ['totp', 'login-mfa'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
    if (!/^\d{6}$/.test(code)) throw new Error('bad code from webfold: ' + code);
    await page.type('#code', code);
    await Promise.all([page.waitForNavigation({ waitUntil: 'load' }), page.click('#verify')]);
    return at(page, '/account'); })
  && await step('session persists in the cookie jar', async () => {
    await page.goto(BASE + '/account', { waitUntil: 'load' });
    const w = await text(page, '#who'); if (w !== 'signed in as alice') throw new Error(w); return w; });
if (browser) await browser.disconnect().catch(() => {});
const pass = R.filter((r) => r.s === 'PASS').length;
console.error(`\n=== login-mfa: ${pass}/${R.length} PASS${ok ? '' : ' (stopped at first failure)'} ===`);
console.log(JSON.stringify(R));
process.exit(ok ? 0 : 1);
