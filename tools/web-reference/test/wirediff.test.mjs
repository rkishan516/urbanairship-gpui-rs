import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { compare, renderText } from '../wirediff.mjs';

const TOOL = fileURLToPath(new URL('../wirediff.mjs', import.meta.url));
const APP_KEY = 'mockAppKey000000000000';
const uuid = (n) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;

/** A made-up recording. Each entry is `[method, path, members of the line]`. */
function recording(recorder, entries) {
  return entries.map(([method, path, extra = {}], index) => ({
    seq: index + 1,
    t_ms: index * 10,
    recorder,
    method,
    url: `https://api.test${path}`,
    path,
    query: {},
    headers: {},
    body: null,
    status: 200,
    response_headers: {},
    response_body: null,
    ...extra,
  }));
}

/** The differences of a report that have the given members. */
const found = (report, wanted) =>
  report.differences.filter((difference) => Object.entries(wanted).every(([name, value]) => difference[name] === value));

const one = (report, wanted) => {
  const matches = found(report, wanted);
  assert.equal(matches.length, 1, `expected one difference like ${JSON.stringify(wanted)}, got ${JSON.stringify(report.differences, null, 2)}`);
  return matches[0];
};

/** One client's run of a small flow. Every id, time and version comes from `run`. */
function smallFlow(recorder, run) {
  const channel = uuid(run * 10 + 1);
  const contact = uuid(run * 10 + 2);
  return recording(recorder, [
    ['POST', '/api/web-channels', {
      headers: { 'x-ua-appkey': APP_KEY, 'user-agent': `client/${run}`, authorization: '<redacted>' },
      body: { channel: { device_type: 'web', web: { web_sdk_version: `2.${run}.0`, user_agent_string: `client/${run}`, browser_version: `unknown-${run}` } } },
    }],
    ['GET', `/api/remote-data/app/${APP_KEY}/web/`, {
      query: { sdk_version: `2.${run}.0`, random_value: String(1000 + run), language: 'en' },
      headers: { 'x-ua-appkey': APP_KEY, 'if-modified-since': `Fri, 25 Dec 2026 04:12:1${run} GMT` },
    }],
    ['PUT', `/api/web-channels/${channel}`, {
      headers: { 'x-ua-appkey': APP_KEY },
      body: { channel: { device_type: 'web', channel_id: channel } },
    }],
    ['POST', '/warp9/', {
      headers: { 'x-ua-channel-id': channel, 'x-ua-contact-id': contact, 'x-ua-sent-at': `179817323${run}.302` },
      body: [
        {
          type: 'screen_tracking',
          event_id: uuid(run * 10 + 3),
          time: `179817323${run}.302`,
          data: {
            screen: 'home',
            session_id: uuid(run * 10 + 4),
            entered_time: `179817322${run}.100`,
            exited_time: `179817323${run}.302`,
            duration: `10.20${run}`,
            device: { channel_id: channel, contact_id: contact },
          },
        },
      ],
    }],
    ['POST', `/api/contacts/${contact}`, {
      body: { attributes: [{ action: 'set', key: 'email', value: 'someone@example.com', timestamp: `2026-12-25T04:12:1${run}` }] },
    }],
    ['POST', '/audience-check', {
      body: { channel_id: channel, contact_id: contact, url: `http://127.0.0.1:${50000 + run}/audience-check` },
    }],
  ]);
}

test('ids, times, versions, the user agent and the port of a local address do not count', () => {
  const report = compare(smallFlow('web', 1), smallFlow('gpui', 2));
  assert.deepEqual(report.differences, []);
  assert.equal(report.open, 0);
  assert.deepEqual(
    report.endpoints.map((row) => row.endpoint),
    [
      'POST /api/web-channels',
      'GET /api/remote-data/app/{app_key}/web/',
      'PUT /api/web-channels/{uuid}',
      'POST /warp9/',
      'POST /warp9/ > screen_tracking',
      'POST /api/contacts/{uuid}',
      'POST /audience-check',
    ],
  );
});

test('a header that one side did not send is missing or extra', () => {
  const left = recording('web', [['POST', '/api/web-channels', { headers: { 'x-ua-appkey': APP_KEY, accept: 'application/json' } }]]);
  const right = recording('gpui', [['POST', '/api/web-channels', { headers: { accept: 'application/json', 'x-ua-device-family': 'web' } }]]);
  const report = compare(left, right);
  const missing = one(report, { part: 'headers', kind: 'missing' });
  assert.equal(missing.endpoint, 'POST /api/web-channels');
  assert.equal(missing.path, 'x-ua-appkey');
  assert.equal(missing.left, APP_KEY);
  assert.equal(one(report, { part: 'headers', kind: 'extra' }).path, 'x-ua-device-family');
  assert.equal(report.open, 2);
});

test('a header value that differs is reported with both values', () => {
  const left = recording('web', [['POST', '/api/web-channels', { headers: { accept: 'application/vnd.urbanairship+json; version=3;' } }]]);
  const right = recording('gpui', [['POST', '/api/web-channels', { headers: { accept: 'application/json' } }]]);
  const difference = one(compare(left, right), { part: 'headers', kind: 'value', path: 'accept' });
  assert.equal(difference.left, 'application/vnd.urbanairship+json; version=3;');
  assert.equal(difference.right, 'application/json');
});

test('the headers a browser or a connection adds by itself are not compared', () => {
  const browser = {
    host: 'api.test',
    connection: 'keep-alive',
    'content-length': '12',
    origin: 'http://localhost:8080',
    referer: 'http://localhost:8080/',
    'sec-ch-ua': '"Edge";v="159"',
    'sec-fetch-mode': 'cors',
    'accept-encoding': 'gzip',
    'accept-language': 'en',
  };
  const left = recording('web', [['POST', '/api/web-channels', { headers: { ...browser, accept: 'application/json' } }]]);
  const right = recording('gpui', [['POST', '/api/web-channels', { headers: { accept: 'application/json', host: '127.0.0.1:4000' } }]]);
  const report = compare(left, right);
  assert.deepEqual(report.differences, []);
  for (const name of Object.keys(browser)) assert.ok(report.rules.headers_not_compared.some((pattern) => pattern === name || (pattern.endsWith('*') && name.startsWith(pattern.slice(0, -1)))), name);
});

