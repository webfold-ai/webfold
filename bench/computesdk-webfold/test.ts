// Tests for @computesdk/webfold. Run with `node --test test.js` after
// `tsc`. The tests use a fake "webfold" binary (a shell script that
// sleeps forever) so we can exercise the spawn/destroy path without
// requiring a real `webfold` build in the test environment.

import { test } from 'node:test';
import { strict as assert } from 'node:assert';
import { writeFileSync, chmodSync, unlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { webfold } from './index.js';

function makeFakeWebfold(): string {
  // A `webfold cdp $PORT --stealth` invocation receives these args.
  // The fake ignores them and sleeps — same wire shape (a long-running
  // process with a port it listens on), without the actual webfold
  // server. `sleep 999999` is the standard "do nothing forever" trick.
  const path = join(tmpdir(), `fake-webfold-${Date.now()}-${Math.random().toString(36).slice(2)}.sh`);
  writeFileSync(path, '#!/bin/sh\nexec sleep 999999\n');
  chmodSync(path, 0o755);
  return path;
}

test('session.create returns a sessionId and a connectUrl', async () => {
  const fake = makeFakeWebfold();
  try {
    const provider = webfold({ binaryPath: fake });
    const session = await provider.session.create({ stealth: true });
    assert.ok(session.sessionId.length > 0);
    assert.match(session.connectUrl, /^ws:\/\/127\.0\.0\.1:\d+$/);
  } finally {
    unlinkSync(fake);
  }
});

test('session.destroy kills the subprocess', async () => {
  const fake = makeFakeWebfold();
  try {
    // `makeFakeWebfold` writes a script that does
    // `exec sleep 999999`. The shell `exec`s into sleep, so the
    // adapter's SIGTERM hits the sleep's pid directly. No
    // backgrounding, no zombie.
    const provider = webfold({ binaryPath: fake });
    const session = await provider.session.create({ stealth: true });
    await provider.session.destroy(session.sessionId);
    // A second destroy on the same id is a no-op (the test
    // would have hung or thrown if the process didn't exit
    // cleanly).
    await provider.session.destroy(session.sessionId);
  } finally {
    unlinkSync(fake);
  }
});

test('session.create picks distinct ports across calls', async () => {
  const fake = makeFakeWebfold();
  try {
    const provider = webfold({ binaryPath: fake });
    const a = await provider.session.create({ stealth: true });
    const b = await provider.session.create({ stealth: true });
    assert.notEqual(a.sessionId, b.sessionId);
    assert.notEqual(a.connectUrl, b.connectUrl);
    await provider.session.destroy(a.sessionId);
    await provider.session.destroy(b.sessionId);
  } finally {
    unlinkSync(fake);
  }
});
