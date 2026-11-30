// Dev helper: run ONE battery against a webfold binary with a full wire dump.
//   node src/compat/dev_run.mjs <webfold-bin> <parity.mjs|puppeteer_parity.mjs> <trace.jsonl>
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { createServer as netServer } from 'node:net';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { startTraceProxy } from './trace_proxy.mjs';
const here = dirname(fileURLToPath(import.meta.url));
const [bin, script, trace] = process.argv.slice(2);
process.env.TRACE_FILE = trace;
const free = () => new Promise((r) => { const s = netServer(); s.listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => r(p)); }); });
const fx = createServer((q, r) => { const p = q.url.split('?')[0]; if (p === '/test.html') { r.writeHead(200, { 'content-type': 'text/html' }); r.end(readFileSync(join(here, 'test.html'))); } else { r.writeHead(404); r.end('nf'); } });
const fp = await free(); await new Promise((r) => fx.listen(fp, '127.0.0.1', r));
const wp = await free(); const srv = spawn(bin, ['headless', 'serve', String(wp)], { stdio: ['ignore', 'ignore', 'inherit'] });
await new Promise((r) => setTimeout(r, 700));
const pp = await free(); const proxy = startTraceProxy({ listenPort: pp, targetUrl: `ws://127.0.0.1:${wp}` });
const c = spawn(process.execPath, [join(here, script)], { env: { ...process.env, WS: `ws://127.0.0.1:${pp}`, URL: `http://127.0.0.1:${fp}/test.html` }, stdio: ['ignore', 'ignore', 'inherit'] });
await new Promise((r) => c.on('close', r));
await proxy.close(); srv.kill('SIGKILL'); fx.close(); process.exit(0);