test('body differences are reported as JSON paths', () => {
  const left = recording('web', [['POST', '/api/web-channels', {
    body: { channel: { device_type: 'web', opt_in: false, web: { browser_type: 'desktop' }, tags: ['a', 'b', 'c'], limit: '5' } },
  }]]);
  const right = recording('gpui', [['POST', '/api/web-channels', {
    body: { channel: { device_type: 'desktop', web: {}, tags: ['a', 'x'], limit: 5, background: true } },
  }]]);
  const report = compare(left, right);
  const value = one(report, { kind: 'value', path: '$.channel.device_type' });
  assert.deepEqual([value.part, value.left, value.right], ['body', 'web', 'desktop']);
  assert.equal(one(report, { kind: 'missing', path: '$.channel.opt_in' }).left, false);
  assert.equal(one(report, { kind: 'missing', path: '$.channel.web.browser_type' }).left, 'desktop');
  assert.equal(one(report, { kind: 'extra', path: '$.channel.background' }).right, true);
  assert.equal(one(report, { kind: 'value', path: '$.channel.tags[1]' }).right, 'x');
  assert.equal(one(report, { kind: 'missing', path: '$.channel.tags[2]' }).left, 'c');
  const type = one(report, { kind: 'type', path: '$.channel.limit' });
  assert.deepEqual([type.left_type, type.right_type], ['text', 'number']);
  assert.equal(report.open, 7);
});

test('a member whose name is not a plain word is quoted in the path', () => {
  const left = recording('web', [['POST', '/api/web-channels', { body: { forms: { 'trip survey': { type: 'form' } } } }]]);
  const right = recording('gpui', [['POST', '/api/web-channels', { body: { forms: { 'trip survey': { type: 'nps' } } } }]]);
  assert.equal(compare(left, right).differences[0].path, '$.forms["trip survey"].type');
});

test('a body that only one side sent is a difference at the root', () => {
  const left = recording('web', [['POST', '/api/web-channels', { body: { channel: {} } }]]);
  const right = recording('gpui', [['POST', '/api/web-channels', { body: null }]]);
  const difference = one(compare(left, right), { part: 'body', path: '$' });
  assert.equal(difference.kind, 'type');
  assert.deepEqual([difference.left_type, difference.right_type], ['object', 'null']);
});

test('a request that only one side made is listed with its place in the recording', () => {
  const left = recording('web', [
    ['POST', '/api/web-channels'],
    ['POST', '/api/metered-usage', { body: { usage: [{ usage_type: 'web_impression' }] } }],
  ]);
  const right = recording('gpui', [
    ['POST', '/api/web-channels'],
    ['GET', '/api/subscription_lists/channels/' + uuid(1)],
    ['GET', '/api/subscription_lists/channels/' + uuid(1)],
  ]);
  const report = compare(left, right);
  const onlyLeft = one(report, { kind: 'only_left' });
  assert.equal(onlyLeft.endpoint, 'POST /api/metered-usage > web_impression');
  assert.deepEqual(onlyLeft.left_seq, ['2[0]']);
  const onlyRight = one(report, { kind: 'only_right' });
  assert.equal(onlyRight.endpoint, 'GET /api/subscription_lists/channels/{uuid}');
  assert.deepEqual(onlyRight.right_seq, ['2', '3']);
  assert.equal(onlyRight.part, 'request');
  assert.equal(report.open, 2);
});

test('the ids in a path are placeholders, so two runs with their own ids pair up', () => {
  const run = (n) => recording('web', [
    ['PUT', `/api/web-channels/${uuid(n)}`, { headers: { 'x-ua-appkey': APP_KEY }, body: { channel: { opt_in: n === 1 } } }],
    ['GET', `/api/remote-data/app/${APP_KEY}/web/`],
    ['GET', `/api/things/${n}00`],
  ]);
  const report = compare(run(1), run(2));
  assert.deepEqual(report.endpoints.map((row) => row.endpoint), [
    'PUT /api/web-channels/{uuid}',
    'GET /api/remote-data/app/{app_key}/web/',
    'GET /api/things/{number}',
  ]);
  assert.equal(one(report, {}).path, '$.channel.opt_in');
});

test('the calls of one endpoint are paired by what they ask for', () => {
  const identify = (type, extra = {}) => ['POST', '/api/contacts/identify/v2_web', { body: { device_info: { device_type: 'web' }, action: { type, ...extra } } }];
  const left = recording('web', [identify('resolve'), identify('reset'), identify('identify', { named_user_id: 'user-1' })]);
  const right = recording('gpui', [identify('resolve'), identify('identify', { named_user_id: 'user-1' })]);
  const report = compare(left, right);
  const difference = one(report, {});
  assert.deepEqual([difference.kind, difference.endpoint, difference.left_seq], ['only_left', 'POST /api/contacts/identify/v2_web [reset]', ['2']]);
});

const event = (type, data = {}, n = 1) => ({ type, event_id: uuid(900 + n), time: `179817323${n}.302`, data });

