// Prints {url: innerText} for each URL argument using Playwright's bundled Chromium (reference for "what a browser shows").
const { chromium } = require('/opt/node-tools/node_modules/playwright');
(async () => {
  const b = await chromium.launch();
  const out = {};
  for (const u of process.argv.slice(2)) {
    const p = await b.newPage();
    try { await p.goto(u, { timeout: 20000 }); out[u] = await p.evaluate(() => document.body ? document.body.innerText : ''); }
    catch (e) { out[u] = null; }
    await p.close();
  }
  await b.close();
  console.log(JSON.stringify(out));
})();
