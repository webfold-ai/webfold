// The axe-core side of the bench: axe-core 4.14.0 in a real Chromium, one page per fixture.
//
// Usage: node axe_runner.js <jobs.json> <out.json>
//
// The jobs file is {"rules": ["rule-id", ...], "jobs": [{"name": "...", "url": "..."}, ...]}.
// Every rule id is passed to axe as an explicit `runOnly` list, so the rules axe-core ships
// disabled (audio-caption, identical-links-same-purpose, meta-refresh-no-exceptions) run too:
// the bench compares webfold's port with axe-core rule by rule, and a rule axe does not run is
// a rule the bench cannot compare.
//
// The output file is {"axe_version": "...", "results": [{"name", "url", "violations": [...],
// "incomplete": [...], "passes": [...], "inapplicable": [...], "error": null}, ...]}, where each
// rule list holds {"id", "nodes": n} — the rule id and how many nodes it reported.
//
// The browser is Chromium, started headless with the sandbox off (the bench runs in a
// container). No network beyond the fixture server: the page is the only URL requested.
'use strict';

const fs = require('fs');
const path = require('path');

const TOOLS = path.join(__dirname, '.tools', 'node_modules');
const AXE_PATH = path.join(TOOLS, 'axe-core', 'axe.min.js');

const CHROME_CANDIDATES = [
  process.env.AXE_BENCH_CHROME,
  '/usr/bin/chromium',
  '/usr/bin/chromium-browser',
  '/usr/bin/google-chrome',
  '/usr/bin/google-chrome-stable',
  '/opt/pw-browsers/chromium',
].filter(Boolean);

// The browser driver: `puppeteer` (which brings its own Chrome) or `puppeteer-core` (which
// needs a Chrome on the machine). The bench takes whichever is installed under `.tools/`.
function driver() {
  try {
    return require(path.join(TOOLS, 'puppeteer'));
  } catch (error) {
    return require(path.join(TOOLS, 'puppeteer-core'));
  }
}

function chromePath(puppeteer) {
  const fsx = require('fs');
  for (const candidate of CHROME_CANDIDATES) {
    try {
      fsx.accessSync(candidate, fsx.constants.X_OK);
      return candidate;
    } catch (e) {
      // try the next one
    }
  }
  // The driver may have brought its own Chrome with it.
  const own = puppeteer.executablePath();
  if (own && fsx.existsSync(own)) {
    return own;
  }
  throw new Error('no Chromium executable found; set AXE_BENCH_CHROME');
}

async function main() {
  const [jobsFile, outFile] = process.argv.slice(2);
  if (!jobsFile || !outFile) {
    throw new Error('usage: node axe_runner.js <jobs.json> <out.json>');
  }
  const spec = JSON.parse(fs.readFileSync(jobsFile, 'utf8'));
  const rules = spec.rules || [];
  const puppeteer = driver();
  const executablePath = chromePath(puppeteer);
  const browser = await puppeteer.launch({
    executablePath,
    headless: 'new',
    args: [
      '--no-sandbox',
      '--disable-dev-shm-usage',
      '--disable-gpu',
      '--autoplay-policy=no-user-gesture-required',
      '--mute-audio',
    ],
  });
  const results = [];
  let axeVersion = null;
  for (const job of spec.jobs || []) {
    const page = await browser.newPage();
    const record = {name: job.name, url: job.url, violations: [], incomplete: [], passes: [],
                    inapplicable: [], error: null};
    try {
      await page.setViewport({width: 412, height: 823, deviceScaleFactor: 1});
      await page.goto(job.url, {waitUntil: 'load', timeout: 30000});
      await page.addScriptTag({path: AXE_PATH});
      const run = await page.evaluate(async (ids) => {
        const result = await window.axe.run(document, {runOnly: {type: 'rule', values: ids}});
        const pick = list => list.map(rule => ({id: rule.id, nodes: rule.nodes.length}));
        return {
          version: window.axe.version,
          violations: pick(result.violations),
          incomplete: pick(result.incomplete),
          passes: pick(result.passes),
          inapplicable: pick(result.inapplicable),
        };
      }, rules);
      axeVersion = run.version;
      record.violations = run.violations;
      record.incomplete = run.incomplete;
      record.passes = run.passes;
      record.inapplicable = run.inapplicable;
    } catch (error) {
      record.error = String((error && error.message) || error);
    }
    results.push(record);
    await page.close();
  }
  await browser.close();
  fs.writeFileSync(outFile, JSON.stringify({axe_version: axeVersion, chrome: executablePath,
                                           results}, null, 1));
}

main().catch(error => {
  console.error('axe_runner: ' + (error && error.stack ? error.stack : error));
  process.exit(1);
});