test('events are paired however each side split them into batches', () => {
  const display = { id: { message_id: 'm-1' }, context: { display: { is_first_display: true } } };
  const left = recording('web', [
    ['POST', '/warp9/', { headers: { 'x-ua-sent-at': '1798173233.902' }, body: [event('enhanced_custom_event', { event_name: 'app_opened' }), event('in_app_display', display, 2), event('in_app_resolution', { resolution: { type: 'user_dismissed' } }, 3)] }],
  ]);
  const right = recording('gpui', [
    ['POST', '/warp9/', { headers: { 'x-ua-sent-at': '1798173233.902' }, body: [event('enhanced_custom_event', { event_name: 'app_opened' }, 2)] }],
    ['POST', '/warp9/', { t_ms: 1500, headers: { 'x-ua-sent-at': '1798173235.402' }, body: [event('in_app_display', display, 3), event('in_app_resolution', { resolution: { type: 'user_dismissed' } }, 4)] }],
  ]);
  const report = compare(left, right);
  assert.deepEqual(report.differences, []);
  assert.deepEqual(report.endpoints.map((row) => [row.endpoint, row.left, row.right]), [
    ['POST /warp9/', 1, 2],
    ['POST /warp9/ > enhanced_custom_event app_opened', 1, 1],
    ['POST /warp9/ > in_app_display', 1, 1],
    ['POST /warp9/ > in_app_resolution', 1, 1],
  ]);
});

/** Two events in one upload on the left and in two on the right, the second one with `second`. */
function splitUpload(second) {
  const headers = { 'x-ua-appkey': APP_KEY, 'x-ua-channel-id': uuid(1) };
  const [opened, viewed] = [event('enhanced_custom_event', { event_name: 'app_opened' }), event('screen_tracking', { screen: 'home' }, 2)];
  return [
    recording('web', [['POST', '/warp9/', { headers, body: [opened, viewed] }]]),
    recording('gpui', [['POST', '/warp9/', { headers, body: [opened] }], ['POST', '/warp9/', { headers, body: [viewed], ...second }]]),
  ];
}

test('every upload of a side that split its events further is compared with the one that carried the same events', () => {
  assert.deepEqual(compare(...splitUpload({})).differences, []);

  const bare = compare(...splitUpload({ headers: {} }));
  assert.deepEqual(found(bare, { endpoint: 'POST /warp9/', part: 'headers', kind: 'missing' }).map(({ path, right_seq }) => [path, right_seq]), [
    ['x-ua-appkey', ['2']],
    ['x-ua-channel-id', ['2']],
  ]);
  assert.equal(bare.open, 2);

  const refused = one(compare(...splitUpload({ status: 400 })), {});
  assert.deepEqual([refused.part, refused.left, refused.right, refused.left_seq, refused.right_seq], ['status', 200, 400, ['1'], ['2']]);

  const [left, right] = splitUpload({ status: 400 });
  const turned = one(compare(right, left), {});
  assert.deepEqual([turned.left, turned.right, turned.left_seq, turned.right_seq], [400, 200, ['2'], ['1']]);
});

test('uploads are compared by the events they carried and not by their number', () => {
  const upload = (contact, ...events) => ['POST', '/warp9/', { headers: { 'x-ua-audience': contact }, body: events }];
  const view = (n) => event('screen_tracking', { screen: `page ${n}` }, n);
  const left = recording('web', [upload('before', view(1), view(2)), upload('after', view(3))]);
  const right = recording('gpui', [upload('before', view(1)), upload('before', view(2)), upload('after', view(3))]);
  assert.deepEqual(compare(left, right).differences, []);
});

test('an upload without an event is reported', () => {
  const [left] = splitUpload({});
  const empty = ['POST', '/warp9/', { body: [] }];
  const more = one(compare(left, [...left, ...recording('gpui', [empty, empty])]), {});
  assert.deepEqual([more.endpoint, more.kind, more.right_seq.length], ['POST /warp9/ [empty]', 'only_right', 2]);
  assert.equal(one(compare([...left, ...recording('web', [empty])], left), {}).kind, 'only_left');
});

test('a difference inside an event names the kind of event and the path in it', () => {
  const left = recording('web', [['POST', '/warp9/', { body: [event('in_app_resolution', { resolution: { type: 'user_dismissed', display_time: '4.632' } })] }]]);
  const right = recording('gpui', [['POST', '/warp9/', { body: [event('in_app_resolution', { resolution: { type: 'button_click', display_time: '5.100', button_id: 'send' } })] }]]);
  const report = compare(left, right);
  const value = one(report, { kind: 'value' });
  assert.deepEqual([value.endpoint, value.path, value.left, value.right], ['POST /warp9/ > in_app_resolution', '$.data.resolution.type', 'user_dismissed', 'button_click']);
  assert.equal(one(report, { kind: 'extra' }).path, '$.data.resolution.button_id');
  assert.equal(report.open, 2);
});

test('an event that only one side sent is reported under its kind', () => {
  const left = recording('web', [['POST', '/warp9/', { body: [event('in_app_display'), event('in_app_pager_summary')] }]]);
  const right = recording('gpui', [['POST', '/warp9/', { body: [event('in_app_display')] }]]);
  const difference = one(compare(left, right), {});
  assert.deepEqual([difference.kind, difference.endpoint, difference.left_seq], ['only_left', 'POST /warp9/ > in_app_pager_summary', ['1[1]']]);
});

test('requests made in another order are reported', () => {
  const left = recording('web', [['POST', '/api/web-channels'], ['POST', '/api/contacts/identify/v2_web'], ['GET', `/api/remote-data/app/${APP_KEY}/web/`], ['POST', '/audience-check']]);
  const right = recording('gpui', [['GET', `/api/remote-data/app/${APP_KEY}/web/`], ['POST', '/api/web-channels'], ['POST', '/api/contacts/identify/v2_web'], ['POST', '/audience-check']]);
  const report = compare(left, right);
  const order = one(report, { kind: 'order' });
  assert.equal(order.part, 'request');
  assert.equal(order.endpoint, 'GET /api/remote-data/app/{app_key}/web/');
  assert.match(order.left, /after POST \/api\/contacts\/identify\/v2_web/);
  assert.match(order.right, /first/);
  assert.equal(report.open, 1);
});

