import { chromium } from 'playwright-core';
const b = await chromium.connectOverCDP('ws://127.0.0.1:9222');
const p = await b.newPage();
await p.goto('http://127.0.0.1:8099/test.html', { waitUntil: 'load' });
for (const q of ['document.querySelectorAll("a").length', 'document.querySelectorAll(".row").length', 'document.querySelectorAll("li").length']) {
  try { console.log(q, '=>', await p.evaluate(q)); }
  catch (e) { console.log(q, 'ERR', String(e.message).split('\n')[0]); }
}
await b.close();
