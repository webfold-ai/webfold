// Playwright check of the static demo (Chromium, deviceScaleFactor 2). Serves ../site on a local port; fails on console errors and on any broken expectation.
import { chromium } from '/opt/node22/lib/node_modules/playwright/index.mjs';
import http from 'node:http'; import fs from 'node:fs'; import path from 'node:path'; import { fileURLToPath } from 'node:url';
const here = path.dirname(fileURLToPath(import.meta.url)), site = path.join(here, '..', 'site'), shots = path.join(here, '..', 'screens');
fs.mkdirSync(shots, { recursive: true });
const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.jpg': 'image/jpeg', '.png': 'image/png' };
const srv = http.createServer((q, r) => { const f = path.join(site, decodeURIComponent(q.url.split('?')[0]).replace(/^\/$/, '/index.html')); if (!f.startsWith(site) || !fs.existsSync(f)) { r.writeHead(404); r.end(); return; } r.writeHead(200, { 'content-type': types[path.extname(f)] || 'application/octet-stream' }); fs.createReadStream(f).pipe(r); });
await new Promise(ok => srv.listen(0, '127.0.0.1', ok)); const base = `http://127.0.0.1:${srv.address().port}/`;
const results = []; const check = (name, ok, detail = '') => { results.push({ name, ok: !!ok, detail }); console.log((ok ? 'PASS ' : 'FAIL ') + name + (detail ? ' :: ' + detail : '')); };
const browser = await chromium.launch(); const ctx = await browser.newContext({ viewport: { width: 1440, height: 1000 }, deviceScaleFactor: 2 }); const page = await ctx.newPage();
const errors = []; page.on('console', m => { if (m.type() === 'error') errors.push(m.text()); }); page.on('pageerror', e => errors.push('pageerror ' + e.message));
await page.goto(base); await page.waitForSelector('#view-a h2');
check('header chips rendered', (await page.locator('#chips .chip').count()) >= 4);
// view A: replay to the end instantly and read the counters
await page.locator('#view-a select').first().selectOption({ label: 'Instant' }); await page.locator('#view-a button.btn').click();
await page.waitForFunction(() => document.querySelectorAll('#view-a table.log tbody tr').length > 300, null, { timeout: 30000 });
const kp = await page.locator('#view-a .kpi .n').allTextContents(); const kl = await page.locator('#view-a .kpi .l').allTextContents();
const g = l => kp[kl.findIndex(x => x.startsWith(l))];
check('replay: titles found equals expected (46)', g('titles found') === '46', 'found=' + g('titles found'));
check('replay: documents downloaded = 180', g('unique documents downloaded') === '180', g('unique documents downloaded'));
check('replay: failures include the real 403/404/no-response probes', +g('failed or refused') >= 6, g('failed or refused'));
check('replay: processing routes shown', (await page.locator('#view-a .card .tag').count()) >= 2);
check('replay: fixture card labelled FIXTURE', (await page.locator('#view-a').innerText()).includes('FIXTURE, not a live source'));
await page.screenshot({ path: path.join(shots, '01-view-a-acquisition-replay.png'), fullPage: false });
// partial replay screenshot (scrub to 40%)
await page.locator('#view-a input[type=range]').evaluate(e => { e.value = Math.floor(e.max * 0.4); e.dispatchEvent(new Event('input')); });
await page.screenshot({ path: path.join(shots, '01b-view-a-mid-replay.png') });
// view B
await page.click('#tabs button[data-view=b]'); await page.waitForSelector('#ext .blk');
check('view B: three panes', (await page.locator('#split .pane').count()) === 3);
check('view B: round trip reported', (await page.locator('#doc-info').innerText()).includes('round trip identical: true'));
await page.locator('#ext .blk').nth(40).click();
check('view B: evidence panel opens with hash and licence', await page.locator('#evidence').isVisible() && (await page.locator('#ev-body').innerText()).includes('source SHA-256') && (await page.locator('#ev-body').innerText()).includes('CC BY 4.0'));
check('view B: original page image present', (await page.locator('#orig img').count()) === 1);
await page.screenshot({ path: path.join(shots, '02-view-b-docx-with-evidence.png') });
await page.selectOption('#doc-pick', 'cpi-sep-2026_640101.xlsx'); await page.waitForSelector('#ext td.cell');
await page.locator('#ext td.cell[data-a1="B40"]').first().scrollIntoViewIfNeeded().catch(() => {});
const hasB40 = await page.locator('#ext td.cell[data-a1="B40"]').count();
check('view B xlsx: cell grid with A1 coordinates', (await page.locator('#ext td.cell').count()) > 50, 'B40 cells: ' + hasB40);
if (hasB40) await page.locator('#ext td.cell[data-a1="B40"]').first().click();
check('view B xlsx: evidence shows sheet!cell', (await page.locator('#ev-body').innerText()).includes('Data1!B40'));
await page.screenshot({ path: path.join(shots, '03-view-b-xlsx-cell-evidence.png') });
await page.selectOption('#doc-pick', 'F2006B00779_1961-04-27_r0_pdf.pdf'); await page.waitForSelector('#doc-info .tag.ocr');
check('view B scanned: OCR route tag visible', (await page.locator('#doc-info .tag.ocr').count()) === 1);
await page.screenshot({ path: path.join(shots, '04-view-b-scanned-ocr.png') });
// view C
await page.click('#tabs button[data-view=c]'); check('view C: six tasks', (await page.locator('#view-c .task').count()) === 6);
check('view C: every task has a hand-verification record', (await page.locator('#view-c .ver').allTextContents()).every(t => t.includes('Hand verification')));
await page.screenshot({ path: path.join(shots, '05-view-c-tasks.png'), fullPage: true });
await page.locator('#view-c .task').first().locator('button.link').first().click(); await page.waitForSelector('#ext .blk.sel');
check('view C: link opens the block in view B', (await page.locator('#view-b').isVisible()));
// view D
await page.click('#tabs button[data-view=d]'); check('view D: two scenarios', (await page.locator('#view-d .card > h3').count()) >= 2);
check('view D: highlighted change present', (await page.locator('#view-d .ins').count()) >= 2);
await page.screenshot({ path: path.join(shots, '06-view-d-change-monitoring.png'), fullPage: true });
await page.click('#tabs button[data-view=h]'); check('history: items rendered', (await page.locator('#view-h .hist').count()) >= 6);
await page.screenshot({ path: path.join(shots, '07-improvement-history.png'), fullPage: true });
await page.click('#tabs button[data-view=s]'); check('sources: excluded sources listed', (await page.locator('#view-s').innerText()).includes('data.gov.au'));
await page.screenshot({ path: path.join(shots, '08-sources.png') });
// mobile
const m = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 }); const mp = await m.newPage(); await mp.goto(base); await mp.waitForSelector('#view-a h2');
check('mobile: no horizontal overflow of the page body', await mp.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 2), '' + await mp.evaluate(() => document.documentElement.scrollWidth));
await mp.screenshot({ path: path.join(shots, '09-mobile-view-a.png') });
check('no console errors', errors.length === 0, errors.slice(0, 3).join(' | '));
fs.writeFileSync(path.join(here, 'last-run.json'), JSON.stringify({ when: new Date().toISOString(), results }, null, 1));
await browser.close(); srv.close(); process.exit(results.every(r => r.ok) ? 0 : 1);