test('events sent in another order are reported, and the split into batches is not', () => {
  const [view, form, display] = [event('in_app_page_view'), event('in_app_form_display', {}, 2), event('in_app_display', {}, 3)];
  const left = recording('web', [['POST', '/warp9/', { body: [view, form, display] }]]);
  const right = recording('gpui', [
    ['POST', '/warp9/', { body: [display] }],
    ['POST', '/warp9/', { body: [view, form] }],
  ]);
  const order = one(compare(left, right), {});
  assert.deepEqual([order.kind, order.endpoint], ['order', 'POST /warp9/ > in_app_display']);
});

test('the order of what a scene reports in one moment is not judged', () => {
  const sent = (...events) => recording('web', [['POST', '/warp9/', { body: events.map(([type, at]) => ({ type, time: (1798173230 + at).toFixed(3), data: { event_name: 'app_opened' } })) }]]);
  const orders = (left, right) => found(compare(sent(...left), sent(...right)), { kind: 'order' }).length;
  const [form, display, view] = [['in_app_form_display', 0], ['in_app_display', 0.006], ['in_app_page_view', 0.013]];
  assert.equal(orders([form, display, view], [display, form, view]), 0);
  assert.equal(orders([form, display, view], [view, display, form]), 0);
  const later = ['in_app_page_view', 0.2];
  assert.equal(orders([form, display, later], [later, form, display]), 1, 'apart on both sides');
  assert.equal(orders([form, display, later], [view, form, display]), 1, 'apart on one side');
  assert.equal(orders([form, ['in_app_page_view', 0.15], ['in_app_display', 0.16]], [['in_app_display', 0.16], form, ['in_app_page_view', 0.15]]), 1, 'past an event of another moment');
  assert.equal(orders([['app_event', 0], display], [display, ['app_event', 0]]), 1, 'an event that no scene reports');
});

test('a time in another format stays a difference', () => {
  const left = recording('web', [['POST', '/warp9/', { body: [event('in_app_display', { occurred: '2026-12-25T04:12:13', shown: '1798173236.302' })] }]]);
  const right = recording('gpui', [['POST', '/warp9/', { body: [{ ...event('in_app_display', { occurred: '2026-12-25T04:12:14.250Z', shown: '1798173236.302' }), time: '1798173239' }] }]]);
  const report = compare(left, right);
  const occurred = one(report, { path: '$.data.occurred' });
  assert.equal(occurred.kind, 'value');
  assert.notEqual(occurred.left, occurred.right);
  assert.match(occurred.left, /^<.*second.*>$/);
  assert.match(occurred.right, /^<.*millisecond.*Z.*>$/);
  assert.equal(one(report, { path: '$.time' }).kind, 'value');
  assert.equal(report.open, 2);
});

test('an id that is not a UUID on one side stays a difference', () => {
  const left = recording('web', [['POST', '/api/web-channels', { headers: { 'x-ua-channel-id': uuid(1) }, body: { channel_id: uuid(1) } }]]);
  const right = recording('gpui', [['POST', '/api/web-channels', { headers: { 'x-ua-channel-id': 'channel-1' }, body: { channel_id: 'ABCDEF00-0000-4000-8000-000000000002' } }]]);
  const report = compare(left, right);
  assert.equal(one(report, { part: 'headers' }).right, 'channel-1');
  assert.equal(one(report, { part: 'body' }).left, '<uuid>');
  assert.equal(one(report, { part: 'body' }).right, '<UUID>');
});

test('the stand-in that live_check writes for the id of a contact counts as an id', () => {
  const ofContact = (id) => [
    ['GET', `/api/remote-data-contact/web/${id}`, { headers: { 'x-ua-contact-id': id } }],
    ['POST', '/warp9/', { headers: { 'x-ua-contact-id': id }, body: [event('enhanced_custom_event', { event_name: 'app_opened', device: { contact_id: id } })] }],
  ];
  const report = compare(recording('web', ofContact(uuid(1))), recording('gpui', ofContact('<contact-2>')));
  assert.deepEqual(report.differences, []);
});

/**
 * One client's visit: a channel, a contact, two events and an attribute. Every member of `change`
 * replaces what the client does with an id or a time.
 */
function visit(run, change = {}) {
  const at = 1798173230 + run * 5000;
  const text = (seconds, form) => (form === 'date' ? new Date(seconds * 1000).toISOString().slice(0, 19) : seconds.toFixed(3));
  const ids = { channel: uuid(run * 10 + 1), contact: uuid(run * 10 + 2), session: uuid(run * 10 + 3), first: uuid(run * 10 + 4), second: uuid(run * 10 + 5) };
  const used = {
    updated: ids.channel, sender: ids.contact, secondSession: ids.session, second: ids.second, edited: ids.contact,
    time: text(at), timestamp: text(at, 'date'), duration: '12.200', ...(typeof change === 'function' ? change(ids, at) : change),
  };
  const headers = { 'x-ua-channel-id': ids.channel, 'x-ua-contact-id': used.sender };
  return recording(`run ${run}`, [
    ['POST', '/api/web-channels', { response_body: { ok: true, channel_id: ids.channel } }],
    ['POST', '/api/contacts/identify/v2_web', { body: { device_info: { channel_id: ids.channel }, action: { type: 'resolve' } }, response_body: { contact: { contact_id: ids.contact } } }],
    ['PUT', `/api/web-channels/${used.updated}`, { body: { channel: { contact_id: ids.contact } } }],
    ['POST', '/warp9/', { headers, body: [
      { type: 'screen_tracking', event_id: ids.first, time: text(at), data: { screen: 'home', session_id: ids.session, duration: used.duration } },
      { type: 'app_foreground', event_id: used.second, time: used.time, data: { session_id: used.secondSession } },
    ] }],
    ['POST', `/api/contacts/${used.edited}`, { body: { attributes: [{ action: 'set', key: 'city', value: 'Porto', timestamp: used.timestamp }] } }],
  ].map(([method, path, extra]) => [method, path, { response_headers: { date: new Date(at * 1000).toUTCString() }, ...extra }]));
}

