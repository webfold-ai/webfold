import { createRequire } from "node:module";
import { performance } from "node:perf_hooks";
import { writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { dirname, resolve } from "node:path";

const require = createRequire(import.meta.url);
const puppeteer = require(process.env.PUPPETEER_MODULE || "/home/ctown/projects/.agent-work/webfold-competitive/steel/node_modules/puppeteer-core");
const base = process.env.STEEL_URL || "http://127.0.0.1:3310";
const target = process.env.FIXTURE_URL || "http://127.0.0.1:18490/t3_dynamic.html";
const repeats = Number(process.env.REPEATS || 5);
const rows = [];

for (let i = 0; i < repeats; i += 1) {
  const started = performance.now();
  let sessionId = null;
  let browser = null;
  try {
    const created = await fetch(base + "/v1/sessions", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        dimensions: { width: 1280, height: 720 },
        headless: true,
        skipFingerprintInjection: true,
      }),
    });
    const session = await created.json();
    if (!created.ok) throw new Error("session " + created.status + ": " + JSON.stringify(session));
    sessionId = session.id;
    browser = await puppeteer.connect({ browserWSEndpoint: base.replace(/^http/, "ws") });
    const pages = await browser.pages();
    const page = pages[0];
    await page.goto(target, { waitUntil: "domcontentloaded" });
    await page.click("#next");
    await page.waitForFunction(() => document.querySelector("#status")?.textContent === "Page 2");
    const result = await page.evaluate(() => ({
      status: document.querySelector("#status")?.textContent,
      ids: [...document.querySelectorAll(".record")].map((element) => element.getAttribute("data-id")),
    }));
    rows.push({
      run: i + 1,
      ok: result.status === "Page 2" && result.ids.join(",") === "three,four",
      elapsed_ms: performance.now() - started,
      status: result.status,
      ids: result.ids,
    });
  } catch (error) {
    rows.push({ run: i + 1, ok: false, elapsed_ms: performance.now() - started, error: String(error) });
  } finally {
    if (browser) await browser.disconnect().catch(() => {});
    if (sessionId) await fetch(base + "/v1/sessions/" + sessionId + "/release", { method: "POST" }).catch(() => {});
  }
}

const output = process.env.OUTPUT || resolve(dirname(fileURLToPath(import.meta.url)), "../raw/t3-cold.json");
await writeFile(output, JSON.stringify({
  schema: 1,
  track: "T3 cold browser session workflow",
  steel_url: base,
  fixture_url: target,
  repeats,
  rows,
}, null, 2) + "\n");
