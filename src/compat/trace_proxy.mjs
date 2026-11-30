// Transparent CDP WebSocket proxy that records, per CDP method, how the server answered.
// Lets us measure an UNMODIFIED webfold build with UNMODIFIED clients (no server patch).
import { WebSocketServer, WebSocket } from 'ws';
import { appendFileSync } from 'node:fs';

// TRACE_FILE=<path> additionally appends every raw frame (both directions) as JSONL for debugging.

const dump = (dir, text) => { if (process.env.TRACE_FILE) appendFileSync(process.env.TRACE_FILE, JSON.stringify({ dir, msg: text }) + '\n'); };

export function startTraceProxy({ listenPort, targetUrl }) {
  const calls = []; // {method, ok, code, message, empty}
  const events = {}; // event method -> count
  const wss = new WebSocketServer({ port: listenPort, host: '127.0.0.1' });
  wss.on('connection', (client) => {
    const upstream = new WebSocket(targetUrl);
    const pending = new Map(); // id -> method (ids are per-connection)
    const queue = [];
    upstream.on('open', () => { for (const q of queue) upstream.send(q); queue.length = 0; });
    client.on('message', (data) => {
      const text = data.toString(); dump('c2s', text);
      try { const m = JSON.parse(text); if (m.id !== undefined && m.method) pending.set(m.id, { method: m.method, params: m.params }); } catch {}
      if (upstream.readyState === WebSocket.OPEN) upstream.send(text); else queue.push(text);
    });
    upstream.on('message', (data) => {
      const text = data.toString(); dump('s2c', text);
      try {
        const m = JSON.parse(text);
        if (m.id === undefined && m.method) events[m.method] = (events[m.method] || 0) + 1;
        if (m.id !== undefined && pending.has(m.id)) {
          const { method } = pending.get(m.id); pending.delete(m.id);
          if (m.error) calls.push({ method, ok: false, code: m.error.code, message: String(m.error.message || '').slice(0, 160) });
          else calls.push({ method, ok: true, empty: m.result && typeof m.result === 'object' && Object.keys(m.result).length === 0 });
        }
      } catch {}
      if (client.readyState === WebSocket.OPEN) client.send(text);
    });
    client.on('close', () => upstream.close());
    upstream.on('close', () => client.close());
    upstream.on('error', () => client.close());
    client.on('error', () => upstream.close());
  });
  return { calls, events, close: () => new Promise((r) => wss.close(() => r())) };
}
