import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { basename, dirname } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { loadFlow } from '../../web-reference/lib/flow.mjs';
import { allowListFrom, flowsFrom } from '../lib/plan.mjs';
import { flowEnvironment } from '../wire-parity.mjs';

const own = (path) => fileURLToPath(new URL(path, import.meta.url));
const readJson = (path) => JSON.parse(readFileSync(own(path), 'utf8'));
const flows = flowsFrom(readJson('../flows.json'), dirname(own('../flows.json')));

test('every flow of the tool can be read with nothing but the values that the tool sets', () => {
  for (const flow of flows) {
    for (const file of flow.runs) loadFlow(file, flowEnvironment('http://127.0.0.1:1'));
    assert.ok(!flow.scene || existsSync(flow.scene), flow.scene);
  }
});

test('every flow file of the tool belongs to a flow', () => {
  const used = new Set(flows.flatMap((flow) => flow.runs.map((file) => basename(file))));
  assert.deepEqual(readdirSync(own('../flows')).filter((file) => !used.has(file)), []);
});

test('the allow list of the tool has a reason for every entry and names only flows that exist', () => {
  const allowFor = allowListFrom(readJson('../allow.json'), flows.map((flow) => flow.name));
  assert.ok(allowFor('desktop').length > 0);
});
