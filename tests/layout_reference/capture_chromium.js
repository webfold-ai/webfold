// Captures Chromium's element geometry for every fixture in ./fixtures and writes ./chromium.json.
//
// Usage:  node tests/layout_reference/capture_chromium.js
// Overrides (optional):
//   PLAYWRIGHT_CORE  path to a playwright-core package directory
//                    (default: /opt/node-tools/node_modules/playwright-core)
//   CHROMIUM         path to a Chromium binary
//                    (default: /opt/pw-browsers/chromium-1194/chrome-linux/chrome)
//
// Each element in document.querySelectorAll('*') order gets index `i`. Because every fixture
// spells out <html><head><body> explicitly, that index matches webfold's DOM arena index
// (creation order), which is how the Rust example pairs boxes up.

const fs = require('fs');
const path = require('path');

const pwDir = process.env.PLAYWRIGHT_CORE || '/opt/node-tools/node_modules/playwright-core';
const { chromium } = require(pwDir);
const pwVersion = require(path.join(pwDir, 'package.json')).version;
const executablePath =
  process.env.CHROMIUM || '/opt/pw-browsers/chromium-1194/chrome-linux/chrome';

const VIEWPORT = { width: 800, height: 600 };
const here = __dirname;
const fixtureDir = path.join(here, 'fixtures');
const outPath = path.join(here, 'chromium.json');

async function main() {
  const names = fs
    .readdirSync(fixtureDir)
    .filter((f) => f.endsWith('.html'))
    .sort();

  const browser = await chromium.launch({
    executablePath,
    headless: true,
    args: [
      '--headless',
      '--no-sandbox',
      '--disable-gpu',
      '--font-render-hinting=none',
      '--disable-lcd-text',
      '--force-device-scale-factor=1',
    ],
  });

  const chromiumVersion = browser.version();
  const fixtures = {};
  try {
    for (const file of names) {
      const html = fs.readFileSync(path.join(fixtureDir, file), 'utf8');
      const page = await browser.newPage({ viewport: VIEWPORT, deviceScaleFactor: 1 });
      await page.setContent(html, { waitUntil: 'load' });
      const elements = await page.evaluate(() => {
        const all = Array.from(document.querySelectorAll('*'));
        return all.map((el, i) => {
          const cs = getComputedStyle(el);
          const r = el.getBoundingClientRect();
          const inHead = !!el.closest('head');
          return {
            i,
            tag: el.tagName.toLowerCase(),
            rendered: !inHead && cs.display !== 'none',
            x: round3(r.left + window.scrollX),
            y: round3(r.top + window.scrollY),
            w: round3(r.width),
            h: round3(r.height),
          };
          function round3(v) {
            return Math.round(v * 1000) / 1000;
          }
        });
      });
      fixtures[file.replace(/\.html$/, '')] = elements;
      await page.close();
    }
  } finally {
    await browser.close();
  }

  const out = {
    generator: 'tests/layout_reference/capture_chromium.js',
    chromium: chromiumVersion,
    playwright_core: pwVersion,
    viewport: VIEWPORT,
    font: 'Liberation Sans',
    fixtures,
  };
  fs.writeFileSync(outPath, JSON.stringify(out, null, 1) + '\n');
  console.log(`wrote ${outPath} (${names.length} fixtures)`);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
