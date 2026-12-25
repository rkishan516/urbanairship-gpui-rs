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

test('the allow list covers a sign-out only as far as it is described', () => {
  const allowFor = allowListFrom(readJson('../allow.json'), flows);
  const id = (n) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
  const [channel, guest, user, next] = [1, 2, 3, 4].map(id);
  const line = (method, path, body, status = 200, response_body = null) => ({ method, path, headers: {}, query: {}, body, status, response_body });
  const edit = (contact, attribute) => line('POST', `/api/contacts/${contact}`, { attributes: [attribute] });
  const email = { action: 'remove', key: 'email', timestamp: '2026-12-25T04:00:00' };
  const run = (...edits) => [
    line('POST', '/api/web-channels', {}, 201, { channel_id: channel }),
    line('GET', `/api/remote-data-contact/web/${user}`, null),
    line('GET', `/api/remote-data-contact/web/${next}`, null),
    ...edits,
  ];
  const open = (left, right) => compare(left, right, { allow: allowFor('sign-out') }).open;
  assert.equal(open(run(edit(next, email)), run(edit(user, email))), 0);
  assert.equal(open(run(edit(next, email)), run(edit(guest, email))), 1, 'another contact');
  const city = { action: 'set', key: 'city', value: 'Porto', timestamp: '2026-12-25T04:00:00' };
  assert.equal(open(run(edit(next, city)), run(edit(user, city))), 1, 'an edit for the next user');
  assert.notEqual(open(run(edit(next, email), edit(next, city)), run(edit(user, email), edit(user, city))), 0, 'both edits');

  const batch = (tags, status) => run(line('PUT', `/api/channels/sdk/batch/${channel}`, { tags }, status));
  assert.equal(open(batch({}, 400), batch({ set: { device: [] } }, 200)), 0);
  assert.equal(open(batch({}, 200), batch({ set: { device: [] } }, 400)), 1, 'ours is refused');
  assert.equal(open(batch({ set: { device: ['a'] } }, 200), batch({ set: { device: ['a'] } }, 400)), 1, 'ours is refused');
  assert.equal(open(batch({}, 400), batch({ set: { device: ['a'] } }, 200)), 1, 'ours sets a tag');

  const check = line('POST', '/audience-check', {});
  assert.equal(open(run(check), run(check, check)), 0);
  assert.equal(open(run(check), run(check, check, check)), 1, 'ours asks once more');
});

test('the allow list covers an unconditional listing only for the user who returns', () => {
  const allow = allowListFrom(readJson('../allow.json'), flows)('user-change');
  const [channel, user, next] = [1, 2, 3].map((n) => `00000000-0000-4000-8000-00000000000${n}`);
  const registration = { method: 'PUT', path: `/api/web-channels/${channel}`, headers: {}, query: {}, body: null, status: 200 };
  const run = (...asked) => [registration, ...asked.map(([contact, status, since]) => ({
    method: 'GET',
    path: `/api/remote-data-contact/web/${contact}`,
    headers: since ? { 'if-modified-since': 'Fri, 25 Dec 2026 04:12:10 GMT' } : {},
    query: {},
    body: null,
    status,
  }))];
  const start = [[user, 200], [next, 200]];
  const open = (left, right) => compare(run(...start, ...left), run(...start, ...right), { allow }).open;
  assert.equal(open([[user, 304, true]], [[user, 200]]), 0);
  assert.notEqual(open([[user, 304, true]], [[user, 401]]), 0, 'a refusal');
  assert.notEqual(open([[next, 304, true]], [[next, 200]]), 0, 'the user who is there');
  assert.notEqual(open([[user, 304, true], [user, 304, true]], [[user, 200], [user, 200]]), 0, 'the user who has returned');
});