test('an id has to be the same one wherever the reference uses one id', () => {
  assert.deepEqual(compare(visit(1), visit(2)).differences, []);
  const cases = [
    [{ updated: uuid(99) }, 'PUT /api/web-channels/{uuid}', 'request', 'path[3]'],
    [{ sender: uuid(99) }, 'POST /warp9/', 'headers', 'x-ua-contact-id'],
    [{ secondSession: uuid(99) }, 'POST /warp9/ > app_foreground', 'body', '$.data.session_id'],
    [(ids) => ({ second: ids.first }), 'POST /warp9/ > app_foreground', 'body', '$.event_id'],
    [{ edited: uuid(99) }, 'POST /api/contacts/{uuid}', 'request', 'path[3]'],
  ];
  for (const [change, endpoint, part, path] of cases) {
    for (const report of [compare(visit(1), visit(2, change)), compare(visit(2, change), visit(1))]) {
      const difference = one(report, {});
      assert.deepEqual([difference.endpoint, difference.part, difference.kind, difference.path], [endpoint, part, 'value', path]);
      assert.match(difference.left, /^<uuid \d+>$/);
      assert.match(difference.right, /^<uuid \d+>$/);
      assert.notEqual(difference.left, difference.right);
    }
  }
});

/** The events that one client sent, each upload with the channel and the contact it names. */
const uploads = (...sent) =>
  recording('run', sent.map(([channel, contact, ...names]) => ['POST', '/warp9/', {
    headers: { 'x-ua-channel-id': uuid(channel), ...(contact ? { 'x-ua-contact-id': uuid(contact) } : {}) },
    body: names.map((name) => ({ type: 'enhanced_custom_event', data: { event_name: name } })),
  }]));

test('an event has to go out under the same channel and the same contact, however the uploads were split', () => {
  const [channel, other, first, second] = [1, 2, 3, 4];
  const left = uploads([channel, first, 'e1'], [channel, second, 'e2', 'e3']);
  assert.deepEqual(compare(left, uploads([channel, first, 'e1'], [channel, second, 'e2'], [channel, second, 'e3'])).differences, []);
  const cases = [
    [uploads([channel, first, 'e1', 'e2'], [channel, second, 'e3']), 'x-ua-contact-id', 'value'],
    [uploads([channel, first, 'e1'], [other, second, 'e2'], [channel, second, 'e3']), 'x-ua-channel-id', 'value'],
  ];
  for (const [right, path, kind] of cases) {
    for (const report of [compare(left, right), compare(right, left)]) assert.ok(found(report, { part: 'headers', path, kind }).length > 0, path);
  }
  const wrong = one(compare(left, cases[0][0]), {});
  assert.deepEqual([wrong.endpoint, wrong.left, wrong.right], ['POST /warp9/ > enhanced_custom_event e2', '<uuid 3>', '<uuid 2>']);

  const signedOut = uploads([channel, first, 'e1'], [channel, null, 'e2', 'e3']);
  const late = uploads([channel, first, 'e1', 'e2'], [channel, null, 'e3']);
  assert.equal(one(compare(signedOut, late), {}).kind, 'extra');
  assert.equal(one(compare(late, signedOut), {}).kind, 'missing');
});

test('the id of a contact in the place of the id of a channel is a difference, however often it stands there', () => {
  const swapped = visit(2);
  const [channel, contact] = [uuid(21), uuid(22)];
  for (const line of swapped.slice(2)) {
    line.path = line.path.replace(channel, contact);
    if (line.headers['x-ua-channel-id']) line.headers['x-ua-channel-id'] = contact;
  }
  const report = compare(visit(1), swapped);
  assert.equal(found(report, { path: 'x-ua-channel-id', kind: 'value' }).length, 1);
  assert.equal(found(report, { path: 'path[3]', endpoint: 'PUT /api/web-channels/{uuid}' }).length, 1);
});

test('a time that is far from its request on one side only is a difference', () => {
  const cases = [
    [{ timestamp: '1970-01-01T00:00:00' }, '$.attributes[0].timestamp'],
    [(ids, at) => ({ timestamp: new Date((at + 19800) * 1000).toISOString().slice(0, 19) }), '$.attributes[0].timestamp'],
    [(ids, at) => ({ time: (at - 3600).toFixed(3) }), '$.time'],
  ];
  for (const [change, path] of cases) {
    const difference = one(compare(visit(1), visit(2, change)), {});
    assert.deepEqual([difference.kind, difference.path], ['value', path]);
    assert.match(difference.left, /at its request>$/);
    assert.match(difference.right, /(before|after) its request>$/);
  }
});

/** A visit of five events, one in each request. `steps` holds when each request goes out. */
function journey(run, { steps = [0, 1, 2, 4, 7], change = (times) => times, span = '1.600', dated = true } = {}) {
  const at = 1798173230 + run * 5000;
  const times = change(steps.map((step) => at + step - 0.1));
  const server = (step) => (dated ? { response_headers: { date: new Date((at + step) * 1000).toUTCString() } } : {});
  return recording(`run ${run}`, steps.map((step, index) => ['POST', '/warp9/', {
    t_ms: step * 1000,
    headers: { 'x-ua-sent-at': (at + step).toFixed(3) },
    ...server(step),
    body: [{ type: `event_${index + 1}`, time: times[index].toFixed(3), data: { duration: span } }],
  }]));
}

const paths = (report) => report.differences.map(({ path }) => path);

test('events whose times are seconds off, equal or in another order are a difference', () => {
  assert.deepEqual(compare(journey(1), journey(2)).differences, []);
  const changes = {
    late: (times) => times.map((time) => time + 55),
    'a little late': (times) => times.map((time) => time + 3),
    'one late': (times) => times.with(3, times[3] + 3),
    equal: (times) => times.map(() => times[0]),
    'equal to the last': (times) => times.map(() => times.at(-1)),
    reversed: (times) => times.toReversed(),
  };
  for (const dated of [true, false]) {
    for (const [name, change] of Object.entries(changes)) {
      for (const report of [compare(journey(1, { dated }), journey(2, { dated, change })), compare(journey(1, { dated, change }), journey(2, { dated }))]) {
        assert.ok(paths(report).includes('$.time'), `${name}, ${dated ? 'with' : 'without'} the clock of the server`);
        for (const { left, right } of report.differences) assert.notEqual(left, right);
      }
    }
  }
});

