#!/usr/bin/env node
// Thin process harness for the pinned Maxun core. It launches a supplied
// local Chromium and calls the product's Interpreter; it contains no scrape
// or extraction implementation.
const fs = require("fs");
const path = require("path");

const [workflowPath, baseUrl] = process.argv.slice(2);
if (!workflowPath || !baseUrl) {
  throw new Error("usage: maxun-core-runner.js WORKFLOW_JSON BASE_URL");
}

const root = process.env.MAXUN_CORE_ROOT || path.resolve(__dirname, "../upstream/maxun/maxun-core");
const { chromium } = require(path.join(root, "node_modules/playwright-core"));
const Interpreter = require(path.join(root, "build/index.js")).default;
const workflow = JSON.parse(fs.readFileSync(workflowPath, "utf8"));
const results = [];

(async () => {
  const browser = await chromium.launch({
    executablePath: process.env.MAXUN_CHROMIUM || "/usr/bin/chromium",
    headless: true,
    args: ["--no-sandbox", "--disable-dev-shm-usage"],
  });
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
    const interpreter = new Interpreter(workflow, {
      type: "extract",
      maxRepeats: 2,
      maxConcurrency: 1,
      serializableCallback: (result) => { results.push(result); },
      binaryCallback: () => {},
      debug: false,
    });
    await interpreter.run(page, { targetUrl: `${baseUrl}/t3_dynamic.html` });
    await interpreter.cleanup();
    process.stdout.write(`${JSON.stringify({ workflow: path.basename(workflowPath), results })}\n`);
  } finally {
    await browser.close();
  }
})().catch((error) => {
  console.error(error.stack || String(error));
  process.exitCode = 1;
});
