import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { test } from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

import { findEdge, launchEdge } from '../lib/cdp.mjs';

const hasEdge = () => {
  try {
    return Boolean(findEdge());
  } catch {
    return false;
  }
};

/** The process ids of Edge whose command line names the folder. */
const using = (folder) =>
  spawnSync(
    'powershell.exe',
    ['-NoProfile', '-Command', "Get-CimInstance Win32_Process -Filter \"Name='msedge.exe'\" | ForEach-Object { \"$($_.ProcessId) $($_.CommandLine)\" }"],
    { encoding: 'utf8' },
  )
    .stdout.split('\n')
    .filter((line) => line.includes(folder))
    .map((line) => Number(line.split(' ')[0]));

test('the browser ends at once and its helpers with it, whatever taskkill does', { skip: process.platform !== 'win32' || !hasEdge() }, async () => {
  const folder = mkdtempSync(join(tmpdir(), 'web-reference-end-'));
  const path = process.env.PATH;
  // Stands in for a taskkill that ends nothing.
  copyFileSync(join(process.env.SystemRoot, 'System32', 'where.exe'), join(folder, 'taskkill.exe'));
  const profileDir = join(folder, 'profile');
  let edge;
  try {
    process.env.PATH = `${folder}${delimiter}${path}`;
    edge = await launchEdge({ profileDir, width: 480, height: 640 });
    assert.ok(using(profileDir).length > 1);
    const began = Date.now();
    await edge.stop();
    assert.ok(Date.now() - began < 3000, `it took ${Date.now() - began} ms`);
    while (using(profileDir).length && Date.now() - began < 20000) await sleep(100);
    assert.deepEqual(using(profileDir), []);
  } finally {
    process.env.PATH = path;
    if (edge) for (const pid of using(profileDir)) process.kill(pid, 'SIGKILL');
    rmSync(folder, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
  }
});

test('an interrupted run leaves no browser profile, also when the browser is not up yet', () => {
  const folder = mkdtempSync(join(tmpdir(), 'web-reference-end-'));
  const config = { app_key: 'appKey0000000000000000', token: 'made-up-token', site: 'http://127.0.0.1:9' };
  writeFileSync(join(folder, 'flow.json'), JSON.stringify({ name: 'interrupted', config, steps: [{ op: 'create' }] }));
  const interrupt = `
    import { readdirSync } from 'node:fs';
    const out = ${JSON.stringify(folder)};
    const timer = setInterval(() => {
      if (!readdirSync(out).some((name) => name.startsWith('.edge-profile-'))) return;
      clearInterval(timer);
      console.log('there was a profile');
      process.emit('SIGINT');
    }, 20).unref();`;
  try {
    const { status, stdout, stderr } = spawnSync(
      process.execPath,
      [
        '--import',
        `data:text/javascript,${encodeURIComponent(interrupt)}`,
        fileURLToPath(new URL('../drive.mjs', import.meta.url)),
        ...['--flow', join(folder, 'flow.json'), '--out', folder],
      ],
      // A program that is no browser: the run waits for its DevTools port until it is interrupted.
      { encoding: 'utf8', timeout: 25000, env: { ...process.env, WEB_REFERENCE_EDGE: process.execPath } },
    );
    assert.equal(status, 130, stderr);
    assert.match(stdout, /there was a profile/);
    assert.deepEqual(readdirSync(folder).filter((name) => name.startsWith('.edge-profile-')), []);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});