test('events of one request keep their order and their distance', () => {
  const batch = (offsets) => {
    const at = 1798173230;
    return recording('web', [['POST', '/warp9/', { headers: { 'x-ua-sent-at': at.toFixed(3) }, body: offsets.map((offset, index) => ({ type: `event_${index}`, time: (at - 1 + offset).toFixed(3) })) }]]);
  };
  assert.deepEqual(compare(batch([0, 0.02, 0.4]), batch([0.02, 0, 0.7])).differences, []);
  assert.match(one(compare(batch([0, 0.02, 0.4]), batch([0, 0.02, 0])), { path: '$.time' }).right, /with the event before>$/);
  assert.match(one(compare(batch([0, 0.02, 0.4]), batch([0.4, 0.42, 0])), { path: '$.time' }).right, /0\.4 seconds before the event before>$/);
});

test('a client that is slower between two steps has the same times', () => {
  const slower = journey(2, { steps: [0, 1.3, 3.9, 7.4, 11] });
  assert.deepEqual(compare(journey(1), slower).differences, []);
});

test('a span that one side did not measure is a difference', () => {
  assert.deepEqual(compare(visit(1), visit(2, { duration: '12.600' })).differences, []);
  for (const duration of ['0.000', '12200.000']) {
    const difference = one(compare(visit(1), visit(2, { duration })), {});
    assert.deepEqual([difference.kind, difference.path, difference.left, difference.right], ['value', '$.data.duration', '12.200', duration]);
  }
});

test('a span may be longer when the same two events are further apart, and no more', () => {
  const longer = [0, 1.5, 3, 6, 10.5];
  const spans = (span) => found(compare(journey(1, { span: '2.000' }), journey(2, { steps: longer, span })), { path: '$.data.duration' });
  assert.deepEqual(spans('3.000'), []);
  for (const span of ['0.000', '1.300', '6.000']) assert.equal(spans(span).length, 5, span);
});

test('what the app put into an event is compared as it stands', () => {
  const custom = (properties) => ['POST', '/warp9/', { body: [event('enhanced_custom_event', { event_name: 'app_opened', properties })] }];
  const left = recording('web', [custom({ duration: '1.500', session_id: uuid(1) })]);
  const right = recording('gpui', [custom({ duration: '2.500', session_id: uuid(1) })]);
  const difference = one(compare(left, right), {});
  assert.deepEqual([difference.path, difference.left, difference.right], ['$.data.properties.duration', '1.500', '2.500']);
});

test('a status and a query that differ are reported', () => {
  const left = recording('web', [['GET', `/api/remote-data/app/${APP_KEY}/web/`, { query: { country: 'GB', language: 'en', random_value: '12' }, status: 200 }]]);
  const right = recording('gpui', [['GET', `/api/remote-data/app/${APP_KEY}/web/`, { query: { country: 'IN', random_value: '7777', platform: 'web' }, status: 304 }]]);
  const report = compare(left, right);
  assert.deepEqual([one(report, { part: 'status' }).left, one(report, { part: 'status' }).right], [200, 304]);
  assert.equal(one(report, { part: 'query', kind: 'value' }).path, 'country');
  assert.equal(one(report, { part: 'query', kind: 'missing' }).path, 'language');
  assert.equal(one(report, { part: 'query', kind: 'extra' }).path, 'platform');
  assert.equal(report.open, 4);
});

test('the same difference in several requests is listed once with every pair', () => {
  const run = (headers) => recording('web', [1, 2, 3].map((n) => ['PUT', `/api/web-channels/${uuid(n)}`, { headers }]));
  const difference = one(compare(run({ accept: 'a' }), run({})), {});
  assert.deepEqual(difference.pairs, [1, 2, 3]);
  assert.deepEqual(difference.left_seq, ['1', '2', '3']);
});

test('what the browser asks for itself is left out and counted', () => {
  const left = recording('web', [
    ['GET', '/', { kind: 'page' }],
    ['GET', '/notify/v2/ua-sdk.min.js', { kind: 'script' }],
    ['OPTIONS', '/api/web-channels', { kind: 'preflight' }],
    ['POST', '/api/web-channels', { kind: 'api' }],
    ['GET', '/embed/video', { kind: 'blocked', status: null }],
  ]);
  const right = recording('gpui', [['POST', '/api/web-channels']]);
  const report = compare(left, right);
  assert.deepEqual(report.differences, []);
  assert.deepEqual(report.left.left_out, { page: 1, script: 1, preflight: 1, blocked: 1 });
  assert.deepEqual([report.left.lines, report.left.compared, report.right.compared], [5, 1, 1]);
  assert.equal(report.left.recorder, 'web');
  assert.equal(report.right.recorder, 'gpui');
});

test('the value of an authorization header is never shown', () => {
  const left = recording('web', [['POST', '/api/web-channels', { headers: { authorization: 'Bearer left-secret-value' } }]]);
  const right = recording('gpui', [['POST', '/api/web-channels', { headers: { authorization: 'Basic cmlnaHQtc2VjcmV0' } }]]);
  const report = compare(left, right);
  const difference = one(report, { path: 'authorization' });
  assert.deepEqual([difference.left, difference.right], ['Bearer <secret>', 'Basic <secret>']);
  const everything = JSON.stringify(report) + renderText(report);
  assert.ok(!everything.includes('left-secret-value') && !everything.includes('cmlnaHQtc2VjcmV0'));
  const redacted = recording('mock', [['POST', '/api/web-channels', { headers: { authorization: '<redacted>' } }]]);
  assert.deepEqual(compare(redacted, redacted).differences, []);
});

