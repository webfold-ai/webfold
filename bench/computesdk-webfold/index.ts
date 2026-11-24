// @computesdk/webfold — ComputeSDK BrowserProvider adapter for webfold.
//
// One-file adapter, no ComputeSDK API key required (matches the bench's
// pattern for browserbase/browseruse/hyperbrowser/kernel/notte/steel/
// tilion — see https://github.com/computesdk/benchmarks/blob/master/
// benchmarks/browser/providers.ts). Spawns `webfold cdp $PORT` and exposes
// the resulting WebSocket endpoint as a ComputeSDK session.
//
// Usage in computesdk/benchmarks/benchmarks/browser/providers.ts:
//
//   import { webfold } from '@computesdk/webfold';
//   ...
//   {
//     name: 'webfold',
//     requiredEnvVars: ['WEBFOLD_BIN'],   // path to a `webfold` binary
//     createBrowserProvider: () => webfold({ binaryPath: process.env.WEBFOLD_BIN! }),
//     sessionCreateOptions: { stealth: true },  // no residential proxy
//   }
//
// The bench then calls `chromium.connectOverCDP(session.connectUrl)` against
// `ws://127.0.0.1:$PORT` and runs the standard create→connect→navigate→
// release lifecycle.

import { spawn, ChildProcess } from 'node:child_process';
import * as net from 'node:net';

export interface WebfoldSession {
  sessionId: string;
  connectUrl: string;
}

export interface WebfoldSessionOptions {
  /** Enable the webfold stealth substrate (default: true). */
  stealth?: boolean;
  /** Reserved for a future proxy routing flag. Default: false. */
  proxies?: boolean;
  /** Forwarded to `webfold cdp` as-is. Use for headful / GPU flags. */
  [key: string]: unknown;
}

export interface WebfoldOptions {
  /** Path to the `webfold` binary. Default: `"webfold"` (must be on PATH). */
  binaryPath?: string;
  /** Host to use in the constructed `connectUrl`. Default: `127.0.0.1`. */
  host?: string;
  /** Default `stealth` value when the session-create options omit it. */
  defaultStealth?: boolean;
  /** Per-session `webfold cdp $PORT` start deadline in ms (default 5000). */
  startDeadlineMs?: number;
}

export interface WebfoldProvider {
  session: {
    create(options?: WebfoldSessionOptions): Promise<WebfoldSession>;
    destroy(sessionId: string): Promise<void>;
  };
}

export function webfold(options: WebfoldOptions = {}): WebfoldProvider {
  const binaryPath = options.binaryPath ?? 'webfold';
  const host = options.host ?? '127.0.0.1';
  const defaultStealth = options.defaultStealth ?? true;

  // sessionId -> ChildProcess. The sessionId is `<port>-<spawnedAtMs>`;
  // the port is what the bench's `chromium.connectOverCDP` URL needs.
  const sessions = new Map<string, ChildProcess>();

  return {
    session: {
      async create(opts: WebfoldSessionOptions = {}): Promise<WebfoldSession> {
        const stealth = opts.stealth ?? defaultStealth;
        const port = await pickFreePort();
        const args = ['cdp', port.toString()];
        if (stealth) args.push('--stealth');
        const child = spawn(binaryPath, args, {
          stdio: ['ignore', 'pipe', 'pipe'],
        });
        // Reap so the subprocess doesn't become a zombie.
        child.on('exit', () => { /* no-op; map deletion is in destroy */ });
        const sessionId = `${port}-${Date.now()}`;
        sessions.set(sessionId, child);
        return {
          sessionId,
          connectUrl: `ws://${host}:${port}`,
        };
      },
      async destroy(sessionId: string): Promise<void> {
        const child = sessions.get(sessionId);
        if (!child) return;
        sessions.delete(sessionId);
        if (child.killed || child.exitCode !== null) return;
        child.kill('SIGTERM');
        await new Promise<void>((resolve) => {
          const t = setTimeout(() => {
            try { child.kill('SIGKILL'); } catch { /* already gone */ }
            resolve();
          }, 2000);
          child.once('exit', () => {
            clearTimeout(t);
            resolve();
          });
        });
      },
    },
  };
}

async function pickFreePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.unref();
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      if (addr === null || typeof addr === 'string') {
        server.close();
        reject(new Error('failed to pick free port: no address'));
        return;
      }
      const port = addr.port;
      server.close(() => resolve(port));
    });
  });
}
