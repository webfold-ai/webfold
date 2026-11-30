#!/usr/bin/env node
// Records what UNMODIFIED Playwright and Puppeteer send for a set of page operations (through
// the recording proxy) into tests/fixtures/pw_wire.json. The Rust test tests/cdp_pw.rs replays
// those exact requests against the real WebSocket server on a fresh page.
//
//   node src/compat/record_wire.mjs --bin <webfold> [--out tests/fixtures/pw_wire.json]
//
// Only Runtime.*, DOM.* and Input.* exchanges (plus the Emulation.* the client sets up when it opens a page) are kept; the 300 KB client bundles that
// `Runtime.evaluate` ships are dropped (the replay does not need them: the server recognises the
// bootstrap by its constructor tail and hands out fixed handles).
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { readFileSync, writeFileSync, existsSync, unlinkSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';
import puppeteer from 'puppeteer-core';
import { startTraceProxy } from './trace_proxy.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const arg = (k, d) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : d; };
const BIN = resolve(arg('--bin', ''));
const OUT = arg('--out', join(here, '..', '..', 'tests', 'fixtures', 'pw_wire.json'));
const TRACE = '/tmp/pw_wire_trace.jsonl';
const html = readFileSync(join(here, 'test.html'));
const pkg = (n) => JSON.parse(readFileSync(join(here, 'node_modules', n, 'package.json'), 'utf8')).version;

const PW = [
  ['textContent', 'Hello Webflow', (p) => p.locator('#title').textContent()],
  ['innerText', 'Hello Webflow', (p) => p.locator('#title').innerText()],
  ['getAttribute', 'https://example.com', (p) => p.locator('#lnk').getAttribute('href')],
  ['count', 3, (p) => p.locator('.row').count()],
  ['isVisible', true, (p) => p.locator('#btn').isVisible()],
  ['isHidden', false, (p) => p.locator('#hidden').isVisible()],
  ['allTextContents', ['a', 'b', 'c'], (p) => p.locator('.row').allTextContents()],
  ['getByText', 1, (p) => p.getByText('Hello').count()],
  ['getByRole', 1, (p) => p.getByRole('button', { name: 'Click' }).count()],
  ['nth', 'b', (p) => p.locator('.row').nth(1).textContent()],
  ['click', 'clicked', async (p) => { await p.click('#btn'); return p.locator('#out').textContent(); }],
  ['fill', 'abc', async (p) => { await p.fill('#inp', 'abc'); return p.inputValue('#inp'); }],
  ['check', true, async (p) => { await p.check('#chk'); return p.isChecked('#chk'); }],
  ['selectOption', 'b', async (p) => { await p.selectOption('#sel', 'b'); return p.inputValue('#sel'); }],
  ['content', null, async (p) => { const c = await p.content(); return c.includes('<h1 id="title">Hello Webflow</h1>') && c.toLowerCase().startsWith('<!doctype html>'); }],
  ['$eval', 'Hello Webflow', (p) => p.$eval('#title', (e) => e.textContent)],
  ['$$eval', 3, (p) => p.$$eval('.row', (es) => es.length)],
  ['evaluate with element handle', 'Hello Webflow', async (p) => (await p.$('#title')).evaluate((e) => e.textContent)],
  ['evaluate with args', 3, (p) => p.evaluate(([a, b]) => a + b, [1, 2])],
  ['waitForSelector', true, async (p) => !!(await p.waitForSelector('#title'))],
];
const PPTR = [
  ['title', 'Webfold Parity', (p) => p.title()],
  ['$eval', 'Hello Webflow', (p) => p.$eval('#title', (e) => e.textContent)],
  ['$$ count', 3, async (p) => (await p.$$('.row')).length],
  ['boundingBox', true, async (p) => { const b = await (await p.$('#btn')).boundingBox(); return !!b && b.width > 0; }],
  ['click', 'clicked', async (p) => { await p.click('#btn'); return p.$eval('#out', (e) => e.textContent); }],
  ['type', 'hi', async (p) => { await p.type('#inp', 'hi'); return p.$eval('#inp', (e) => e.value); }],
  ['content', true, async (p) => (await p.content()).includes('<h1 id="title">Hello Webflow</h1>')],
  ['waitForSelector', true, async (p) => !!(await p.waitForSelector('#title'))],
  ['$$eval', ['a', 'b', 'c'], (p) => p.$$eval('.row', (es) => es.map((e) => e.textContent))],
  ['select', 'b', async (p) => { await p.select('#sel', 'b'); return p.$eval('#sel', (e) => e.value); }],
  ['text selector', true, async (p) => !!(await p.$('::-p-text(Click)'))],
];

const http = createServer((q, r) => { r.setHeader('content-type', 'text/html'); r.end(html); });
await new Promise((r) => http.listen(0, '127.0.0.1', r));
const URL = `http://127.0.0.1:${http.address().port}/test.html`;
const wfPort = 20000 + (process.pid % 20000), proxyPort = wfPort + 1;
const wf = spawn(BIN, ['headless', 'serve', String(wfPort)], { stdio: ['ignore', 'ignore', 'inherit'] });
await new Promise((r) => setTimeout(r, 900));
process.env.TRACE_FILE = TRACE;
if (existsSync(TRACE)) unlinkSync(TRACE);
const proxy = startTraceProxy({ listenPort: proxyPort, targetUrl: `ws://127.0.0.1:${wfPort}` });
const lines = () => (existsSync(TRACE) ? readFileSync(TRACE, 'utf8').split('\n').filter(Boolean) : []);
const ops = [];
const bootstrap = {};

function segment(from, to, prefixes = /^(Runtime|DOM|Input)\./) {
  const rows = lines().slice(from, to).map((l) => JSON.parse(l)).map((r) => ({ dir: r.dir, m: JSON.parse(r.msg) }));
  const res = new Map();
  for (const { dir, m } of rows) if (dir === 's2c' && m.id !== undefined) res.set(m.id, m);
  const ex = [];
  for (const { dir, m } of rows) {
    if (dir !== 'c2s' || !prefixes.test(m.method || '')) continue;
    const p = { ...m.params };
    if (m.method === 'Runtime.evaluate' && /new \(module\.exports\.(Injected|Utility)Script\(\)\)/.test(p.expression || '')) continue;
    // Puppeteer's bundle runs for real in the interpreter, so its objects carry real ids the
    // replay must learn: keep the bootstrap exchange, with the 300 KB source stored once.
    if (m.method === 'Runtime.evaluate' && /pptr:internal/.test(p.expression || '')) { bootstrap.pptr = p.expression; p.expression = { $bootstrap: 'pptr' }; }
    delete p.executionContextId; delete p.contextId;
    const r = res.get(m.id);
    if (!r) continue;
    ex.push({ request: { method: m.method, params: p }, response: r.error ? { error: { code: r.error.code, message: r.error.message } } : { result: r.result } });
  }
  return ex;
}
async function record(client, list, open) {
  for (const [name, expect, fn] of list) {
    const openFrom = lines().length;
    const { page, close } = await open();
    await page.goto(URL, { waitUntil: 'load' });
    const setup = segment(openFrom, lines().length, /^Emulation\./);
    const from = lines().length;
    let got, err;
    try { got = await Promise.race([fn(page), new Promise((_, j) => setTimeout(() => j(new Error('timeout')), 6000))]); } catch (e) { err = e; }
    const to = lines().length;
    const ok = !err && (expect === null ? got === true : JSON.stringify(got) === JSON.stringify(expect));
    console.error(`${ok ? 'ok  ' : 'FAIL'} ${client} ${name}${ok ? '' : '  got ' + JSON.stringify(got) + ' ' + (err && err.message)}`);
    if (ok) ops.push({ client, name, expect: expect === null ? true : expect, exchanges: [...setup, ...segment(from, to)] });
    await close();
  }
}
const browser = await chromium.connectOverCDP(`ws://127.0.0.1:${proxyPort}`);
await record('playwright', PW, async () => { const page = await browser.newPage(); page.setDefaultTimeout(3000); return { page, close: () => page.close() }; });
const pb = await puppeteer.connect({ browserWSEndpoint: `ws://127.0.0.1:${proxyPort}`, protocolTimeout: 4000 });
await record('puppeteer', PPTR, async () => { const page = await pb.newPage(); page.setDefaultTimeout(3000); return { page, close: () => page.close() }; });
writeFileSync(OUT, JSON.stringify({
  note: 'Recorded from unmodified clients through src/compat/trace_proxy.mjs by src/compat/record_wire.mjs. The Playwright client bundles (Runtime.evaluate bootstrap) and execution context ids are dropped; the Puppeteer bundle is stored once under `bootstrap.pptr` and referenced as {$bootstrap: pptr}.',
  clients: { 'playwright-core': pkg('playwright-core'), 'puppeteer-core': pkg('puppeteer-core') },
  page: readFileSync(join(here, 'test.html'), 'utf8'),
  bootstrap,
  ops,
}, null, 1) + '\n');
console.error(`wrote ${OUT}: ${ops.length} ops`);
wf.kill('SIGKILL'); http.close(); process.exit(0);
