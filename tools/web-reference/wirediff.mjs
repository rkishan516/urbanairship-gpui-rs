#!/usr/bin/env node
// Compares two recordings of the same flow, one per client, and says where the second client
// sends something else than the first.

import { mkdirSync, writeFileSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import { readRecording } from './lib/recording.mjs';
import { APART, fromEvent, fromRequest, gapsDisagree, matchIds, secondsOf, SPAN_PLAY, spansDisagree, startOf, TIME_PLAY, timesDisagree } from './lib/relations.mjs';

export const USAGE = `usage: node wirediff.mjs LEFT RIGHT --out DIR [--allow FILE]

Compares two recordings of the same flow. LEFT is the reference, for one the recording of the Web
SDK, and RIGHT is the client that has to match it.

  LEFT, RIGHT     recordings, one JSON line per request
  --out DIR       where wirediff.txt and wirediff.json go
  --allow FILE    the differences that are known and accepted, each with a reason
  --help          print this text

Exit code 0: no difference is open. 1: differences are open. 2: the tool could not run, or a
recording holds no request of the SDK.
`;

class UsageError extends Error {}

/** What a browser asks for by itself. A client that is no browser makes none of these requests. */
const LEFT_OUT_KINDS = ['page', 'script', 'preflight', 'blocked', 'allowed', 'picture', 'internal'];

/** What a browser or a connection adds to a request, whatever the SDK asked for. */
const HEADERS_NOT_COMPARED = [
  'host',
  'connection',
  'keep-alive',
  'content-length',
  'transfer-encoding',
  'te',
  'accept-encoding',
  'accept-language',
  'origin',
  'referer',
  'priority',
  'dnt',
  'upgrade-insecure-requests',
  'sec-*',
];

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
/** `live_check` keeps the ids of contacts out of its recordings. This is what it writes instead. */
const CONTACT_STAND_IN = /^<contact-\d+>$/;
const isId = (value) => typeof value === 'string' && (UUID.test(value) || CONTACT_STAND_IN.test(value));

/** The segments of a path that name one thing among many, and so differ from run to run. */
const PATH_RULES = [
  { placeholder: '{uuid}', what: 'a UUID, or <contact-1> and the like, which live_check writes for the id of a contact', test: isId },
  {
    placeholder: '{app_key}',
    what: 'a value of the x-ua-appkey header of the same recording, or 22 letters, digits, - and _',
    test: (segment, appKeys) => appKeys.has(segment) || /^[A-Za-z0-9_-]{22}$/.test(segment),
  },
  { placeholder: '{number}', what: 'digits only', test: (segment) => /^\d+$/.test(segment) },
];

/** Endpoints whose calls ask for different things. Each call is paired with one of its own kind. */
const VARIANTS = [
  { endpoint: /^POST \/api\/contacts\/identify\//, shown: 'POST /api/contacts/identify/*', by: 'the type of its action', key: (line) => line.body?.action?.type },
  {
    endpoint: /^WS /,
    shown: 'WS *',
    by: 'its direction and the type of its message',
    key: (line) => [line.direction, line.body?.messageType].filter((part) => typeof part === 'string').join(' '),
  },
];

const named = (value) => (typeof value === 'string' && value ? value : '?');

/**
 * Endpoints that carry a list of things the SDK collected. How many of them travel in one request
 * depends on a timer, so the things are compared one by one, in the order they were sent.
 */
const BATCHES = [
  {
    endpoint: 'POST /warp9/',
    what: 'the events of the body, each by its type, a custom event also by its name',
    items: (body) => (Array.isArray(body) ? body : null),
    rest: () => null,
    key: (item) => (item?.type === 'enhanced_custom_event' ? `${item.type} ${named(item.data?.event_name)}` : named(item?.type)),
    // The Web SDK reports what happens to a scene in one moment in an order that changes from run to run.
    momentOf: (item) => (/^in_app_/.test(item?.type) ? secondsOf(item.time) : null),
  },
  {
    endpoint: 'POST /api/web-events',
    what: 'the events of the body, each by its event_type',
    items: (body) => (Array.isArray(body) ? body : null),
    rest: () => null,
    key: (item) => named(item?.event_type),
  },
  {
    endpoint: 'POST /api/metered-usage',
    what: 'the entries of usage, each by its usage_type',
    items: (body) => (Array.isArray(body?.usage) ? body.usage : null),
    rest: ({ usage, ...rest }) => rest,
    key: (item) => named(item?.usage_type),
  },
];

/** Members whose content the app chose. Nothing below them is replaced. */
const AS_IT_STANDS = ['properties'];

function timeFormat(value) {
  if (typeof value === 'number') {
    if (value >= 1e11) return '<epoch milliseconds, as number>';
    return value >= 1e8 ? '<epoch seconds, as number>' : undefined;
  }
  if (typeof value !== 'string') return undefined;
  const dateTime = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:?\d{2})?$/.exec(value);
  if (dateTime) {
    const decimals = dateTime[1] ? dateTime[1].length - 1 : 0;
    const precision = decimals === 0 ? 'second' : decimals === 3 ? 'millisecond' : `${decimals}th decimal of a second`;
    const zone = !dateTime[2] ? 'no zone' : dateTime[2] === 'Z' ? 'Z' : 'an offset';
    return `<date-time to the ${precision}, ${zone}>`;
  }
  const epoch = /^(\d{9,10}|\d{12,13})(\.\d+)?$/.exec(value);
  if (epoch) {
    const unit = epoch[1].length > 10 ? 'milliseconds' : 'seconds';
    return `<epoch ${unit}${epoch[2] ? ` with ${epoch[2].length - 1} decimals` : ''}, as text>`;
  }
  return /^[A-Z][a-z]{2}, \d{2} [A-Z][a-z]{2} \d{4} \d{2}:\d{2}:\d{2} GMT$/.test(value) ? '<HTTP date>' : undefined;
}

function spanFormat(value) {
  if (typeof value === 'number') return value >= 0 ? '<seconds, as number>' : undefined;
  const span = typeof value === 'string' ? /^\d+(\.\d+)?$/.exec(value) : null;
  return span ? `<seconds${span[1] ? ` with ${span[1].length - 1} decimals` : ''}, as text>` : undefined;
}

const whenText = (pattern, placeholder) => (value) => (typeof value === 'string' && pattern.test(value) ? placeholder : undefined);

/**
 * The values that differ between any two runs. Each is replaced by a word for its format, so that
 * a value in another format still shows as a difference. A rule applies to a member, a header or a
 * query parameter of one of its names, wherever it is.
 */
const VALUE_RULES = [
  {
    name: 'id',
    keys: ['event_id', 'session_id', 'trigger_session_id', 'channel_id', 'contact_id', 'x-ua-channel-id', 'x-ua-contact-id'],
    becomes: '<uuid> for a UUID in lower case and for a <contact-1>, <UUID> for one in upper case',
    replace: (value) => {
      if (typeof value !== 'string') return undefined;
      if (CONTACT_STAND_IN.test(value)) return '<uuid>';
      if (!UUID.test(value)) return undefined;
      return value === value.toLowerCase() ? '<uuid>' : '<UUID>';
    },
  },
  {
    name: 'time',
    keys: ['occurred', 'time', 'timestamp', 'entered_time', 'exited_time', 'x-ua-sent-at', 'if-modified-since'],
    becomes: 'its format, such as <date-time to the second, no zone>, <epoch seconds with 3 decimals, as text> or <HTTP date>',
    replace: timeFormat,
  },
  {
    name: 'span',
    keys: ['duration', 'display_time'],
    becomes: 'its format, such as <seconds with 3 decimals, as text>',
    replace: spanFormat,
  },
  { name: 'random value', keys: ['random_value'], becomes: '<digits>', replace: whenText(/^\d+$/, '<digits>') },
  { name: 'SDK version', keys: ['web_sdk_version', 'sdk_version'], becomes: '<version>', replace: whenText(/^\d+\.\d+\.\d+([-+.][0-9A-Za-z.+-]*)?$/, '<version>') },
  { name: 'user agent', keys: ['user-agent', 'user_agent_string', 'browser_version'], becomes: '<text>, when it is not empty', replace: whenText(/./, '<text>') },
  {
    name: 'authorization',
    keys: ['authorization'],
    becomes: 'its scheme and <secret>. A recording has <redacted> there, which stays',
    replace: (value) => {
      if (typeof value !== 'string' || value === '<redacted>') return undefined;
      const scheme = /^(\S+)\s+\S/.exec(value);
      return scheme ? `${scheme[1]} <secret>` : '<secret>';
    },
  },
];
const RULE_OF = new Map(VALUE_RULES.flatMap((rule) => rule.keys.map((key) => [key, rule])));
/** Times the server chose. They tell how old a document is, not when the client sent something. */
const TIMES_OF_THE_SERVER = ['if-modified-since'];
/** The header in which a client says when it sent a request. */
const SENT_AT = 'x-ua-sent-at';
/** The headers that say whose events an upload carries. */
const SENT_FOR = ['x-ua-channel-id', 'x-ua-contact-id'];
// Two runs talk to two mock servers, each on a port of its own.
const LOCAL_ADDRESS = /\b(https?:\/\/(?:127\.0\.0\.1|localhost))(:\d+)/g;

/** The rules as the report prints them. */
const RULES = {
  left_out: { kinds: LEFT_OUT_KINDS, methods: ['OPTIONS'] },
  path_placeholders: PATH_RULES.map(({ placeholder, what }) => ({ placeholder, what })),
  paired_by: VARIANTS.map(({ shown, by }) => ({ endpoint: shown, by })),
  batches: BATCHES.map(({ endpoint, what }) => ({ endpoint, compared: what })),
  values: VALUE_RULES.map(({ name, keys, becomes }) => ({ name, keys, becomes })),
  relations: [
    'an id of the left has to stand for the same id of the right in every path, header, query and body. The report numbers those that do not, such as <uuid 3>',
    `an entry of a batch goes with ${SENT_FOR.join(' and ')} of the request that carried it, however the entries were split`,
    `a time is as far from its request on both sides, up to ${TIME_PLAY} seconds and its share of what one run took longer. Not checked for ${TIMES_OF_THE_SERVER.join(', ')}`,
    `an event is as far from the event before it on both sides, up to ${SPAN_PLAY} seconds and what their requests are further apart on one side. Events ${APART} seconds apart are not equal or reversed on the other side`,
    `the order of neighbouring in_app_* events is not compared when they are less than ${APART} seconds apart on both sides`,
    `a span is as long on both sides, up to ${SPAN_PLAY} seconds, or as long as the time between the same two events, and none is 0 where the other is ${APART} or more`,
  ],
  local_addresses: 'The port of an address on 127.0.0.1 or localhost becomes <port>',
  as_it_stands: AS_IT_STANDS,
  headers_not_compared: HEADERS_NOT_COMPARED,
  not_compared: ['the host of a request', 'the headers and the body of an answer', 'into how many requests the entries of a batch were split'],
};

/** The headers with which two units are compared. An entry of a batch has those that say whose it is. */
function headersOf(unit) {
  if (unit.line) return unit.line.headers ?? {};
  return Object.fromEntries(Object.entries(unit.upload.line.headers ?? {}).filter(([name]) => SENT_FOR.includes(name)));
}

const PARTS = ['request', 'status', 'query', 'headers', 'body'];
const KINDS = ['only_left', 'only_right', 'order', 'missing', 'extra', 'type', 'value'];

function replaced(value, key) {
  const placeholder = RULE_OF.get(key)?.replace(value);
  if (placeholder !== undefined) return placeholder;
  return typeof value === 'string' ? value.replace(LOCAL_ADDRESS, '$1:<port>') : value;
}

/** A value as the report shows it and as it is compared: with every rule applied. */
function shown(value, key, asItStands) {
  if (asItStands) return value;
  if (Array.isArray(value)) return value.map((member) => shown(member, key, false));
  if (value && typeof value === 'object') {
    return Object.fromEntries(Object.entries(value).map(([name, member]) => [name, shown(member, name, AS_IT_STANDS.includes(name))]));
  }
  return replaced(value, key);
}

function typeName(value) {
  if (value === null || value === undefined) return 'null';
  if (Array.isArray(value)) return 'list';
  return { string: 'text', number: 'number', boolean: 'boolean', object: 'object' }[typeof value];
}

const memberPath = (name) => (/^[A-Za-z_][A-Za-z0-9_]*$/.test(name) ? `.${name}` : `[${JSON.stringify(name)}]`);

/** Collects into `out` where `right` is not what `left` is. `key` is the member the value sits in. */
function diffValues(left, right, path, key, asItStands, out) {
  const [leftType, rightType] = [typeName(left), typeName(right)];
  if (leftType !== rightType) {
    out.push({ kind: 'type', path, left: shown(left, key, asItStands), right: shown(right, key, asItStands), left_type: leftType, right_type: rightType });
    return;
  }
  if (leftType === 'object') {
    for (const name of new Set([...Object.keys(left), ...Object.keys(right)])) {
      const at = `${path}${memberPath(name)}`;
      const inner = asItStands || AS_IT_STANDS.includes(name);
      if (!Object.hasOwn(right, name)) out.push({ kind: 'missing', path: at, left: shown(left[name], name, inner) });
      else if (!Object.hasOwn(left, name)) out.push({ kind: 'extra', path: at, right: shown(right[name], name, inner) });
      else diffValues(left[name], right[name], at, name, inner, out);
    }
    return;
  }
  if (leftType === 'list') {
    for (let index = 0; index < Math.max(left.length, right.length); index += 1) {
      const at = `${path}[${index}]`;
      if (index >= right.length) out.push({ kind: 'missing', path: at, left: shown(left[index], key, asItStands) });
      else if (index >= left.length) out.push({ kind: 'extra', path: at, right: shown(right[index], key, asItStands) });
      else diffValues(left[index], right[index], at, key, asItStands, out);
    }
    return;
  }
  const [a, b] = [shown(left, key, asItStands), shown(right, key, asItStands)];
  if (a !== b) out.push({ kind: 'value', path, left: a, right: b });
}

/** Calls `visit` with every value both sides have at the same place, below what the app chose. */
function eachPaired(left, right, path, key, visit) {
  if (left === null || right === null || typeof left !== 'object' || typeof right !== 'object') {
    if (left !== null && right !== null && typeof left === typeof right) visit({ key, path, left, right });
    return;
  }
  if (Array.isArray(left) !== Array.isArray(right)) return;
  for (const name of Object.keys(left)) {
    if (!Object.hasOwn(right, name) || AS_IT_STANDS.includes(name)) continue;
    if (Array.isArray(left)) eachPaired(left[name], right[name], `${path}[${name}]`, key, visit);
    else eachPaired(left[name], right[name], `${path}${memberPath(name)}`, name, visit);
  }
}

/** What the server called each id in its answers: the names of the members that held it. */
function kindsOfIds(lines) {
  const kinds = new Map();
  for (const line of lines) {
    eachPaired(line.response_body ?? null, line.response_body ?? null, '$', null, ({ key, left: value }) => {
      if (RULE_OF.get(key)?.name !== 'id' || !isId(value)) return;
      const id = value.toLowerCase();
      kinds.set(id, (kinds.get(id) ?? new Set()).add(key));
    });
  }
  return kinds;
}

/**
 * `broken`: the places where the ids, times and spans of the pairs do not relate to each other as
 * they do in the other recording, though each looks right by itself. `matched`: which ids belong
 * together, as `matchIds` tells.
 */
function brokenRelations(pairs, sides) {
  const ids = [];
  const times = [];
  const spans = [];
  const broken = [];
  const requestOf = (pair, side) => (pair.where[side].upload ?? pair.where[side]).line;
  const sentAt = (pair, side) => (requestOf(pair, side).t_ms ?? 0) / 1000;
  const report = (pair, part, path, left, right) => broken.push({ pair, part, difference: { kind: 'value', path, left, right } });
  for (const pair of [...pairs].sort((a, b) => a.where.left.position - b.where.left.position)) {
    const { left, right } = pair.where;
    const collect = (part) => ({ key, path, left: a, right: b }) => {
      // A value in another format is reported as such.
      if (replaced(a, key) !== replaced(b, key)) return;
      const rule = RULE_OF.get(key)?.name;
      if (rule === 'id' && isId(a) && isId(b)) ids.push({ pair, part, path, left: a.toLowerCase(), right: b.toLowerCase() });
      if (rule === 'time' && timeFormat(a) && !TIMES_OF_THE_SERVER.includes(key)) times.push({ pair, part, path, key, left: a, right: b });
      if (rule === 'span' && spanFormat(a)) spans.push({ pair, part, path, left: a, right: b });
    };
    const collectNamed = (part, a, b) => {
      for (const [name, value] of Object.entries(a)) if (Object.hasOwn(b, name)) collect(part)({ key: name, path: name, left: value, right: b[name] });
    };
    if (pair.where.apart) collectNamed('headers', headersOf(left), headersOf(right));
    if (left.line) {
      const [from, to] = [left.line.path.split('/'), right.line.path.split('/')];
      from.forEach((segment, index) => {
        if (isId(segment) && isId(to[index])) ids.push({ pair, part: 'request', path: `path[${index}]`, left: segment.toLowerCase(), right: to[index].toLowerCase() });
      });
      collectNamed('query', left.line.query ?? {}, right.line.query ?? {});
      collectNamed('headers', headersOf(left), headersOf(right));
      eachPaired(left.line.response_body ?? null, right.line.response_body ?? null, '$', null, collect(null));
    }
    eachPaired(left.body ?? null, right.body ?? null, '$', null, collect('body'));
  }

  const matched = matchIds(ids, { left: kindsOfIds(sides.left.lines), right: kindsOfIds(sides.right.lines) });
  for (const { pair, part, path, left, right } of ids) {
    if (part && !matched.same(left, right)) report(pair, part, path, matched.left(left), matched.right(right));
  }

  const sent = times.filter(({ part }) => part);
  const told = sent.some(({ key }) => key === SENT_AT) ? sent.filter(({ key }) => key === SENT_AT) : sent;
  const start = Object.fromEntries(['left', 'right'].map((side) => [side, startOf(
    [...new Set(pairs.map((pair) => requestOf(pair, side)))],
    told.map((slot) => ({ line: requestOf(slot.pair, side), value: slot[side] })),
  )]));
  const lengths = Object.fromEntries(['left', 'right'].map((side) => {
    const moments = pairs.map((pair) => sentAt(pair, side));
    return [side, Math.max(...moments) - Math.min(...moments)];
  }));
  const reportTimes = (slot, words, left, right) => {
    const shownAs = (value, seconds) => timeFormat(value).replace(/>$/, `, ${words(seconds)}>`);
    report(slot.pair, slot.part, slot.path, shownAs(slot.left, left), shownAs(slot.right, right));
  };
  // The times that are right, and the last event that has one.
  const moments = [];
  let before;
  for (const slot of sent) {
    const [left, right] = ['left', 'right'].map((side) => secondsOf(slot[side]) - start[side] - sentAt(slot.pair, side));
    if (timesDisagree(left, right, lengths)) {
      reportTimes(slot, fromRequest, left, right);
      continue;
    }
    if (slot.part !== 'body') continue;
    if (slot.path === '$.time' && before) {
      const [since, requests] = [(side) => secondsOf(slot[side]) - secondsOf(before[side]), (side) => sentAt(slot.pair, side) - sentAt(before.pair, side)];
      if (gapsDisagree(since('left'), since('right'), { left: requests('left'), right: requests('right') })) {
        reportTimes(slot, fromEvent, since('left'), since('right'));
        continue;
      }
    }
    moments.push({ left: secondsOf(slot.left), right: secondsOf(slot.right) });
    if (slot.path === '$.time') before = slot;
  }
  for (const { pair, part, path, left, right } of spans) {
    if (spansDisagree(Number(left), Number(right), moments)) report(pair, part, path, left, right);
  }
  return { broken, matched };
}

const notCompared = (header) =>
  HEADERS_NOT_COMPARED.some((pattern) => (pattern.endsWith('*') ? header.startsWith(pattern.slice(0, -1)) : header === pattern));

/** Compares two maps of names to text, such as the headers or the query of a request. */
function diffNamed(left, right, skip, out) {
  for (const name of new Set([...Object.keys(left ?? {}), ...Object.keys(right ?? {})])) {
    if (skip(name)) continue;
    const [has, had] = [Object.hasOwn(right ?? {}, name), Object.hasOwn(left ?? {}, name)];
    if (!has) out.push({ kind: 'missing', path: name, left: replaced(left[name], name) });
    else if (!had) out.push({ kind: 'extra', path: name, right: replaced(right[name], name) });
    else if (replaced(left[name], name) !== replaced(right[name], name)) {
      out.push({ kind: 'value', path: name, left: replaced(left[name], name), right: replaced(right[name], name) });
    }
  }
}

/**
 * The things of one recording that are compared. A unit is a request, or one entry of a request
 * that carries a batch.
 */
function unitsOf(lines, side) {
  const appKeys = new Set(lines.map((line) => line?.headers?.['x-ua-appkey']).filter(Boolean));
  const units = [];
  const leftOut = {};
  const compared = [];
  for (const [index, line] of lines.entries()) {
    if (typeof line?.method !== 'string' || typeof line?.path !== 'string') {
      throw new Error(`line ${index + 1} of the ${side} recording has no method or no path`);
    }
    const reason = LEFT_OUT_KINDS.includes(line.kind) ? line.kind : line.method === 'OPTIONS' ? 'OPTIONS' : null;
    if (reason) {
      leftOut[reason] = (leftOut[reason] ?? 0) + 1;
      continue;
    }
    compared.push(line);
    const pattern = line.path
      .split('/')
      .map((segment) => PATH_RULES.find((rule) => rule.test(segment, appKeys))?.placeholder ?? segment)
      .join('/');
    const seq = String(line.seq ?? index + 1);
    let endpoint = `${line.method} ${pattern}`;
    const batch = BATCHES.find((candidate) => candidate.endpoint === endpoint);
    const items = batch?.items(line.body) ?? [];
    if (items.length > 0) {
      const upload = { endpoint, seq, line, body: batch.rest(line.body), batch: true };
      units.push(upload);
      for (const [at, item] of items.entries()) {
        units.push({ endpoint: `${endpoint} > ${batch.key(item)}`, seq: `${seq}[${at}]`, body: item, stream: endpoint, moment: batch.momentOf?.(item) ?? null, upload });
      }
      continue;
    }
    if (batch) {
      units.push({ endpoint: `${endpoint} [empty]`, seq, line, body: line.body });
      continue;
    }
    const variant = VARIANTS.find((candidate) => candidate.endpoint.test(endpoint))?.key(line);
    if (typeof variant === 'string' && variant) endpoint += ` [${variant}]`;
    units.push({ endpoint, seq, line, body: line.body, stream: 'requests' });
  }
  units.forEach((unit, position) => {
    unit.position = position;
  });
  const recorders = [...new Set(lines.map((line) => line.recorder).filter(Boolean))];
  return { units, lines: compared, summary: { recorder: recorders.join(' and ') || null, lines: lines.length, compared: compared.length, left_out: leftOut } };
}

/**
 * Pairs the uploads of one endpoint. An upload belongs to the one that carried the counterpart of
 * an entry it carried, so each is in at least one pair, however the two sides split the entries.
 */
function pairUploads(uploads, entryPairs) {
  if (uploads.left.length === 0 || uploads.right.length === 0) return [];
  const pairs = [];
  for (const [side, other] of [['right', 'left'], ['left', 'right']]) {
    for (const [index, upload] of uploads[side].entries()) {
      if (pairs.some((pair) => pair[side] === upload)) continue;
      const partner = entryPairs.find((pair) => pair[side].upload === upload)?.[other].upload ?? uploads[other][Math.min(index, uploads[other].length - 1)];
      pairs.push({ [side]: upload, [other]: partner });
    }
  }
  return pairs.sort((a, b) => a.right.position - b.right.position);
}

const isOneMoment = (a, b) => ['left', 'right'].every((side) => a[side].moment !== null && b[side].moment !== null && Math.abs(a[side].moment - b[side].moment) < APART);

/** The pairs in the order of the right, but neighbours of one moment in the order of the left. */
function inRightOrder(pairs) {
  const ordered = [...pairs].sort((a, b) => a.right.position - b.right.position);
  for (let at = 1; at < ordered.length; at += 1) {
    for (let i = at; i > 0 && ordered[i].left.position < ordered[i - 1].left.position && isOneMoment(ordered[i], ordered[i - 1]); i -= 1) {
      [ordered[i - 1], ordered[i]] = [ordered[i], ordered[i - 1]];
    }
  }
  return ordered;
}

/** The pairs that are not part of the longest run both sides have in the same order. */
function outOfOrder(pairs) {
  const place = new Map(inRightOrder(pairs).map((pair, index) => [pair, index]));
  const ordered = [...pairs].sort((a, b) => a.left.position - b.left.position);
  const length = ordered.map(() => 1);
  const before = ordered.map(() => -1);
  let last = -1;
  for (let i = 0; i < ordered.length; i += 1) {
    for (let j = 0; j < i; j += 1) {
      if (place.get(ordered[j]) < place.get(ordered[i]) && length[j] + 1 > length[i]) {
        length[i] = length[j] + 1;
        before[i] = j;
      }
    }
    if (last < 0 || length[i] > length[last]) last = i;
  }
  const kept = new Set();
  for (let i = last; i >= 0; i = before[i]) kept.add(i);
  return ordered.filter((_, index) => !kept.has(index));
}

const glob = (pattern) => new RegExp(`^${pattern.split('*').map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('.*')}$`);

/** Whether `body` has all that `wanted` has. A list has to have as many members. */
function holds(body, wanted) {
  if (typeName(body) !== typeName(wanted)) return false;
  if (wanted === null || typeof wanted !== 'object') return body === wanted;
  if (Array.isArray(wanted) && wanted.length !== body.length) return false;
  return Object.entries(wanted).every(([name, member]) => Object.hasOwn(body, name) && holds(body[name], member));
}

/** The members of an entry that say where a difference is, and those that say which one it is. */
const PLACES = ['endpoint', 'part', 'kind', 'path'];
const SHOWN = ['left', 'right'];

/** Whether the path of a request has the id that the report calls `name`. */
const isAbout = (unit, name, nameOf) => (unit.line?.path ?? '').split('/').some((segment) => isId(segment) && nameOf(segment.toLowerCase()) === name);

const covers = (entry, difference, units, names) =>
  PLACES.every((member) => entry[member] === undefined || glob(entry[member]).test(difference[member])) &&
  SHOWN.every((side) => entry[side] === undefined || isDeepStrictEqual(entry[side], difference[side])) &&
  (entry.about === undefined || SHOWN.every((side) => !units[side] || isAbout(units[side], entry.about, names[side]))) &&
  (entry.body === undefined || SHOWN.every((side) => !units[side] || holds(units[side].body, entry.body)));

/** Hands out the reasons of an allow list. An entry with `times` accepts no more than that many. */
class Acceptance {
  constructor(allow, names) {
    this.allow = allow;
    this.names = names;
    this.used = new Set();
    this.remaining = new Map(allow.map((entry) => [entry, entry.times ?? Infinity]));
  }

  reasonFor(difference, units) {
    const covering = this.allow.filter((entry) => this.remaining.get(entry) > 0 && covers(entry, difference, units, this.names));
    if (covering.length === 0) return null;
    covering.forEach((entry) => this.used.add(entry));
    this.remaining.set(covering[0], this.remaining.get(covering[0]) - 1);
    return covering[0].reason;
  }
}

/**
 * Checks an allow list and returns its entries. Each entry names differences by `endpoint`,
 * `part`, `kind` and `path`, where `*` stands for any text and a member left out for anything, and
 * says in `reason` why they are accepted. `left` and `right` narrow it to a value as the report
 * shows it, `body` to requests or events that have what it has, `about` to requests with that id in
 * their path, such as `<uuid 2>`, and `times` to so many differences.
 */
export function allowEntries(parsed) {
  if (!Array.isArray(parsed?.allow)) throw new UsageError('an allow list is an object with a list named "allow"');
  parsed.allow.forEach((entry, index) => {
    const where = `entry ${index + 1} of the allow list`;
    if (!entry || typeof entry !== 'object' || Array.isArray(entry)) throw new UsageError(`${where} is not an object`);
    for (const [member, value] of Object.entries(entry)) {
      if (member === 'body') {
        if (value === null || typeof value !== 'object') throw new UsageError(`${where}: "body" is not an object or a list`);
        continue;
      }
      if (SHOWN.includes(member)) continue;
      if (member === 'times') {
        if (!Number.isInteger(value) || value < 1) throw new UsageError(`${where}: "times" is not a whole number from 1`);
        continue;
      }
      if (![...PLACES, 'about', 'reason'].includes(member)) throw new UsageError(`${where} has the unknown member "${member}"`);
      if (typeof value !== 'string') throw new UsageError(`${where}: "${member}" is not text`);
    }
    if (entry.about !== undefined && !/^<uuid \d+>$/.test(entry.about)) throw new UsageError(`${where}: "about" is not an id like <uuid 2>`);
    if (!entry.reason?.trim()) throw new UsageError(`${where} gives no reason`);
    if (PLACES.every((member) => entry[member] === undefined)) {
      throw new UsageError(`${where} names no place, so it would cover every difference`);
    }
    for (const [member, known] of [['part', PARTS], ['kind', KINDS]]) {
      if (entry[member] !== undefined && !known.some((name) => glob(entry[member]).test(name))) {
        throw new UsageError(`${where}: no ${member} is called "${entry[member]}". There are ${known.join(', ')}`);
      }
    }
  });
  return parsed.allow;
}

/**
 * Compares two recordings and returns the report. `left` is the reference: "missing" is what only
 * the left side sent and "extra" what only the right side sent.
 */
export function compare(leftLines, rightLines, { allow = [], names = {} } = {}) {
  const sides = { left: unitsOf(leftLines, 'left'), right: unitsOf(rightLines, 'right') };
  const byEndpoint = new Map();
  for (const side of ['left', 'right']) {
    for (const unit of sides[side].units) {
      if (!byEndpoint.has(unit.endpoint)) byEndpoint.set(unit.endpoint, { left: [], right: [] });
      byEndpoint.get(unit.endpoint)[side].push(unit);
    }
  }

  const noted = [];
  const add = (endpoint, part, difference, where) => noted.push({ endpoint, part, difference, where });

  const pairsOf = new Map();
  const entryPairs = [];
  for (const [endpoint, units] of byEndpoint) {
    if ([...units.left, ...units.right].some((unit) => unit.batch)) continue;
    const pairs = units.left.slice(0, units.right.length).map((left, index) => ({ left, right: units.right[index] }));
    pairsOf.set(endpoint, pairs);
    if (units.left[0]?.upload) entryPairs.push(...pairs);
  }
  for (const [endpoint, units] of byEndpoint) {
    if (!pairsOf.has(endpoint)) pairsOf.set(endpoint, pairUploads(units, entryPairs));
  }

  /** Whether two entries came in uploads that are not compared with each other. */
  const areApart = (left, right) =>
    Boolean(left.upload) && !pairsOf.get(left.stream).some((pair) => pair.left === left.upload && pair.right === right.upload);

  const streams = new Map();
  const compared = [];
  for (const [endpoint, units] of byEndpoint) {
    for (const [index, { left, right }] of pairsOf.get(endpoint).entries()) {
      const where = { pair: index + 1, left, right, apart: areApart(left, right) };
      compared.push({ endpoint, where });
      if (left.line) {
        if (left.line.status !== right.line.status) add(endpoint, 'status', { kind: 'value', path: '', left: left.line.status ?? null, right: right.line.status ?? null }, where);
        const out = [];
        diffNamed(left.line.query, right.line.query, () => false, out);
        for (const difference of out) add(endpoint, 'query', difference, where);
      }
      if (left.line || where.apart) {
        const out = [];
        diffNamed(headersOf(left), headersOf(right), notCompared, out);
        for (const difference of out) add(endpoint, 'headers', difference, where);
      }
      const out = [];
      diffValues(left.body ?? null, right.body ?? null, '$', null, false, out);
      for (const difference of out) add(endpoint, 'body', difference, where);
      if (left.stream) {
        if (!streams.has(left.stream)) streams.set(left.stream, []);
        streams.get(left.stream).push({ endpoint, ...where });
      }
    }
    // How many requests carry a batch depends on a timer, so their number says nothing.
    if ([...units.left, ...units.right].some((unit) => unit.batch)) continue;
    const paired = Math.min(units.left.length, units.right.length);
    for (const left of units.left.slice(paired)) add(endpoint, 'request', { kind: 'only_left', path: '' }, { left });
    for (const right of units.right.slice(paired)) add(endpoint, 'request', { kind: 'only_right', path: '' }, { right });
  }

  const { broken, matched } = brokenRelations(compared, sides);
  for (const { pair, part, difference } of broken) add(pair.endpoint, part, difference, pair.where);

  for (const pairs of streams.values()) {
    const place = (moved, side) => {
      const earlier = pairs.filter((pair) => pair[side].position < moved[side].position);
      if (earlier.length === 0) return 'first';
      const previous = earlier.reduce((a, b) => (a[side].position > b[side].position ? a : b));
      return `after ${previous.endpoint} #${previous.pair}`;
    };
    for (const moved of outOfOrder(pairs)) {
      add(moved.endpoint, 'request', { kind: 'order', path: '', left: place(moved, 'left'), right: place(moved, 'right') }, moved);
    }
  }

  const acceptance = new Acceptance(allow, matched);
  const merged = new Map();
  for (const { endpoint, part, difference, where: { pair, left, right } } of noted) {
    const allowed = acceptance.reasonFor({ endpoint, part, ...difference }, { left, right });
    const key = JSON.stringify([endpoint, part, difference.kind, difference.path, difference.left, difference.right, difference.left_type, allowed]);
    if (!merged.has(key)) merged.set(key, { endpoint, part, ...difference, pairs: [], left_seq: [], right_seq: [], allowed });
    const entry = merged.get(key);
    if (pair !== undefined) entry.pairs.push(pair);
    if (left) entry.left_seq.push(left.seq);
    if (right) entry.right_seq.push(right.seq);
  }

  const differences = [...merged.values()];
  const open = differences.filter((difference) => difference.allowed === null);
  return {
    left: { name: names.left ?? 'left', ...sides.left.summary },
    right: { name: names.right ?? 'right', ...sides.right.summary },
    open: open.length,
    covered: differences.length - open.length,
    endpoints: [...byEndpoint].map(([endpoint, units]) => ({
      endpoint,
      left: units.left.length,
      right: units.right.length,
      open: open.filter((difference) => difference.endpoint === endpoint).length,
      covered: differences.filter((difference) => difference.endpoint === endpoint && difference.allowed !== null).length,
    })),
    differences,
    unused_allow: allow.filter((entry) => !acceptance.used.has(entry)),
    rules: RULES,
  };
}

/** Why a report says nothing about the two clients, or null. */
export function nothingCompared({ left, right }) {
  const empty = [left, right].filter((side) => side.compared === 0);
  if (empty.length === 0) return null;
  return `${empty.map((side) => side.name).join(' and ')}: no request of the SDK, so there is nothing to compare`;
}

const brief = (value) => {
  const text = JSON.stringify(value);
  return text.length > 120 ? `${text.slice(0, 117)}...` : text;
};

function differenceLine(difference) {
  const where = [];
  if (difference.pairs.length === 1) where.push(`pair ${difference.pairs[0]}`);
  else if (difference.pairs.length > 1) where.push(`pairs ${difference.pairs.slice(0, 8).join(', ')}${difference.pairs.length > 8 ? ` and ${difference.pairs.length - 8} more` : ''}`);
  const seqs = (name, list) => (list.length ? `${name} seq ${list.slice(0, 8).join(', ')}${list.length > 8 ? ` and ${list.length - 8} more` : ''}` : null);
  const head = `${difference.part.padEnd(7)} ${difference.kind.padEnd(10)}`;
  switch (difference.kind) {
    case 'only_left':
      return `${head} ${difference.left_seq.length} only on the left (${seqs('left', difference.left_seq)})`;
    case 'only_right':
      return `${head} ${difference.right_seq.length} only on the right (${seqs('right', difference.right_seq)})`;
    case 'order':
      return `${head} left ${difference.left}, right ${difference.right} (${[...where, seqs('left', difference.left_seq), seqs('right', difference.right_seq)].join(', ')})`;
    case 'missing':
      return `${head} ${difference.path}: left ${brief(difference.left)} (${where.join(', ')})`;
    case 'extra':
      return `${head} ${difference.path}: right ${brief(difference.right)} (${where.join(', ')})`;
    case 'type':
      return `${head} ${difference.path}: left ${difference.left_type} ${brief(difference.left)}, right ${difference.right_type} ${brief(difference.right)} (${where.join(', ')})`;
    default:
      return `${head} ${difference.path ? `${difference.path}: ` : ''}left ${brief(difference.left)}, right ${brief(difference.right)} (${where.join(', ')})`;
  }
}

/** The report as text. */
export function renderText(report) {
  const lines = [];
  const side = (name, summary) => {
    const leftOut = Object.entries(summary.left_out).map(([reason, count]) => `${count} ${reason}`).join(', ');
    return `  ${name.padEnd(5)} ${summary.name}: recorder ${summary.recorder ?? 'unknown'}, ${summary.lines} lines, ${summary.compared} compared${leftOut ? `, left out: ${leftOut}` : ''}`;
  };
  lines.push(
    'wirediff',
    side('left', report.left),
    side('right', report.right),
    '  The left side is the reference. "missing" is what only the left sent, "extra" what only the right sent.',
    '',
    `Result: ${report.open} open, ${report.covered} covered by the allow list`,
    '',
    'Endpoints (how many the left sent, how many the right sent, open and covered differences)',
  );
  for (const row of report.endpoints) {
    lines.push(`  ${String(row.left).padStart(4)} ${String(row.right).padStart(4)} ${String(row.open).padStart(4)} ${String(row.covered).padStart(4)}  ${row.endpoint}`);
  }
  const section = (title, differences, withReason) => {
    if (differences.length === 0) return;
    lines.push('', title);
    for (const endpoint of new Set(differences.map((difference) => difference.endpoint))) {
      lines.push(`  ${endpoint}`);
      for (const difference of differences.filter((candidate) => candidate.endpoint === endpoint)) {
        lines.push(`    ${differenceLine(difference)}`);
        if (withReason) lines.push(`      reason: ${difference.allowed}`);
      }
    }
  };
  section('Open differences', report.differences.filter((difference) => difference.allowed === null), false);
  section('Covered by the allow list', report.differences.filter((difference) => difference.allowed !== null), true);
  if (report.unused_allow.length > 0) {
    lines.push('', 'Entries of the allow list that matched nothing');
    for (const entry of report.unused_allow) lines.push(`  ${JSON.stringify(entry)}`);
  }
  const { rules } = report;
  lines.push(
    '',
    'Rules',
    `  Left out: lines of kind ${rules.left_out.kinds.join(', ')}, and every ${rules.left_out.methods.join(', ')} request.`,
    `  Not compared: ${rules.not_compared.join('; ')}.`,
    `  Headers not compared: ${rules.headers_not_compared.join(', ')}.`,
    '  A request belongs to the endpoint of its method and its path. In a path these become placeholders:',
    ...rules.path_placeholders.map((rule) => `    ${rule.placeholder.padEnd(10)} ${rule.what}`),
    '  The requests of an endpoint are paired in the order they were made. These are paired by kind first:',
    ...rules.paired_by.map((rule) => `    ${rule.endpoint} by ${rule.by}`),
    '  These carry batches and are compared entry by entry, however the entries were split into requests:',
    ...rules.batches.map((rule) => `    ${rule.endpoint}: ${rule.compared}`),
    '  Each of their requests is compared with the one that carried the same entries. One without an entry is [empty].',
    '  Values replaced before comparing, by the name of the member, header or query parameter:',
    ...rules.values.map((rule) => `    ${rule.name.padEnd(13)} ${rule.keys.join(', ')}\n    ${''.padEnd(13)} becomes ${rule.becomes}`),
    '  How the ids, times and spans relate is compared all the same:',
    ...rules.relations.map((rule) => `    ${rule}`),
    `  ${rules.local_addresses}.`,
    `  Nothing is replaced below a member named ${rules.as_it_stands.join(', ')}, since the app chose what is in it.`,
  );
  return `${lines.join('\n')}\n`;
}

/** Reads the command line. Throws `UsageError` for one that cannot be run. */
export function parseArguments(argv) {
  const options = { files: [], out: null, allow: null, help: false };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    const value = () => {
      index += 1;
      if (argv[index] === undefined) throw new UsageError(`${arg} needs a value`);
      return argv[index];
    };
    if (arg === '--help' || arg === '-h') options.help = true;
    else if (arg === '--out') options.out = value();
    else if (arg === '--allow') options.allow = value();
    else if (arg.startsWith('--')) throw new UsageError(`unknown option ${arg}`);
    else options.files.push(arg);
  }
  if (options.help) return options;
  if (options.files.length !== 2) throw new UsageError(`two recordings are needed, got ${options.files.length}`);
  if (!options.out) throw new UsageError('--out is needed');
  return options;
}

