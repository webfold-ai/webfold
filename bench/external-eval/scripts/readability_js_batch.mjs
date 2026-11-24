// Mozilla readability.js (@mozilla/readability 0.6.0) on jsdom, one JSON line in per page.
// stdin : lines {"id": str, "html": str}   (html already decoded by the Python harness)
// stdout: lines {"id": str, "text": str, "error": str|null}  (text = Readability article.textContent)
import { createInterface } from 'node:readline';
import { JSDOM } from 'jsdom';
import { Readability } from '@mozilla/readability';

const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
for await (const line of rl) {
  if (!line.trim()) continue;
  const { id, html } = JSON.parse(line);
  let text = '', error = null;
  try {
    const dom = new JSDOM(html);
    const article = new Readability(dom.window.document).parse();
    text = article && article.textContent ? article.textContent : '';
  } catch (e) {
    error = `${e.name}: ${String(e.message).slice(0, 160)}`;
  }
  process.stdout.write(JSON.stringify({ id, text, error }) + '\n');
}