test('an allow list covers the differences it names and no others', () => {
  const left = recording('web', [['POST', '/api/web-channels', { headers: { 'x-ua-appkey': APP_KEY }, body: { channel: { web: { browser_version: '159', browser_type: 'desktop' } } } }]]);
  const right = recording('gpui', [['POST', '/api/web-channels', { body: { channel: { web: {} } } }]]);
  const allow = [
    { endpoint: 'POST /api/web-*', part: 'body', kind: 'missing', path: '$.channel.web.browser_*', reason: 'A desktop app has no browser' },
    { endpoint: 'GET *', reason: 'Not about this endpoint' },
  ];
  const report = compare(left, right, { allow });
  assert.equal(report.open, 1);
  assert.equal(report.covered, 2);
  assert.equal(one(report, { path: '$.channel.web.browser_type' }).allowed, 'A desktop app has no browser');
  assert.equal(one(report, { path: 'x-ua-appkey' }).allowed, null);
  assert.deepEqual(report.unused_allow, [{ endpoint: 'GET *', reason: 'Not about this endpoint' }]);
});

test('an entry of the allow list can name the values and the body that it is for', () => {
  const edit = (key, status) => ['PUT', '/api/web-channels', { body: { attributes: [{ action: 'remove', key, timestamp: '2026-12-25T04:00:00' }] }, status }];
  const left = recording('web', [edit('city', 400), edit('plan', 400), edit('team', 200)]);
  const right = recording('gpui', [edit('city', 200), edit('plan', 200), edit('team', 400)]);
  const entry = { part: 'status', reason: 'The server refuses it' };
  const cases = [
    [{}, 0],
    [{ left: 400 }, 1],
    [{ left: 400, right: 200 }, 1],
    [{ left: '400' }, 3],
    [{ right: 500 }, 3],
    [{ body: { attributes: [{ action: 'remove', key: 'city' }] } }, 2],
    [{ left: 400, body: { attributes: [{ action: 'remove', key: 'plan' }] } }, 2],
    [{ body: { attributes: [] } }, 3],
    [{ body: { attributes: [{ action: 'set', key: 'city' }] } }, 3],
  ];
  for (const [members, pairs] of cases) {
    const report = compare(left, right, { allow: [{ ...entry, ...members }] });
    const open = found(report, { allowed: null }).flatMap((difference) => difference.pairs);
    assert.equal(open.length, pairs, JSON.stringify(members));
    assert.equal(report.unused_allow.length, pairs === 3 ? 1 : 0, JSON.stringify(members));
  }
  const changed = recording('gpui', [edit('town', 200), edit('plan', 400), edit('team', 200)]);
  const report = compare(left, changed, { allow: [{ ...entry, body: { attributes: [{ key: 'city' }] } }] });
  assert.equal(one(report, { part: 'status' }).allowed, null, 'both sides have to have the body');
});

test('an entry of the allow list can name a whole value, how often it counts and the id it is about', () => {
  const [ann, ben] = [uuid(1), uuid(2)];
  const listing = (contact, headers = {}) => ['GET', `/api/remote-data-contact/web/${contact}`, { headers }];
  const since = { 'if-modified-since': 'Fri, 25 Dec 2026 04:12:10 GMT' };
  const left = recording('web', [listing(ann), listing(ben, since), listing(ann, since), listing(ann, since)]);
  const right = recording('gpui', [listing(uuid(8)), listing(uuid(9)), listing(uuid(8)), listing(uuid(8))]);
  const openPairs = (left, right, entry) => found(compare(left, right, { allow: [{ reason: 'Known', ...entry }] }), { allowed: null }).flatMap((difference) => difference.pairs);
  const missing = { part: 'headers', kind: 'missing', path: 'if-modified-since' };
  assert.deepEqual(openPairs(left, right, missing), []);
  assert.deepEqual(openPairs(left, right, { ...missing, about: '<uuid 1>' }), [2]);
  assert.deepEqual(openPairs(left, right, { ...missing, about: '<uuid 2>' }), [3, 4]);
  assert.deepEqual(openPairs(left, right, { ...missing, about: '<uuid 1>', times: 1 }), [2, 4]);
  assert.deepEqual(openPairs(left, right, { ...missing, about: '<uuid 3>' }), [2, 3, 4]);

  const tags = (set) => recording('web', [['PUT', '/api/channels', { body: { tags: set === undefined ? {} : { set } } }]]);
  const emptied = { part: 'body', path: '$.tags.set', right: { device: [] } };
  assert.deepEqual(openPairs(tags(), tags({ device: [] }), emptied), []);
  for (const other of [{ device: ['a'] }, { device: [], plan: [] }, { plan: [] }, {}]) assert.deepEqual(openPairs(tags(), tags(other), emptied), [1], JSON.stringify(other));
});

test('the text report prints the differences and the rules that hid the rest', () => {
  const left = recording('web', [['POST', '/api/web-channels', { headers: { 'x-ua-appkey': APP_KEY }, body: { channel: { device_type: 'web' } } }]]);
  const right = recording('gpui', [['POST', '/api/web-channels', { body: { channel: { device_type: 'desktop' } } }]]);
  const report = compare(left, right, { names: { left: 'web.jsonl', right: 'gpui.jsonl' } });
  const text = renderText(report);
  for (const part of ['web.jsonl', 'gpui.jsonl', 'POST /api/web-channels', '$.channel.device_type', '"web"', '"desktop"', 'x-ua-appkey', '2 open']) {
    assert.ok(text.includes(part), `the report lacks ${part}:\n${text}`);
  }
  for (const rule of report.rules.values) assert.ok(text.includes(rule.name) && rule.keys.every((key) => text.includes(key)), rule.name);
  for (const header of report.rules.headers_not_compared) assert.ok(text.includes(header), header);
  assert.ok(text.includes('{uuid}') && text.includes('{app_key}'));
});