function main(argv) {
  let options;
  try {
    options = parseArguments(argv);
  } catch (error) {
    process.stderr.write(`${error.message}\n\n${USAGE}`);
    return 2;
  }
  if (options.help) {
    process.stdout.write(USAGE);
    return 0;
  }
  let report;
  try {
    const [left, right] = options.files.map((file) => readRecording(file));
    let allow = [];
    if (options.allow) {
      let parsed;
      try {
        parsed = JSON.parse(readFileSync(options.allow, 'utf8'));
      } catch (error) {
        throw new UsageError(`cannot read the allow list ${options.allow}: ${error.message}`);
      }
      allow = allowEntries(parsed);
    }
    report = compare(left, right, { allow, names: { left: options.files[0], right: options.files[1] } });
  } catch (error) {
    process.stderr.write(`${error.message}\n`);
    return 2;
  }
  const nothing = nothingCompared(report);
  if (nothing) {
    process.stderr.write(`${nothing}\n`);
    return 2;
  }
  const text = renderText(report);
  mkdirSync(options.out, { recursive: true });
  writeFileSync(join(options.out, 'wirediff.txt'), text);
  writeFileSync(join(options.out, 'wirediff.json'), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(text);
  return report.open > 0 ? 1 : 0;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  process.exitCode = main(process.argv.slice(2));
}
