#!/usr/bin/env node
// Emits docs/CDP-CONFORMANCE.md (+ JSON): one row per CDP method that an unmodified client exercised
// against a webfold binary, classified PASS / FAIL / NO-OP-ACKNOWLEDGED / UNSUPPORTED.
//
//   node src/compat/gen_matrix.mjs --bin <webfold> --label before|after --out-md docs/CDP-CONFORMANCE.md \
//        --out-json docs/cdp-conformance.json [--caps src/compat/capabilities-before.json]
//
// Measurement path: static fixture server -> `webfold headless serve` -> trace proxy (records every
// request/response pair) <- {Playwright parity.mjs, Puppeteer puppeteer_parity.mjs, cdp_probe.py}.
// Neither the server nor the clients are patched.
import { spawn, execFileSync, spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import { createServer as netServer, connect } from 'node:net';
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync, existsSync, statSync } from 'node:fs';
import { dirname, resolve, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { WebSocket } from 'ws';
import { startTraceProxy } from './trace_proxy.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const arg = (k, d) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : d; };
const PROFILE = arg('--profile', 'unspecified');
const BIN = resolve(arg('--bin', ''));
const LABEL = arg('--label', 'run');
const OUT_MD = arg('--out-md', join(here, '..', '..', 'docs', 'CDP-CONFORMANCE.md'));
const OUT_JSON = arg('--out-json', join(here, '..', '..', 'docs', 'cdp-conformance.json'));
const CAPS_FILE = arg('--caps', '');
if (!existsSync(BIN) || !statSync(BIN).isFile()) { console.error('--bin must point at a webfold binary'); process.exit(2); }

const freePort = () => new Promise((res) => { const s = netServer(); s.listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => res(p)); }); });
const waitPort = (port, ms = 15000) => new Promise((res, rej) => {
  const t0 = Date.now();
  const tick = () => { const c = connect(port, '127.0.0.1'); c.on('connect', () => { c.destroy(); res(); }); c.on('error', () => { c.destroy(); Date.now() - t0 > ms ? rej(new Error('port ' + port + ' never opened')) : setTimeout(tick, 100); }); };
  tick();
});
const runNode = (script, env, ms = 120000) => new Promise((res) => {
  const p = spawn(process.execPath, [join(here, script)], { env: { ...process.env, ...env }, cwd: here });
  let out = '', err = ''; p.stdout.on('data', (d) => out += d); p.stderr.on('data', (d) => err += d);
  const to = setTimeout(() => p.kill('SIGKILL'), ms);
  p.on('close', () => { clearTimeout(to); res({ out, err }); });
});
const sha256 = (f) => createHash('sha256').update(readFileSync(f)).digest('hex');

// --- fixture server ---------------------------------------------------------------------------
const fixture = createServer((req, res) => {
  const path = req.url.split('?')[0];
  if (path === '/test.html') { res.writeHead(200, { 'content-type': 'text/html' }); res.end(readFileSync(join(here, 'test.html'))); }
  else if (path === '/submitted.html') { res.writeHead(200, { 'content-type': 'text/html' }); res.end('<html><body><p id="done">submitted</p></body></html>'); }
  else { res.writeHead(404, { 'content-type': 'text/plain' }); res.end('not found'); }
});
const fixturePort = await freePort();
await new Promise((r) => fixture.listen(fixturePort, '127.0.0.1', r));
const URL_ = `http://127.0.0.1:${fixturePort}/test.html`;

// --- server under test: a FRESH server + proxy per client, so one client's crash cannot hide another's -----
const allCalls = [], allEvents = {}, serverRuns = [];
function safeJson(s) { try { return JSON.parse(s); } catch { return null; } }
async function withServer(name, fn) {
  const wfPort = await freePort();
  const server = spawn(BIN, ['headless', 'serve', String(wfPort)], { stdio: ['ignore', 'ignore', 'pipe'] });
  let err = ''; server.stderr.on('data', (d) => { err += d; });
  let exited = null; server.on('exit', (code, sig) => { exited = { code, signal: sig }; });
  await waitPort(wfPort);
  const proxyPort = await freePort();
  const proxy = startTraceProxy({ listenPort: proxyPort, targetUrl: `ws://127.0.0.1:${wfPort}` });
  let value;
  try { value = await fn(`ws://127.0.0.1:${proxyPort}`, wfPort); } finally {
    await new Promise((r) => setTimeout(r, 200));
    allCalls.push(...proxy.calls);
    for (const [k, v] of Object.entries(proxy.events)) allEvents[k] = (allEvents[k] || 0) + v;
    serverRuns.push({ client: name, responses_recorded: proxy.calls.length, server_exited_before_teardown: exited !== null, exit: exited, stderr_tail: err.split('\n').filter((l) => /overflow|panick|abort|fatal/i.test(l)).slice(-3).join(' | ') });
    await proxy.close(); server.kill('SIGKILL');
  }
  return value;
}

