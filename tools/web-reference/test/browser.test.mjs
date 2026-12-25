import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

// Stands in for the browser. It refuses the browser's arguments and ends, so no browser starts.
process.env.WEB_REFERENCE_EDGE = process.execPath;
const { launchEdge } = await import('../lib/cdp.mjs');

test('the port that an earlier browser left in a kept profile is not used', async () => {
  const profileDir = mkdtempSync(join(tmpdir(), 'web-reference-'));
  const portFile = join(profileDir, 'DevToolsActivePort');
  try {
    writeFileSync(portFile, '1\n/devtools/browser/before');
    const launched = launchEdge({ profileDir, width: 480, height: 640 });
    writeFileSync(portFile, '1\n/devtools/browser/now');
    await assert.rejects(launched, /cannot connect to ws:\/\/127\.0\.0\.1:1\/devtools\/browser\/now/);
  } finally {
    rmSync(profileDir, { recursive: true, force: true });
  }
});
