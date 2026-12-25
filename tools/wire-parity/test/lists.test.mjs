import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { basename, dirname } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { loadFlow } from '../../web-reference/lib/flow.mjs';
import { compare } from '../../web-reference/wirediff.mjs';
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
  const allowFor = allowListFrom(readJson('../allow.json'), flows);
  assert.ok(allowFor('desktop').length > 0);
});

test('no entry of the allow list covers the interaction of an event in a flow that sets one', () => {
  const allowFor = allowListFrom(readJson('../allow.json'), flows);
  const event = (data) => ({ method: 'POST', path: '/warp9/', headers: {}, query: {}, body: [{ type: 'enhanced_custom_event', event_id: 'a', time: '1', data: { event_name: 'fare_bought', ...data } }], status: 200 });
  const steps = (flow) => flow.runs.flatMap((file) => JSON.parse(readFileSync(file, 'utf8')).steps);
  const setting = flows.filter((flow) => steps(flow).some((step) => step.op === 'event' && (step.interaction_id || step.interaction_type)));
  assert.ok(setting.length > 0);
  const covered = ({ name }) => compare([event({ interaction_id: 'cart-1', interaction_type: 'cart' })], [event({})], { allow: allowFor(name) }).covered;
  for (const flow of setting) assert.equal(covered(flow), 0, flow.name);
  assert.equal(covered({ name: 'events' }), 2);
});

test('no entry of the allow list covers a report of a scene in a flow that shows one', () => {
  const allowFor = allowListFrom(readJson('../allow.json'), flows);
  const line = (path, body) => ({ method: 'POST', path, headers: {}, query: {}, body, status: 200 });
  const reports = [
    line('/warp9/', [{ type: 'in_app_display', event_id: 'a', time: '1', data: {} }]),
    line('/api/metered-usage', { usage: [{ usage_type: 'web_impression' }] }),
  ];
  const shown = flows.filter((flow) => flow.window);
  assert.ok(shown.length > 0);
  for (const { name } of shown) assert.equal(compare(reports, [line('/other', {})], { allow: allowFor(name) }).covered, 0, name);
});