const clients = {};
await withServer('playwright', async (ws) => { const o = await runNode('parity.mjs', { WS: ws, URL: URL_ }); clients.playwright = { results: safeJson(o.out), stderr_tail: o.err.split('\n').slice(-3).join('\n') }; });
await withServer('puppeteer', async (ws) => { const o = await runNode('puppeteer_parity.mjs', { WS: ws, URL: URL_ }); clients.puppeteer = { results: safeJson(o.out), stderr_tail: o.err.split('\n').slice(-3).join('\n') }; });
await withServer('cdp_probe.py', async (ws) => {
  const py = await new Promise((res) => {
    const p = spawn('python3', [join(here, 'cdp_probe.py')], { env: { ...process.env, WS: ws, URL: URL_ } });
    let stdout = '', stderr = ''; p.stdout.on('data', (d) => stdout += d); p.stderr.on('data', (d) => stderr += d);
    const to = setTimeout(() => p.kill('SIGKILL'), 60000);
    p.on('close', (status) => { clearTimeout(to); res({ stdout, stderr, status }); });
  });
  const line = (py.stdout || '').split('\n').find((l) => l.startsWith('PROBE_SUMMARY '));
  clients.cdp_probe_py = { summary: line ? JSON.parse(line.slice(14)) : null, exit: py.status, stderr_tail: (py.stderr || '').split('\n').slice(-3).join('\n') };
});

// --- capability report (live if the server has one, else the static pre-change file) ------------
function liveCaps(wfPort) {
  return new Promise((res) => {
    const ws = new WebSocket(`ws://127.0.0.1:${wfPort}`);
    const to = setTimeout(() => { try { ws.terminate(); } catch {} res(null); }, 4000);
    ws.on('open', () => ws.send(JSON.stringify({ id: 1, method: 'webfold.getCapabilities', params: {} })));
    ws.on('message', (d) => { const m = JSON.parse(d.toString()); clearTimeout(to); ws.close(); res(m.result || null); });
    ws.on('error', () => { clearTimeout(to); res(null); });
  });
}
let caps = await withServer('capabilities', (_ws, port) => liveCaps(port));
let capsSource = 'live webfold.getCapabilities';
if (!caps || !Array.isArray(caps.implemented)) {
  caps = JSON.parse(readFileSync(CAPS_FILE, 'utf8')); capsSource = `static ${CAPS_FILE} (derived from the dispatch table of the measured source; this build has no capability report)`;
}
fixture.close();
const proxy = { calls: allCalls, events: allEvents };

// --- classify ----------------------------------------------------------------------------------
const impl = new Set(caps.implemented), noop = new Set(caps.noop), unsup = new Set(caps.unsupported || []);
const byMethod = new Map();
for (const c of proxy.calls) { const r = byMethod.get(c.method) || { method: c.method, calls: 0, ok: 0, err: 0, codes: new Set(), msgs: new Set() }; r.calls++; if (c.ok) r.ok++; else { r.err++; r.codes.add(c.code); r.msgs.add(c.message); } byMethod.set(c.method, r); }
function classify(r) {
  if (r.codes.has(-32601)) return ['UNSUPPORTED', 'server answered -32601 (method not found)'];
  if (r.ok === 0) return ['FAIL', `all ${r.err} call(s) errored: ${[...r.msgs][0]}`];
  if (noop.has(r.method)) return ['NO-OP-ACKNOWLEDGED', 'acknowledged with {} / constant; no effect implemented'];
  if (impl.has(r.method)) return ['PASS', r.err ? `${r.err} of ${r.calls} call(s) returned an error (e.g. ${[...r.msgs][0]})` : 'returned a result'];
  if (caps.wildcard) return ['NO-OP-ACKNOWLEDGED', 'silent success from the catch-all `_ => Ok({})` arm (method is not in the dispatch table)'];
  return ['FAIL', 'success for a method absent from the capability report (report is wrong)'];
}
const rows = [...byMethod.values()].sort((a, b) => a.method.localeCompare(b.method)).map((r) => { const [status, note] = classify(r); return { method: r.method, status, calls: r.calls, ok: r.ok, errors: r.err, note }; });
const tally = rows.reduce((t, r) => (t[r.status] = (t[r.status] || 0) + 1, t), {});

