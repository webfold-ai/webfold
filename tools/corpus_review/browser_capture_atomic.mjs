// Invoke only from the documented browser runtime through the Node tool.
// This module does not launch a browser or acquire a second control surface.
import fs from 'node:fs/promises';
import path from 'node:path';
import crypto from 'node:crypto';

const digest = data => crypto.createHash('sha256').update(data).digest('hex');

async function completeRead(tab, field) {
  const observed = await tab.playwright.evaluate(field => {
    const value = field === 'html' ? document.documentElement.outerHTML : document.body?.innerText ?? '';
    if (value.length > 16 * 1024 * 1024) throw new Error('DOM character bound exceeded');
    let a = 2166136261, b = 5381;
    for (let i = 0; i < value.length; i++) { a = Math.imul(a ^ value.charCodeAt(i), 16777619); b = Math.imul(b, 33) ^ value.charCodeAt(i); }
    return { characters: value.length, checksum: [(a >>> 0), (b >>> 0)],
      chunks: Array.from({ length: Math.ceil(value.length / 40000) }, (_, i) => value.slice(i * 40000, (i + 1) * 40000)) };
  }, field);
  const value = observed.chunks.join('');
  let a = 2166136261, b = 5381;
  for (let i = 0; i < value.length; i++) { a = Math.imul(a ^ value.charCodeAt(i), 16777619); b = Math.imul(b, 33) ^ value.charCodeAt(i); }
  const assembled = [(a >>> 0), (b >>> 0)];
  const complete = observed.characters === value.length && JSON.stringify(observed.checksum) === JSON.stringify(assembled);
  return { value, complete, attempts: [{ characters: observed.characters, chunks: observed.chunks.length,
    checksum: observed.checksum, assembled_checksum: assembled, complete,
    strategy: 'atomic DOM serialization; 40000-character return chunks; noncryptographic FNV1a32+DJB2xor32 UTF16 guard; saved artifact SHA256' }] };
}

async function snapshot(tab) {
  const meta = await tab.playwright.evaluate(() => ({
    title: document.title, url: location.href,
    viewport: { width: innerWidth, height: innerHeight },
    document: { width: document.documentElement.scrollWidth, height: document.documentElement.scrollHeight },
    headings: Array.from(document.querySelectorAll('h1,h2,h3,h4,h5,h6')).map(e => ({
      level: Number(e.tagName[1]), text: e.innerText,
      visible: e.getBoundingClientRect().width > 0 && e.getBoundingClientRect().height > 0,
    })),
  }));
  const html = await completeRead(tab, 'html');
  const text = await completeRead(tab, 'text');
  return { ...meta, html: html.value, text: text.value,
    completeness: { html: html.complete, text: text.complete },
    read_checks: { html: html.attempts, text: text.attempts } };
}

export async function captureVisual(browser, row, root) {
  const id = Number(row.id);
  if (!Number.isSafeInteger(id) || id < 1) throw new Error('invalid source ID');
  const folder = path.join(root, String(id).padStart(4, '0'));
  await fs.mkdir(folder, { recursive: true });
  const receiptPath = path.join(folder, 'receipt.json');
  try {
    await fs.stat(receiptPath);
    throw new Error(`existing capture must be preserved: ${id}`);
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
  }
  const receipt = {
    schema: 2, id, requested_url: row.url,
    started_at: new Date().toISOString(), browser: 'Codex in-app browser',
    browser_version: null,
    readiness: 'navigation returned; DOM/body observed; no interaction or lazy-load scroll',
    track: 'rendered DOM and screenshots; no HTTP status exposed by this browser API',
    redistribution: 'local research capture; website rights not adjudicated',
    artifacts: {}, status: 'failed',
  };
  const tab = await browser.tabs.new();
  try {
    await tab.goto(row.url);
    const before = await snapshot(tab);
    receipt.captured_at = new Date().toISOString();
    const screenshot = await tab.screenshot({ fullPage: true });
    const viewport = await tab.screenshot({ fullPage: false });
    const after = await snapshot(tab);
    Object.assign(receipt, { final_url: before.url, title: before.title,
      viewport: before.viewport, document: before.document,
      completeness: { before: before.completeness, after: after.completeness },
      read_checks: { before: before.read_checks, after: after.read_checks },
      dom_stable: before.html === after.html, visible_text_stable: before.text === after.text,
      visible_headings: before.headings.filter(h => h.visible), status: 'observed',
      page_outcome: 'requires visual review; observed does not imply useful content',
    });
    for (const [name, content] of Object.entries({
      'rendered.html': before.html, 'visible.txt': before.text, 'page.jpg': screenshot,
      'viewport.jpg': viewport, 'after.html': after.html, 'after-visible.txt': after.text,
    })) {
      const data = typeof content === 'string' ? Buffer.from(content) : content;
      await fs.writeFile(path.join(folder, name), data);
      receipt.artifacts[name] = { path: name, bytes: data.length, sha256: digest(data) };
    }
  } catch (error) {
    receipt.error = String(error);
  } finally {
    receipt.ended_at = new Date().toISOString();
    await fs.writeFile(receiptPath, JSON.stringify(receipt, null, 2) + '\n');
    await tab.close();
  }
  return { id, status: receipt.status, title: receipt.title,
    final_url: receipt.final_url, viewport: receipt.viewport,
    visible_text_stable: receipt.visible_text_stable, error: receipt.error,
    screenshot: receipt.artifacts['page.jpg']?.path };
}
