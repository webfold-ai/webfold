// Playwright (Chromium) scripted driver. Clicks the page's own __doPostBack links in a real browser, so hidden fields, cookies and the
// optional UpdatePanel shim are handled by the page. Session expiry: if the banner says 'timed out', restart and navigate back to the checkpoint.
// usage: node playwright_pw.js BASE WORKFLOW OUT [resume]
const { chromium } = require('/opt/node-tools/node_modules/playwright');
const fs = require('fs'), path = require('path');
const [base, workflow, out, resume] = process.argv.slice(2);
fs.mkdirSync(path.join(out, 'attachments'), { recursive: true });
const ck = path.join(out, 'checkpoint.json');
const pf = fs.createWriteStream(path.join(out, 'pages.jsonl'), { flags: 'a' });
const W2 = { j: '2', t: 'Policy' };
(async () => {
  const browser = await chromium.launch();
  let ctx, page, restarts = 0, requests = 0;
  async function fresh() {
    if (ctx) await ctx.close();
    ctx = await browser.newContext({ acceptDownloads: true });
    page = await ctx.newPage(); page.setDefaultTimeout(15000);
    page.on('request', () => requests++);
    await page.goto(base + '/Default.aspx'); await page.click('a[href="Search.aspx"]');
    if (workflow === 'W2' || workflow === 'W3') {
      await Promise.all([page.waitForLoadState('load'), page.selectOption('#ctl00_Content_ddlJurisdiction', W2.j)]);
      await page.waitForFunction(() => document.querySelectorAll('#ctl00_Content_ddlType option').length > 1);
      await page.selectOption('#ctl00_Content_ddlType', W2.t);
      await Promise.all([page.waitForNavigation(), page.click('#ctl00_Content_btnSearch')]);
      for (let i = 0; i < 2; i++) await clickAndSettle("a[href*=\"Sort$Title\"]");
    }
  }
  async function clickAndSettle(sel) {
    const before = await page.content();
    const nav = page.waitForNavigation({ timeout: 4000 }).catch(() => null);
    await page.click(sel);
    await nav;
    // async (UpdatePanel) mode changes the DOM without navigating: wait for the content to differ
    for (let i = 0; i < 60 && (await page.content()) === before; i++) await page.waitForTimeout(50);
  }
  const info = async () => { const t = await page.textContent('body'); const m = t.match(/\(page (\d+) of (\d+)\)/); return m ? [parseInt(m[1]), parseInt(m[2]), t] : [0, 0, t]; };
  const links = async () => (await page.$$eval('a[href*="Page$"]', as => as.map(a => parseInt(a.getAttribute('href').match(/Page\$(\d+)/)[1]))));
  async function goto(target) {
    let [cur] = await info();
    while (cur !== target) {
      const ls = (await links()).filter(x => x > cur && x <= target);
      await clickAndSettle(`a[href*="Page$${Math.max(...ls)}'"]`);
      [cur] = await info();
    }
  }
  let target = resume === 'resume' && fs.existsSync(ck) ? JSON.parse(fs.readFileSync(ck)).next_page : 1;
  await fresh(); if (target > 1) await goto(target);
  for (;;) {
    let [cur, total, text] = await info();
    if (text.includes('timed out') || cur === 0) { restarts++; await fresh(); if (target > 1) await goto(target); continue; }
    if (cur !== target) { await goto(target); continue; }
    pf.write(JSON.stringify({ kind: 'results', page: cur, text: await page.content() }) + '\n');
    if (workflow === 'W3') {
      const ids = await page.$$eval('a[id$="_lnkDownload"]', as => as.map(a => a.id));
      for (const id of ids) {
        try {
          const [d] = await Promise.all([page.waitForEvent('download', { timeout: 8000 }), page.click('#' + id)]);
          await d.saveAs(path.join(out, 'attachments', `p${cur}-${id}.pdf`));
        } catch (e) { /* counted as a missing attachment */ }
      }
      if (cur === 1) {
        for (let k = 0; k < 10; k++) {
          await clickAndSettle(`a[href*="Select$${k}'"]`);
          pf.write(JSON.stringify({ kind: 'detail', page: cur, text: await page.content() }) + '\n');
          await Promise.all([page.waitForNavigation(), page.click('#ctl00_Content_btnBack')]);
        }
      }
    }
    fs.writeFileSync(ck, JSON.stringify({ next_page: cur + 1 }));
    target = cur + 1;
    if (cur >= total) break;
    const ls = (await links()).filter(x => x > cur && x <= target);
    await clickAndSettle(`a[href*="Page$${Math.max(...ls)}'"]`);
  }
  fs.writeFileSync(path.join(out, 'run.json'), JSON.stringify({ requests, restarts }));
  await browser.close();
})().catch(e => { console.error('driver error: ' + e); process.exit(1); });