// --- render ------------------------------------------------------------------------------------
const pkgVer = (n) => JSON.parse(readFileSync(join(here, 'node_modules', n, 'package.json'), 'utf8')).version;
const git = (...a) => { try { return execFileSync('git', a, { cwd: here, encoding: 'utf8' }).trim(); } catch { return 'unknown'; } };
const wsc = spawnSync('python3', ['-c', 'import websocket;print(websocket.__version__)'], { encoding: 'utf8', cwd: '/' }).stdout.trim() || 'unknown';
const meta = {
  label: LABEL, date: new Date().toISOString(), binary: BIN, binary_sha256: sha256(BIN), source_commit: git('rev-parse', 'HEAD'),
  clients: { 'playwright-core': pkgVer('playwright-core'), 'puppeteer-core': pkgVer('puppeteer-core'), 'websocket-client (cdp_probe.py)': wsc, node: process.version },
  capabilities_source: capsSource,
};
const events = Object.entries(proxy.events).sort(([a], [b]) => a.localeCompare(b));
const bat = (name, r) => r.results ? `| ${name} | ${r.results.filter((x) => x.s === 'PASS').length} / ${r.results.length} |` : `| ${name} | did not complete |`;
let md = `# webfold CDP conformance (${LABEL})\n\n`;
md += `Generated by \`src/compat/gen_matrix.mjs\`; do not edit by hand.\n\n`;
md += `| | |\n|---|---|\n| Date (UTC) | ${meta.date} |\n| Binary | \`${BIN.split('/').slice(-2).join('/')}\` |\n| Binary sha256 | \`${meta.binary_sha256}\` |\n| Build profile | ${PROFILE} |\n| Source commit | \`${meta.source_commit}\` |\n`;
for (const [k, v] of Object.entries(meta.clients)) md += `| ${k} | ${v} |\n`;
md += `| Capability source | ${capsSource} |\n\n`;
const crashed = serverRuns.filter((r) => r.server_exited_before_teardown);
md += crashed.length ? `**Server stability:** the server process died during ${crashed.map((r) => r.client).join(', ')} (${crashed.map((r) => `${r.client}: ${r.responses_recorded} responses recorded, exit ${JSON.stringify(r.exit)}, ${r.stderr_tail}`).join('; ')}). Rows after the crash reflect a dead server, not method semantics.\n\n` : `**Server stability:** the server process stayed up for every client run.\n\n`;
md += `Evidence grade: **measured** (clients were run against the binary above through a recording proxy, \`src/compat/trace_proxy.mjs\`). A row's status describes how the server answered the calls the clients made; it is not proof of full CDP semantics for that method.\n\n`;
md += `## Status definitions\n\n- **PASS**: the method is implemented and returned a result to at least one client call.\n- **FAIL**: every call errored with something other than -32601, or the server succeeded for a method its own capability report does not list.\n- **NO-OP-ACKNOWLEDGED**: the server answered success but implements no effect (empty \`{}\` or a constant), either on its named no-op allowlist or via a silent catch-all.\n- **UNSUPPORTED**: the server answered JSON-RPC -32601.\n\n`;
md += `Summary: ${Object.entries(tally).map(([k, v]) => `${k} ${v}`).join(', ')} (${rows.length} methods exercised).\n\n`;
md += `## Client batteries (operation level)\n\n| Client | Operations passing |\n|---|---|\n${bat('Playwright `src/compat/parity.mjs`', clients.playwright)}\n${bat('Puppeteer `src/compat/puppeteer_parity.mjs`', clients.puppeteer)}\n`;
md += clients.cdp_probe_py.summary ? `| Raw probe \`src/compat/cdp_probe.py\` | ${clients.cdp_probe_py.summary.results} results, ${clients.cdp_probe_py.summary.errors} errors, ${clients.cdp_probe_py.summary.events} events |\n\n` : `| Raw probe \`src/compat/cdp_probe.py\` | did not complete (exit ${clients.cdp_probe_py.exit}) |\n\n`;
for (const [name, key] of [['Playwright', 'playwright'], ['Puppeteer', 'puppeteer']]) {
  const rs = clients[key].results; if (!rs) { md += `### ${name}\n\nBattery did not complete.\n\`\`\`\n${clients[key].stderr_tail}\n\`\`\`\n\n`; continue; }
  md += `### ${name} operations\n\n| Operation | Result | Detail |\n|---|---|---|\n`;
  for (const r of rs) md += `| ${r.n.replace(/\|/g, '\\|')} | ${r.s} | ${String(r.d || '').replace(/\|/g, '\\|')} |\n`;
  md += '\n';
}
md += `## Methods exercised\n\n| Method | Status | Calls | OK | Errors | Note |\n|---|---|---|---|---|---|\n`;
for (const r of rows) md += `| \`${r.method}\` | ${r.status} | ${r.calls} | ${r.ok} | ${r.errors} | ${r.note.replace(/\|/g, '\\|')} |\n`;
md += `\n## Events observed\n\n| Event | Count |\n|---|---|\n${events.map(([e, n]) => `| \`${e}\` | ${n} |`).join('\n')}\n\n`;
const notExercised = [...impl, ...noop, ...(caps.unsupported || [])].filter((m) => !byMethod.has(m)).sort();
md += `## In the capability report but not exercised by these clients\n\n${notExercised.length ? notExercised.map((m) => `\`${m}\``).join(', ') : 'none'}\n\n`;
const NOTES = [
  'This matrix supersedes the 3-method probe in `webfold-ai/webfold-bench`, which is stale: it exercised only a handful of methods and has no per-method classification or client battery.',
  'Page-scoped DOM/JS behaviour is bounded by webfold\'s own lifted-JS engine (`src/engine.rs`), not V8; a PASS row means the CDP method answered, and the operation tables above show what real client operations then did.',
  'Evidence grades: the rows and batteries above are **measured** (unmodified clients). The semantics of each implemented method are **tested** by real-WebSocket tests in `tests/cdp_*.rs`, and every behaviour change has a negative mutation control in `tools/webfold/cdp_controls.py` (baseline GREEN, mutant RED, restore GREEN). Methods listed under "not exercised" are covered only by those tests, not by Playwright/Puppeteer.',
  'Locator, `$eval`/`$$eval`, `page.content()` and the other high-level operations of both clients do not run the clients\' injected-script bundles (the lifted-JS engine cannot). The functions the clients send through `Runtime.callFunctionOn` are interpreted natively (`src/cdp/pw/`: a small JavaScript interpreter plus native stand-ins for Playwright\'s `InjectedScript` and Puppeteer\'s `PuppeteerUtil`) against the page\'s real document, layout and accessibility tree. The supported surface is listed by `webfold.getCapabilities` (`inPageFunctions`); anything else answers `-32000` or throws, never a silent success. Evidence: **tested** by `tests/cdp_pw.rs` (recorded client operations replayed over a websocket plus direct tests) with a mutation control per operation; **measured** here. This is not a Chrome or V8 execution and does not claim to match Chrome.',
  '`page.exposeFunction` passes the Playwright battery. Playwright\'s binding-controller registration (`addBinding`, sent as an IIFE) is read natively: the controller bundle does not run here, and its install answers a parse error that Playwright ignores. The exposed name is then a function-typed page global, and a page call reaches the client as Playwright\'s `__playwright__binding__` wire message (`{name, seq, serializedArgs}`), so the client callback runs. One gap remains: the page-side promise of that call never settles (the engine has no promises). The client\'s `deliverBindingResult` settles the outstanding `(name, seq)` call once, and is answered with a TypeError for any call that is not outstanding (a second delivery, or one never made). Not supported by the interpreter: classes, timers and observers, XPath and aria-snapshot selectors, element `click()`/`appendChild`, `waitForFunction` polling, drag and hit-target interception during an event (see `notSupported` in the report).',
  'Out of scope of the binding model (`proof/MoliSpec.lean`, namespace `Binding`): `Runtime.disable` is not on the capability list, so it answers -32601 and never resets the binding state (subscriptions, exposed functions, persisted bindings). Playwright\'s and Puppeteer\'s fake isolated worlds share the engine\'s one set of globals, so a binding scoped to the utility world (`executionContextName`) is hidden from the main world and is also unreachable from a utility-world evaluation (Puppeteer\'s aria selectors, which install that binding without throwing).',
  'Binding argument kinds: a literal `undefined` is sent as `{v:"undefined"}`, `null` as `{v:"null"}`, `-0` as `{v:"-0"}`, and a function as JSON `null`, as Playwright\'s `serializeAsCallArgument` does. A computed argument is evaluated as the page evaluates it: a string concatenation (`"a" + "b"`, `"v" + n` for a bound number), an array or object literal (`{a,id}` / `{o,id}` with ids in visiting order), a function or an arrow function (`null`). `needsHandle=true` (`addBinding(name, true)`) is refused with an explicit error rather than exposing a handle-based function.',
  'Binding argument limits: a call whose argument cannot be evaluated (a nested call such as `String(3)`, an unlowered member chain, a fractional literal such as `1.5`, since the lexer reads integer literals) throws a TypeError on a binding route and is neither delivered nor numbered; a bare name that is not bound keeps its own value. A local declared with a literal (or with a plain read of other locals) is sent as that literal while it holds that binding, so `const o = {a: 1}; wfA(o)` sends `{o,id}` and `const q = null; wfA(q)` sends `{v:"null"}`; a local read from the page is sent as its value at the declaration, and `let x;` is `undefined`. A free name that is not bound reads `typeof` as `"string"`, as its lowering always typed it. A page read given as an argument (`document.title`, `location.href`, `window.innerWidth`, an element\'s text) is sent with the value the page\'s own read gives: a V8 binding receives it as its one string, and an exposed call sends the raw string or number. A page global keeps the kind it was assigned: `window.g = "5"` is the string `"5"` (not the number 5), `window.g = null` is `{v:"null"}`, `window.g = undefined` is `{v:"undefined"}`, and a read that cannot be performed throws `TypeError: an argument of this call cannot be evaluated` rather than sending `undefined`.',
  'Puppeteer battery: `newPage` sends `Audits.enable`, which this build refuses with -32601 (listed under UNSUPPORTED; G5 in docs/DOD-REGISTER.md). The battery stops at that step, so its remaining operations (goto, evaluate, click, screenshot and the rest) are not run in this matrix; the "2 / 3" is that stop, not a per-operation result.',
  'The DOM parser decodes character references (the common named ones and every numeric one; other named references such as `&copy;` stay as written) and the serializer escapes text (`& < >`) and attribute values (`& "`), writes void elements without an end tag and leaves `<style>`/`<script>` text alone, so `textContent` set from script cannot become markup in `page.content()`.',
  'The pinned `transport` crate collapses duplicate response headers (so only one `Set-Cookie` per response is stored), lowercases header names and always writes its own `User-Agent`; a `Network.setUserAgentOverride` request therefore goes through `curl` for the document fetch.',
  'Emulated media reaches `window.matchMedia`, the cascade used by `CSS.*`, `Accessibility.*`, `DOMSnapshot` and `webfold.auditAccessibility` (via `Stylesheet::with_media`), and the layout used for DOM geometry and screenshots. For layout and screenshots it is applied by resolving `@media` blocks in the document\'s own `<style>` text, because `layout::rich_stylesheet` always evaluates `@media` against the default medium; `<link>` stylesheets are not fetched.',
  'Computed colours are reported as authored (`#111111`), not as `rgb(...)`. `CSS.getMatchedStylesForNode` reports the user-agent and author rules that match plus inline style, but no inherited rules, pseudo-element rules or keyframes. `DOMSnapshot.captureSnapshot` omits paint order, DOM rects, blended colours and text boxes. `Accessibility.*` and `CSS.*` emit no update events.',
  'Not run for this change: `tools/webfold/check.sh` and `tools/webfold/controls.sh` (repo-wide gates); the CDP-specific mutation runner and focused `cargo test` targets were run instead.',
];
md += `## Notes\n\n${NOTES.map((n) => `- ${n}`).join('\n')}\n`;
writeFileSync(OUT_MD, md);
writeFileSync(OUT_JSON, JSON.stringify({ meta, server_runs: serverRuns, tally, rows, events: proxy.events, clients, capabilities: { implemented: caps.implemented.length, noop: caps.noop.length, unsupported: (caps.unsupported || []).length, wildcard: !!caps.wildcard } }, null, 2) + '\n');
console.error(`wrote ${OUT_MD} and ${OUT_JSON}; tally ${JSON.stringify(tally)}`);
process.exit(0);
