// What a run into a directory with the outputs of an earlier run leaves there. No browser starts.

import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const DRIVE = fileURLToPath(new URL('../drive.mjs', import.meta.url));
const CONFIG = { app_key: 'appKey0000000000000000', token: 'made-up-token', site: 'http://127.0.0.1:9' };

test('a run first removes what an earlier run wrote, and nothing else', () => {
  const directory = mkdtempSync(join(tmpdir(), 'web-reference-'));
  const written = [
    'open.png', 'tree-open.json', 'dom-open.txt', 'no-tree.png', 'result.json', 'requests.jsonl', 'console.jsonl', 'harness.log',
  ];
  const others = ['harbor.png', 'pictures', 'scene.json'];
  const flows = {
    'an unknown op': { name: 'made up', config: CONFIG, steps: [{ op: 'fly' }] },
    'no flow at all': null,
    'a site that is not named': { name: 'made up', config: { ...CONFIG, site: 'eu' }, steps: [{ op: 'create' }] },
  };
  try {
    for (const [index, [refused, flow]] of Object.entries(flows).entries()) {
      const out = join(directory, String(index));
      mkdirSync(join(out, 'pictures'), { recursive: true });
      for (const file of [...written, 'harbor.png', 'scene.json']) writeFileSync(join(out, file), 'earlier');
      const shots = [{ name: 'open' }, { name: 'no-tree' }, { name: '../flow' }];
      writeFileSync(join(out, 'result.json'), JSON.stringify({ shots }));
      const file = join(directory, 'flow.json');
      writeFileSync(file, JSON.stringify(flow));
      writeFileSync(join(directory, 'flow.png'), 'not of a run');

      const { status, stderr } = spawnSync(process.execPath, [DRIVE, '--flow', file, '--out', out], {
        encoding: 'utf8',
        env: { ...process.env, WEB_REFERENCE_EDGE: process.execPath },
      });

      assert.notEqual(status, 0, `${refused}: ${stderr}`);
      assert.deepEqual(readdirSync(out).sort(), others, refused);
      assert.ok(readdirSync(directory).includes('flow.png'), 'a name that leads out of the directory is not followed');
    }
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});
