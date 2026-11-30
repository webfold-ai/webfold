import { chromium } from 'playwright-core';
const b = await chromium.connectOverCDP(process.env.WS || 'ws://127.0.0.1:9228');
const p = await b.newPage();
p.setDefaultTimeout(4000);
try { await p.goto(process.env.URL || 'http://127.0.0.1:8099/test.html', { waitUntil: 'load', timeout: 4000 }); console.error('GOTO ok'); }
catch (e) { console.error('GOTO fail', e.message); }
try { const v = await p.evaluate('1+2'); console.error('EVAL ok', v); }
catch (e) { console.error('EVAL fail', e.message); }
await b.close();