/** Runs the tool on two recordings written to a directory of their own. */
function runTool(left, right, { allow, extra = [] } = {}) {
  const dir = mkdtempSync(join(tmpdir(), 'wirediff-test-'));
  try {
    const write = (name, lines) => {
      writeFileSync(join(dir, name), lines.map((line) => `${typeof line === 'string' ? line : JSON.stringify(line)}\n`).join(''));
      return join(dir, name);
    };
    const args = [TOOL, write('left.jsonl', left), write('right.jsonl', right), '--out', join(dir, 'out'), ...extra];
    if (allow !== undefined) {
      writeFileSync(join(dir, 'allow.json'), typeof allow === 'string' ? allow : JSON.stringify(allow));
      args.push('--allow', join(dir, 'allow.json'));
    }
    const result = spawnSync(process.execPath, args, { encoding: 'utf8' });
    const read = (name) => (existsSync(join(dir, 'out', name)) ? readFileSync(join(dir, 'out', name), 'utf8') : null);
    return { code: result.status, stdout: result.stdout, stderr: result.stderr, text: read('wirediff.txt'), json: read('wirediff.json') };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test('the tool exits 0 and writes both reports when nothing differs', () => {
  const result = runTool(smallFlow('web', 1), smallFlow('gpui', 2));
  assert.equal(result.code, 0, result.stderr);
  assert.equal(result.stdout, result.text);
  assert.match(result.text, /0 open/);
  const report = JSON.parse(result.json);
  assert.equal(report.open, 0);
  assert.equal(report.left.recorder, 'web');
});

test('the tool exits 1 while a difference is open and 0 once the allow list covers it', () => {
  const left = recording('web', [['POST', '/api/web-channels', { headers: { 'x-ua-appkey': APP_KEY } }]]);
  const right = recording('gpui', [['POST', '/api/web-channels']]);
  const open = runTool(left, right);
  assert.equal(open.code, 1, open.stderr);
  assert.equal(JSON.parse(open.json).open, 1);
  const covered = runTool(left, right, { allow: { allow: [{ part: 'headers', path: 'x-ua-appkey', reason: 'Sent in the path instead' }] } });
  assert.equal(covered.code, 0, covered.stderr);
  assert.match(covered.text, /Sent in the path instead/);
  const unused = runTool(left, right, { allow: { allow: [{ part: 'query', reason: 'Nothing like it happens' }] } });
  assert.equal(unused.code, 1);
  assert.match(unused.text, /Nothing like it happens/);
});

test('the tool exits 2 when one of the recordings holds no request of the SDK', () => {
  const sent = recording('web', [['POST', '/api/web-channels']]);
  const page = recording('web', [['GET', '/', { kind: 'page' }]]);
  for (const [left, right, said] of [
    [[], [], /left.*no request/],
    [page, sent, /left.*no request/],
    [sent, [], /right.*no request/],
  ]) {
    const result = runTool(left, right, { allow: { allow: [{ kind: 'only_*', reason: 'Whatever one side did not send' }] } });
    assert.equal(result.code, 2, result.stdout);
    assert.match(result.stderr, said);
    assert.equal(result.json, null);
  }
});

test('the tool refuses an allow list it cannot trust', () => {
  const lines = recording('web', [['POST', '/api/web-channels']]);
  const noReason = runTool(lines, lines, { allow: { allow: [{ part: 'headers' }] } });
  assert.equal(noReason.code, 2);
  assert.match(noReason.stderr, /reason/);
  const unknown = runTool(lines, lines, { allow: { allow: [{ header: 'accept', reason: 'A slip of the pen' }] } });
  assert.equal(unknown.code, 2);
  assert.match(unknown.stderr, /"header"/);
  for (const vague of [{ left: 400 }, { body: { tags: {} } }]) assert.equal(runTool(lines, lines, { allow: { allow: [{ ...vague, reason: 'Names no place' }] } }).code, 2);
  assert.equal(runTool(lines, lines, { allow: { allow: [{ part: 'status', body: 'tags', reason: 'A body is not text' }] } }).code, 2);
  for (const [unusable, said] of [[{ times: 0 }, /times/], [{ times: '1' }, /times/], [{ about: 'user' }, /about/]]) {
    const refused = runTool(lines, lines, { allow: { allow: [{ part: 'headers', ...unusable, reason: 'States what cannot be checked' }] } });
    assert.equal(refused.code, 2);
    assert.match(refused.stderr, said);
  }
  const everything = runTool(lines, lines, { allow: { allow: [{ reason: 'Covers all there is' }] } });
  assert.equal(everything.code, 2);
  const notJson = runTool(lines, lines, { allow: 'allow everything' });
  assert.equal(notJson.code, 2);
  assert.equal(noReason.json, null);
});

test('the tool says which line of a recording it cannot read', () => {
  const result = runTool([JSON.stringify(recording('web', [['POST', '/api/web-channels']])[0]), 'not json'], []);
  assert.equal(result.code, 2);
  assert.match(result.stderr, /left\.jsonl:2/);
});

test('the tool prints its usage', () => {
  const help = spawnSync(process.execPath, [TOOL, '--help'], { encoding: 'utf8' });
  assert.equal(help.status, 0);
  assert.match(help.stdout, /^usage: node wirediff\.mjs LEFT RIGHT --out DIR/);
  const bare = spawnSync(process.execPath, [TOOL, 'only-one.jsonl'], { encoding: 'utf8' });
  assert.equal(bare.status, 2);
  assert.match(bare.stderr, /usage: node wirediff\.mjs/);
  const missing = spawnSync(process.execPath, [TOOL, 'no-such-left.jsonl', 'no-such-right.jsonl', '--out', join(tmpdir(), 'wirediff-test-unused')], { encoding: 'utf8' });
  assert.equal(missing.status, 2);
  assert.match(missing.stderr, /no-such-left\.jsonl/);
  assert.ok(!existsSync(join(tmpdir(), 'wirediff-test-unused')));
});
